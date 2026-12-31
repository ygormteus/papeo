//! Leitor de e-mail do Papeo: uma conexão IMAP por conta (separada da do
//! vigia de avisos), aberta sob demanda e fechada depois de um tempo parada,
//! e o envio por SMTP. Os comandos de leitura ficam em
//! `papeo_core::mailbox`; conexão e login, em `crate::mail`.
//!
//! Locks: o do estado só é pego por um instante para ler a conta, nunca
//! junto do de uma conexão em uso.

use crate::mail::{self, Access, Control, Tls};
use crate::secrets::{self, Saved};
use crate::state::AppState;
use papeo_core::address_book::Seen;
use papeo_core::communication::{MailPermit, Scope};
use papeo_core::i18n::{tr, trf};
use papeo_core::invitation::Answer;
use papeo_core::mail::{ImapError, MailAccount, MailAuth};
use papeo_core::mail_cache::MailCache;
use papeo_core::mail_search::SearchTerms;
use papeo_core::mailbox::{self as core, Filter, Folder, MessageView, Page, Reader, Role};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// Conexão parada há este tempo fecha.
/// (Longo: reabrir custa TLS e login, a demora de abrir o leitor.)
const IDLE_CLOSE: Duration = Duration::from_secs(20 * 60);
/// Conexão parada há este tempo é testada (NOOP) antes de usar.
const IDLE_CHECK: Duration = Duration::from_secs(30);
/// Soma dos anexos de um e-mail enviado.
const ATTACHMENTS_MAX: usize = 25 * 1024 * 1024;
const RECIPIENTS_MAX: usize = 100;
const BODY_MAX: usize = 2 * 1024 * 1024;

struct Conn {
    reader: Reader<Tls>,
    /// Conta para a qual a conexão foi aberta: mudou, abre outra.
    account: MailAccount,
    used: Instant,
}

#[derive(Default)]
struct Slot {
    conn: Option<Conn>,
    /// Última mensagem baixada inteira (pasta, UID, bytes): salvar um anexo
    /// dela não baixa de novo.
    last: Option<LastRaw>,
    /// Token de acesso da Microsoft para ler e para enviar.
    read: Access,
    send: Access,
}

/// Última mensagem baixada inteira: pasta, UID, geração (UIDVALIDITY) e o
/// conteúdo. Só serve para a mesma pasta, UID e geração.
pub(crate) type LastRaw = (String, u32, Option<u32>, Arc<Vec<u8>>);

#[derive(Default)]
pub struct MailReaders {
    pub search: core::SearchSession,
    slots: Mutex<HashMap<String, Arc<Mutex<Slot>>>>,
    /// Última rodada de não lidas por pasta de cada conta (spec 40).
    counted: Mutex<HashMap<String, Instant>>,
}

/// Ação por UID com a geração (UIDVALIDITY) da lista ou mensagem de onde
/// veio. Não há um valor global: cada janela, lista e mensagem leva a sua,
/// e uma listagem nova em outro lugar não "valida" UIDs antigos.
/// Erro `Stale`: a lista guardada da pasta sai do disco e a tela recarrega.
fn stale_check<T>(
    app: &AppHandle,
    id: &str,
    folder: &str,
    result: Result<T, String>,
) -> Result<T, String> {
    if let Err(e) = &result {
        if e.starts_with(papeo_core::mail::STALE_MARK) {
            crate::mail_cache::drop_list(app, id, folder);
            // A geração mudou: as guardadas para ler sem rede saem (spec 42,
            // R11).
            crate::mail_offline::drop_folder(app, id, folder);
        }
    }
    result
}

pub fn init(app: &AppHandle) {
    app.manage(MailReaders::default());
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(60));
        close_idle(&app);
    });
}

/// Fecha as conexões paradas (as em uso ficam).
fn close_idle(app: &AppHandle) {
    let slots: Vec<(String, Arc<Mutex<Slot>>)> = {
        let readers = app.state::<MailReaders>();
        let map = readers.slots.lock().unwrap_or_else(|e| e.into_inner());
        map.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    };
    let accounts: Vec<String> = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        inner
            .config
            .services
            .iter()
            .filter(|s| s.mail.is_some())
            .map(|s| s.id.clone())
            .collect()
    };
    for (id, slot) in slots {
        let Ok(mut slot) = slot.try_lock() else {
            continue;
        };
        let gone = !accounts.contains(&id);
        if slot
            .conn
            .as_ref()
            .is_some_and(|c| gone || c.used.elapsed() >= IDLE_CLOSE)
        {
            if let Some(mut conn) = slot.conn.take() {
                conn.reader.logout();
            }
        }
        if gone {
            *slot = Slot::default();
        }
    }
}

/// Conta saiu do IMAP (removida, dados apagados, "Esqueci o PIN"): fecha
/// a conexão do leitor e esquece tokens e a última mensagem baixada. Uma
/// operação em curso termina com a conexão dela; a próxima não acha a conta.
pub fn forget(app: &AppHandle, id: &str) {
    let Some(readers) = app.try_state::<MailReaders>() else {
        return;
    };
    readers.search.invalidate();
    let slot = readers
        .slots
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(id);
    if let Some(slot) = slot {
        // Sem esperar uma operação em curso (a rede pode demorar).
        if let Ok(mut slot) = slot.try_lock() {
            if let Some(mut conn) = slot.conn.take() {
                conn.reader.logout();
            }
            *slot = Slot::default();
        }
    }
}

/// Conta e senha guardada de `id`.
fn account_of(app: &AppHandle, id: &str) -> Result<(MailAccount, Saved), String> {
    let account = app
        .state::<AppState>()
        .lock()
        .service(id)?
        .mail
        .clone()
        .ok_or(tr("Esta conta não tem o e-mail por IMAP configurado."))?;
    // Fora do lock: arquivo ou cofre do sistema.
    let saved = secrets::read(app, id)
        .filter(|s| s.matches(&account))
        .ok_or(tr("Senha não salva: configure o IMAP da conta de novo."))?;
    Ok((account, saved))
}

/// Mesma conexão: tudo igual menos a assinatura (que não muda o servidor).
fn same_server(a: &MailAccount, b: &MailAccount) -> bool {
    let strip = |m: &MailAccount| MailAccount {
        signature: String::new(),
        signature_html: Default::default(),
        aliases: Vec::new(),
        rules: Vec::new(),
        ..m.clone()
    };
    strip(a) == strip(b)
}

/// Roda `f` com a conexão de leitura da conta (abrindo ou reabrindo).
pub(crate) fn with_reader<T>(
    app: &AppHandle,
    id: &str,
    f: impl FnOnce(&mut Reader<Tls>, &MailAccount) -> Result<T, ImapError>,
) -> Result<T, String> {
    with_reader_cached(app, id, |r, account, _| f(r, account))
}

/// Como `with_reader`, com acesso à última mensagem baixada.
fn with_reader_cached<T>(
    app: &AppHandle,
    id: &str,
    f: impl FnOnce(&mut Reader<Tls>, &MailAccount, &mut Option<LastRaw>) -> Result<T, ImapError>,
) -> Result<T, String> {
    with_reader_slot(app, id, false, None, f).map(|r| r.expect("espera a conexão"))
}

/// Como `with_reader`, mas não espera uma conexão em uso: ocupada, `None`
/// (a rodada de fundo pula e não atrasa a ação da pessoa; spec 40, R8).
pub(crate) fn with_reader_idle<T>(
    app: &AppHandle,
    id: &str,
    f: impl FnOnce(&mut Reader<Tls>, &MailAccount) -> Result<T, ImapError>,
) -> Result<Option<T>, String> {
    with_reader_slot(app, id, true, None, |r, account, _| f(r, account))
}

pub(crate) fn scoped_account(app: &AppHandle, scope: &Scope) -> Result<MailAccount, String> {
    let state = app.state::<AppState>();
    let inner = state.lock();
    let s = inner.service(&scope.id)?;
    if !inner.reader(&scope.id)
        || !scope.permits(s, inner.locked, inner.current_mode().allows(s.context))
    {
        return Err(tr("Conta inválida.").into());
    }
    s.mail.clone().ok_or_else(|| tr("Conta inválida.").into())
}

/// A espera pela conexão, a autenticação e a chamada IMAP podem atravessar
/// uma troca de conta. Nunca aplique um UID da sessão antiga ao novo login.
pub(crate) fn with_scoped_reader<T>(
    app: &AppHandle,
    scope: &Scope,
    f: impl FnOnce(&mut Reader<Tls>, &MailAccount, &mut Option<LastRaw>) -> Result<T, ImapError>,
) -> Result<T, String> {
    scoped_account(app, scope)?;
    let result = with_reader_slot(app, &scope.id, false, Some(scope), f);
    scoped_account(app, scope)?;
    result.map(|r| r.expect("espera a conexão"))
}

fn with_reader_slot<T>(
    app: &AppHandle,
    id: &str,
    idle_only: bool,
    scope: Option<&Scope>,
    f: impl FnOnce(&mut Reader<Tls>, &MailAccount, &mut Option<LastRaw>) -> Result<T, ImapError>,
) -> Result<Option<T>, String> {
    let (account, mut saved) = account_of(app, id)?;
    // Ação da pessoa: o adiantamento sem rede (spec 42, R3) cede.
    if !idle_only {
        crate::mail_offline::note_activity(app);
    }
    let slot = {
        let readers = app.state::<MailReaders>();
        let mut map = readers.slots.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(id.to_owned()).or_default().clone()
    };
    let mut slot = if idle_only {
        match slot.try_lock() {
            Ok(slot) => slot,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Ok(None),
        }
    } else {
        slot.lock().unwrap_or_else(|e| e.into_inner())
    };
    let verify = || -> Result<(), String> {
        if let Some(owner) = scope {
            let expected = scoped_account(app, owner)?;
            if !same_server(&expected, &account) {
                return Err(tr("Conta inválida.").into());
            }
        }
        Ok(())
    };
    verify()?;
    // Conta trocada ou conexão parada há tempo e morta: abre outra.
    let stale = match slot.conn.as_mut() {
        Some(conn) if !same_server(&conn.account, &account) => true,
        Some(conn) if conn.used.elapsed() >= IDLE_CHECK => conn.reader.noop().is_err(),
        Some(_) => false,
        None => true,
    };
    if stale {
        if let Some(mut conn) = slot.conn.take() {
            if !same_server(&conn.account, &account) {
                conn.reader.logout();
                // Outra conta (novo login): os tokens guardados não valem.
                slot.read = None;
                slot.send = None;
                slot.last = None;
            }
        }
        let control = Control::detached();
        let microsoft = account.auth == MailAuth::Microsoft;
        let imap = mail::open(
            app,
            id,
            account.starttls,
            microsoft,
            &mut saved,
            &mut slot.read,
            &control,
        )
        .map_err(|e| describe(&e))?;
        let reader = Reader::new(imap, account.is_gmail()).map_err(|e| describe(&e))?;
        slot.conn = Some(Conn {
            reader,
            account: account.clone(),
            used: Instant::now(),
        });
    }
    let Slot { conn, last, .. } = &mut *slot;
    let conn = conn.as_mut().expect("conexão aberta acima");
    verify()?;
    let result = f(&mut conn.reader, &account, last);
    conn.used = Instant::now();
    // Rede: a conexão morreu. Resposta inesperada: pode ter ficado resto de
    // resposta no fluxo, ou ter sido só uma validação local (nada saiu);
    // um NOOP (que lê até a própria resposta) decide se ela ainda serve.
    let broken = match &result {
        Err(ImapError::Io(_)) => true,
        Err(ImapError::Protocol(_)) => conn.reader.noop().is_err(),
        _ => false,
    };
    if broken {
        slot.conn = None;
    }
    result.map(Some).map_err(|e| describe(&e))
}

/// A mensagem inteira: a guardada da última abertura ou baixada agora (e
/// guardada para o próximo anexo).
fn full_raw(
    r: &mut Reader<Tls>,
    last: &mut Option<LastRaw>,
    folder: &str,
    uid: u32,
    validity: Option<u32>,
) -> Result<Arc<Vec<u8>>, ImapError> {
    if let Some((f, u, v, raw)) = last.as_ref() {
        if f == folder && *u == uid && *v == validity {
            return Ok(raw.clone());
        }
    }
    let raw = Arc::new(r.fetch_raw(folder, uid, false)?.0);
    *last = Some((folder.to_owned(), uid, validity, raw.clone()));
    Ok(raw)
}

fn describe(err: &ImapError) -> String {
    match err {
        ImapError::Auth(_) => tr("O servidor recusou o login. Confira a senha da conta.").into(),
        // Sem conexão: a tela reconhece pela marca (spec 42).
        ImapError::Io(_) => format!("{}{}", papeo_core::mail::OFFLINE_MARK, mail::describe(err)),
        other => mail::describe(other),
    }
}

/// O erro foi de conexão com o servidor (spec 42: só ele cai no guardado).
pub(crate) fn is_offline(err: &str) -> bool {
    err.starts_with(papeo_core::mail::OFFLINE_MARK)
}

/// Roda fora da thread dos comandos (a rede pode demorar).
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

pub async fn folders(app: AppHandle, scope: Scope, refresh: bool) -> Result<Vec<Folder>, String> {
    blocking(move || {
        let id = scope.id.clone();
        let (mut folders, account) = with_scoped_reader(&app, &scope, |r, account, _| {
            Ok((r.folders(refresh)?, account.clone()))
        })?;
        gmail_inbox(&app, &id, &account, &mut folders);
        crate::mail_cache::put_folders(&app, &id, &account, &folders);
        Ok(folders)
    })
    .await
}

/// Tempo de uma rodada de `STATUS` sem `LIST-STATUS` (spec 40, R2).
const COUNT_BUDGET: Duration = Duration::from_secs(3);
/// Intervalo mínimo entre duas rodadas de não lidas da mesma conta (trocar
/// de pasta várias vezes não repete a rodada no servidor).
const COUNT_MIN_GAP: Duration = Duration::from_secs(30);

/// A rodada de não lidas pode rodar agora (a anterior foi há 30 s ou mais).
fn counts_due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|t| now.saturating_duration_since(t) >= COUNT_MIN_GAP)
}

/// Não lidas por pasta (spec 40): uma rodada curta na conexão de leitura.
/// Conexão ocupada com uma ação da pessoa: a rodada pula (`None`).
pub async fn folder_counts(app: AppHandle, id: String) -> Result<Option<Vec<Folder>>, String> {
    blocking(move || {
        let now = Instant::now();
        {
            let readers = app.state::<MailReaders>();
            let mut counted = readers.counted.lock().unwrap_or_else(|e| e.into_inner());
            if !counts_due(counted.get(&id).copied(), now) {
                return Ok(None);
            }
            counted.insert(id.clone(), now);
        }
        let round = with_reader_idle(&app, &id, |r, account| {
            Ok((r.folder_counts(COUNT_BUDGET)?, account.clone()))
        });
        let Ok(Some((mut folders, account))) = round else {
            // Não rodou (conexão ocupada ou erro): a janela de 30 s não vale.
            let readers = app.state::<MailReaders>();
            let mut counted = readers.counted.lock().unwrap_or_else(|e| e.into_inner());
            if counted.get(&id) == Some(&now) {
                counted.remove(&id);
            }
            return round.map(|_| None);
        };
        gmail_inbox(&app, &id, &account, &mut folders);
        crate::mail_cache::put_counts(&app, &id, &account, &folders);
        Ok(Some(folders))
    })
    .await
}

/// Gmail só com a aba Principal (spec 40, R5): a Caixa de Entrada mostra o
/// contador da conta. O lock do estado só por um instante, depois de soltar
/// o da conexão.
pub(crate) fn gmail_inbox(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    folders: &mut [Folder],
) {
    if !account.primary_only() {
        return;
    }
    let count = app
        .state::<AppState>()
        .lock()
        .mail
        .get(id)
        .filter(|l| l.status == crate::state::MailStatus::Ok)
        .map(|l| l.unread);
    core::with_inbox_count(folders, count);
}

/// Pastas e mais novas guardadas da última vez (spec 27), sem rede.
pub async fn cached(app: AppHandle, scope: Scope) -> Result<MailCache, String> {
    blocking(move || {
        let account = scoped_account(&app, &scope)?;
        let cache = crate::mail_cache::get(&app, &scope.id, &account)?;
        scoped_account(&app, &scope)?;
        Ok(cache)
    })
    .await
}

/// Resultados da busca global por pasta (spec 47 R9).
pub const GLOBAL_PER_FOLDER: usize = 5;
/// Buscas IMAP da busca global ao mesmo tempo, no máximo (R12).
const GLOBAL_PARALLEL: usize = 2;

static GLOBAL_RUNNING: Mutex<usize> = Mutex::new(0);
static GLOBAL_FREE: std::sync::Condvar = std::sync::Condvar::new();

/// Vaga entre as `GLOBAL_PARALLEL` buscas globais; solta ao sair.
struct GlobalSlot;

impl GlobalSlot {
    fn take() -> Self {
        let mut running = GLOBAL_RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        while *running >= GLOBAL_PARALLEL {
            running = GLOBAL_FREE.wait(running).unwrap_or_else(|e| e.into_inner());
        }
        *running += 1;
        GlobalSlot
    }
}

impl Drop for GlobalSlot {
    fn drop(&mut self) {
        let mut running = GLOBAL_RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        *running = running.saturating_sub(1);
        GLOBAL_FREE.notify_one();
    }
}

/// Uma mensagem achada pela busca global, com a pasta e a geração dela.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalHit {
    pub folder: String,
    /// `inbox` ou `sent`.
    pub role: &'static str,
    pub validity: Option<u32>,
    pub message: core::Summary,
}

/// Resposta da busca global de uma conta. `state` diz por que não buscou
/// (R11, R19): `ok`, `connecting`, `offline`, `auth`, `noPassword`, `off`
/// (busca no servidor desligada) ou `noReader`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalSearch {
    pub state: &'static str,
    pub hits: Vec<GlobalHit>,
}

/// Situação da conta para a busca global, sem rede (R11, R19).
fn global_state(
    app: &AppHandle,
    scope: &papeo_core::communication::Scope,
    ticket: u64,
) -> &'static str {
    use crate::state::MailStatus;
    if !app.state::<MailReaders>().search.active(ticket) {
        return "off";
    }
    let state = app.state::<AppState>();
    let inner = state.lock();
    let id = &scope.id;
    let has_mail = inner.service(id).is_ok_and(|s| {
        s.mail.is_some() && scope.permits(s, inner.locked, inner.current_mode().allows(s.context))
    });
    if !has_mail || !inner.reader(id) {
        "noReader"
    } else if !inner.config.settings.mail_global_search {
        "off"
    } else {
        match inner.mail.get(id).map(|m| &m.status) {
            Some(MailStatus::Ok) => "ok",
            Some(MailStatus::Offline { .. }) => "offline",
            Some(MailStatus::Auth) => "auth",
            Some(MailStatus::NoPassword) => "noPassword",
            Some(MailStatus::Connecting) | None => "connecting",
        }
    }
}

/// Busca global (spec 47): `UID SEARCH` na Caixa de Entrada e nos Enviados
/// da conta, até 5 por pasta. Só com o vigia da conta conectado (não
/// reconecta por causa da busca); nada é gravado (sem lista guardada, sem
/// endereços conhecidos). O texto vai só ao servidor da própria conta (R18).
pub async fn search_global(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    query: String,
    ticket: u64,
) -> Result<GlobalSearch, String> {
    let query: String = query.chars().filter(|c| !c.is_control()).collect();
    let query = papeo_core::clip(query.trim(), core::QUERY_MAX).to_string();
    let state = global_state(&app, &scope, ticket);
    if state != "ok" || query.is_empty() {
        return Ok(GlobalSearch {
            state,
            hits: Vec::new(),
        });
    }
    blocking(move || {
        let _slot = GlobalSlot::take();
        let readers = app.state::<MailReaders>();
        let current = || readers.search.active(ticket);
        let same = |account: &MailAccount| {
            scope.mail.as_ref().is_some_and(|(user, host, port)| {
                account.user == *user && account.host == *host && account.port == *port
            })
        };
        let mut hits = Vec::new();
        for (folder, role) in [(Role::Inbox, "inbox"), (Role::Sent, "sent")] {
            // Devolve a conexão ao fim de cada pasta. A abertura de mensagens
            // e as ações do leitor têm precedência sobre a busca da paleta.
            let state = global_state(&app, &scope, ticket);
            if state != "ok" {
                return Ok(GlobalSearch {
                    state,
                    hits: Vec::new(),
                });
            }
            let available = with_reader_idle(&app, &scope.id, |r, account| {
                if !current() || !same(account) {
                    return Ok(());
                }
                let folders = r.folders(false)?;
                let path = folders
                    .iter()
                    .find(|f| f.role == Some(folder))
                    .map(|f| f.path.as_str())
                    .or_else(|| (folder == Role::Inbox).then_some("INBOX"));
                if let Some(path) = path {
                    let page = r.search_top_while(path, &query, GLOBAL_PER_FOLDER, current)?;
                    hits.extend(page.messages.into_iter().map(|message| GlobalHit {
                        folder: path.to_owned(),
                        role,
                        validity: page.validity,
                        message,
                    }));
                }
                Ok(())
            })?;
            if available.is_none() {
                return Ok(GlobalSearch {
                    state: "busy",
                    hits,
                });
            }
        }
        let state = global_state(&app, &scope, ticket);
        if state != "ok" {
            hits.clear();
        }
        Ok(GlobalSearch { state, hits })
    })
    .await
}

#[derive(Default)]
pub struct ListOptions {
    pub filter: Filter,
    /// Filtros da pesquisa (spec 66).
    pub terms: SearchTerms,
    pub validity: Option<u32>,
    pub hub: bool,
}

/// Até 50 mensagens depois das `skip` mais novas da pasta ou da busca.
pub async fn list(
    app: AppHandle,
    scope: Scope,
    folder: String,
    skip: u32,
    query: String,
    options: ListOptions,
) -> Result<Page, String> {
    blocking(move || {
        let id = scope.id.clone();
        let ListOptions {
            filter,
            terms,
            validity,
            hub,
        } = options;
        let threads = hub || app.state::<AppState>().lock().config.settings.mail_threads;
        // A primeira leva (`skip` 0) é uma lista nova, com a geração dela.
        // A seguinte continua a lista da tela: precisa ser da mesma geração.
        let result = with_scoped_reader(&app, &scope, |r, account, _| {
            r.set_threads(threads);
            let page = r.list_terms(&folder, skip, &query, filter, &terms)?;
            if skip > 0 && !core::generation_matches(validity, page.validity) {
                return Err(ImapError::Stale);
            }
            let sent = r.role_path(Role::Sent)?.as_deref() == Some(folder.as_str());
            Ok((page, account.clone(), sent))
        });
        let (page, account, sent) = stale_check(&app, &id, &folder, result)?;
        if skip == 0 && query.trim().is_empty() && filter == Filter::All && terms.is_empty() {
            crate::mail_cache::put_list(&app, &id, &account, &folder, &page);
            // Guardadas que a lista nova não trouxe na faixa dela, ou de
            // outra geração da pasta (spec 42, R11, R12).
            if let Some(validity) = page.validity {
                let uids: Vec<u32> = page.messages.iter().map(|m| m.uid).collect();
                crate::mail_offline::drop_missing(&app, &id, &account, &folder, validity, &uids);
            }
        }
        // Consultar a central não agrega ninguém à agenda do leitor.
        if hub {
            scoped_account(&app, &scope)?;
            return Ok(page);
        }
        // Endereços conhecidos (spec 25): de quem escreveu e, nos enviados
        // pela própria conta, para quem. Só na pasta Enviados: em outra, um
        // `De` forjado faria de um golpista alguém conhecido (spec 70).
        let mine = |a: &core::Addr| account.owns(&a.email);
        crate::address_book::note(
            &app,
            &id,
            &account.user,
            page.messages.iter().flat_map(|m| {
                if mine(&m.from) && !sent {
                    Vec::new()
                } else if mine(&m.from) {
                    m.to.iter()
                        .filter(|a| !mine(a))
                        .map(|a| (a, Seen::Sent))
                        .collect::<Vec<_>>()
                } else {
                    vec![(&m.from, Seen::Received)]
                }
            }),
        );
        Ok(page)
    })
    .await
}

/// Quantas mensagens de uma pasta batem com a pesquisa (spec 66, R3). A
/// tela pergunta pasta por pasta: uma ação da pessoa entra entre duas.
pub async fn search_count(
    app: AppHandle,
    scope: Scope,
    folder: String,
    query: String,
    filter: Filter,
    terms: SearchTerms,
) -> Result<u32, String> {
    blocking(move || {
        with_scoped_reader(&app, &scope, |r, _, _| {
            r.count_terms(&folder, &query, filter, &terms)
        })
    })
    .await
}

/// Abre a mensagem e a marca como lida (`peek`: só baixa, para adiantar a
/// próxima da lista).
pub async fn open(
    app: AppHandle,
    scope: Scope,
    folder: String,
    uid: u32,
    peek: bool,
    size: Option<u32>,
    validity: Option<u32>,
) -> Result<MessageView, String> {
    blocking(move || {
        let id = scope.id.clone();
        let result = with_scoped_reader(&app, &scope, |r, account, last| {
            r.check_validity(&folder, validity, false)?;
            let mut opened = r.open_message(&folder, uid, !peek, size)?;
            // Pedido de confirmação de leitura (spec 56, R4, R6): só onde
            // cabe responder e ainda não foi respondido.
            if let Some(to) = opened.view.receipt_to.clone() {
                let key: ReceiptKey = (scope.clone(), folder.clone(), validity, uid);
                let applies = !receipts(|map| map.contains_key(&key))
                    && match receipt_applies(r, account, &folder, &opened.view.from, &to) {
                        Ok(applies) => applies,
                        // A conexão ficou sem condição de uso: o erro sobe
                        // (ela é trocada) em vez de ficar para a ação seguinte.
                        Err(e @ (ImapError::Io(_) | ImapError::Protocol(_))) => return Err(e),
                        Err(_) => false,
                    };
                if !applies {
                    opened.view.receipt_to = None;
                }
            }
            // Convite que pede resposta (spec 69, R1): só onde cabe responder.
            if let Some(item) = opened.view.invitation.as_mut() {
                item.claim(&account.own_addresses());
                if item.reply.is_some() {
                    let applies = match incoming_folder(r, &folder) {
                        Ok(applies) => applies,
                        Err(e @ (ImapError::Io(_) | ImapError::Protocol(_))) => return Err(e),
                        Err(_) => false,
                    };
                    if !applies {
                        item.reply = None;
                    }
                }
                let key: ReceiptKey = (scope.clone(), folder.clone(), validity, uid);
                if let (Some(to), Some(Some(answer))) =
                    (item.reply.as_mut(), invites(|map| map.get(&key).copied()))
                {
                    to.status = answer.partstat().into();
                }
            }
            // Veio aos pedaços (spec 28): o anexo baixa a mensagem inteira.
            if let Some(raw) = opened.raw {
                *last = Some((folder.clone(), uid, validity, Arc::new(raw)));
            }
            let sent = r.role_path(Role::Sent)?.as_deref() == Some(folder.as_str());
            Ok((opened.view, account.clone(), sent))
        });
        // Sem conexão: a cópia guardada, se houver (spec 42, R7); a marca de
        // lida não vai para o servidor depois (R15).
        let result = match result {
            Err(err) if is_offline(&err) => {
                let account = scoped_account(&app, &scope)?;
                match validity
                    .and_then(|v| crate::mail_offline::get(&app, &id, &account, &folder, v, uid))
                {
                    Some(view) => {
                        scoped_account(&app, &scope)?;
                        return Ok(view);
                    }
                    None => Err(err),
                }
            }
            other => other,
        };
        stale_check(&app, &id, &folder, result).map(|(mut view, account, sent)| {
            let owner = account.clone();
            // Guarda para ler sem rede, depois de responder (spec 42, R1,
            // R24). O adiantamento da lista (`peek`) não conta como aberta.
            if let Some(v) = validity {
                crate::mail_offline::mark_stored(&app, &id, &account, &folder, v, &mut view);
                if !peek && crate::mail_offline::enabled(&app) {
                    let (app, id, folder, view) =
                        (app.clone(), id.clone(), folder.clone(), view.clone());
                    std::thread::spawn(move || {
                        let stored =
                            crate::mail_offline::put(&app, &id, &account, &folder, v, &view, None);
                        if stored == crate::mail_offline::Stored::Saved {
                            store_attachments(&app, &id, &account, &folder, v, &view, None);
                        }
                    });
                }
            }
            if !peek {
                let how = if sent && view.from.iter().any(|a| owner.owns(&a.email)) {
                    Seen::Sent
                } else {
                    Seen::Received
                };
                let others = view.to.iter().chain(&view.cc).map(|a| (a, how));
                let from = view.from.iter().map(|a| (a, Seen::Received));
                crate::address_book::note(
                    &app,
                    &id,
                    &owner.user,
                    from.chain(others).filter(|(a, _)| !owner.owns(&a.email)),
                );
            }
            view
        })
    })
    .await
}

pub async fn set_flag(
    app: AppHandle,
    scope: Scope,
    folder: String,
    uids: Vec<u32>,
    flag: String,
    on: bool,
    validity: Option<u32>,
) -> Result<(), String> {
    let flag = match flag.as_str() {
        "seen" => "\\Seen",
        "flagged" => "\\Flagged",
        _ => return Err(tr("Marcação inválida.").into()),
    };
    blocking(move || {
        let id = scope.id.clone();
        let result = with_scoped_reader(&app, &scope, |r, _, _| {
            r.check_validity(&folder, validity, true)?;
            r.set_flags(&folder, &uids, &[flag], on)
        });
        stale_check(&app, &id, &folder, result)
    })
    .await
}

/// Move para uma pasta (`target`) ou para a de um papel (`archive`, `junk`,
/// `inbox`).
pub async fn move_to(
    app: AppHandle,
    scope: Scope,
    folder: String,
    uids: Vec<u32>,
    target: String,
    validity: Option<u32>,
) -> Result<core::Moved, String> {
    blocking(move || {
        let id = scope.id.clone();
        let result = with_scoped_reader(&app, &scope, |r, _, _| {
            r.check_validity(&folder, validity, true)?;
            let role = match target.as_str() {
                "role:archive" => Some(Role::Archive),
                "role:junk" => Some(Role::Junk),
                "role:inbox" => Some(Role::Inbox),
                _ => None,
            };
            let target = match role {
                Some(Role::Archive) => match r.role_path(Role::Archive)? {
                    Some(path) => path,
                    // Gmail: arquivar é tirar da Caixa de Entrada.
                    None => r.role_path(Role::All)?.ok_or_else(|| {
                        ImapError::Rejected(tr("Esta conta não tem pasta de arquivo.").into())
                    })?,
                },
                Some(role) => r
                    .role_path(role)?
                    .ok_or_else(|| ImapError::Rejected(tr("Pasta não encontrada.").into()))?,
                None => target,
            };
            r.moved(&folder, &uids, &target)
        });
        stale_check(&app, &id, &folder, result)
    })
    .await
}

pub async fn delete(
    app: AppHandle,
    scope: Scope,
    folder: String,
    uids: Vec<u32>,
    validity: Option<u32>,
) -> Result<core::Moved, String> {
    blocking(move || {
        let id = scope.id.clone();
        let result = with_scoped_reader(&app, &scope, |r, _, _| {
            r.check_validity(&folder, validity, true)?;
            r.deleted(&folder, &uids)
        });
        stale_check(&app, &id, &folder, result)
    })
    .await
}

pub async fn mark_all_read(app: AppHandle, scope: Scope, folder: String) -> Result<(), String> {
    blocking(move || with_scoped_reader(&app, &scope, |r, _, _| r.mark_all_seen(&folder))).await
}

/// Guarda os anexos que faltam da mensagem guardada (spec 42, R24): um
/// baixar da mensagem inteira, só com a conexão livre (não atrasa a
/// pessoa; ocupada, fica para a próxima abertura). No adiantamento
/// (`prefetch`: o tamanho da mensagem no servidor e o guardado das outras
/// contas), só se a mensagem inteira for pequena (`prefetch_fetch_fits`) e
/// o anexo couber na cota sem tirar nada (spec 49, R10); senão, nada.
fn store_attachments(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    folder: &str,
    validity: u32,
    view: &MessageView,
    prefetch: Option<(u64, u64)>,
) {
    if prefetch.is_some_and(|(size, _)| !papeo_core::mail_offline::prefetch_fetch_fits(size)) {
        return;
    }
    let others = prefetch.map(|(_, others)| others);
    let prefetch = prefetch.is_some();
    let missing = crate::mail_offline::missing_attachments(
        app, id, account, folder, validity, view, prefetch,
    );
    if missing.is_empty() {
        return;
    }
    let uid = view.uid;
    let files = with_reader_slot(app, id, true, None, |r, _, last| {
        r.check_validity(folder, Some(validity), false)?;
        let raw = full_raw(r, last, folder, uid, Some(validity))?;
        Ok(missing
            .iter()
            .filter_map(|&i| core::attachment(&raw, i).map(|f| (i, f)))
            .collect::<Vec<_>>())
    });
    let Ok(Some(files)) = files else {
        return;
    };
    for (index, (name, bytes)) in files {
        crate::mail_offline::put_attachment(
            app, id, account, folder, validity, uid, index, &name, &bytes, others,
        );
    }
}

/// Anexo guardado para ler sem rede, conferido (spec 42, R25): usado mesmo
/// com rede. Sem cópia (ou conferência falhou): `None`, e quem chama baixa.
fn stored_attachment(
    app: &AppHandle,
    scope: &Scope,
    folder: &str,
    uid: u32,
    index: u32,
    validity: Option<u32>,
) -> Option<(String, Vec<u8>)> {
    let validity = validity?;
    if !crate::mail_offline::enabled(app) {
        return None;
    }
    let account = scoped_account(app, scope).ok()?;
    crate::mail_offline::attachment(app, &scope.id, &account, folder, validity, uid, index)
}

pub use papeo_core::prefetch::PrefetchStep;

/// Adianta, com o leitor à vista, uma página da Caixa de Entrada a partir
/// das `skip` mais novas, guardando as que ainda não estão (spec 49, R8):
/// uma por vez, sem marcar como lidas, só com a conexão livre e parando se
/// a pessoa agir, a conexão cair ou a cota encher (R9, R10).
pub async fn prefetch(app: AppHandle, id: String, skip: u32) -> Result<PrefetchStep, String> {
    let Some(start) = crate::mail_offline::begin_prefetch(&app) else {
        return Ok(PrefetchStep::default());
    };
    let result = blocking({
        let app = app.clone();
        move || Ok(prefetch_run(&app, &id, start, skip))
    })
    .await;
    crate::mail_offline::end_prefetch(&app);
    result
}

fn prefetch_run(app: &AppHandle, id: &str, start: u64, skip: u32) -> PrefetchStep {
    papeo_core::prefetch::prefetch_page(
        &mut PrefetchHost {
            app,
            id,
            start,
            account: None,
            others: None,
        },
        skip,
    )
}

/// A conexão e a guarda do app para o laço do núcleo
/// (`papeo_core::prefetch`).
struct PrefetchHost<'a> {
    app: &'a AppHandle,
    id: &'a str,
    /// Marcador de atividade do começo (`begin_prefetch`).
    start: u64,
    /// A conta da conexão, lida junto da lista.
    account: Option<MailAccount>,
    /// O guardado das outras contas conta no modo total (R10); lido uma
    /// vez por passo.
    others: Option<u64>,
}

impl PrefetchHost<'_> {
    fn others(&mut self) -> u64 {
        *self
            .others
            .get_or_insert_with(|| crate::mail_offline::stored_elsewhere(self.app, self.id))
    }
}

impl papeo_core::prefetch::PrefetchHost<Tls> for PrefetchHost<'_> {
    fn with_idle<T>(
        &mut self,
        f: impl FnOnce(&mut Reader<Tls>) -> Result<T, ImapError>,
    ) -> Option<T> {
        let mut account = None;
        let out = with_reader_idle(self.app, self.id, |r, a| {
            account = Some(a.clone());
            f(r)
        });
        if let Some(previous) = self.account.as_ref() {
            if account.as_ref().map(crate::mail_cache::owner)
                != Some(crate::mail_cache::owner(previous))
            {
                return None;
            }
        } else {
            self.account = account;
        }
        out.ok().flatten()
    }

    fn stored(&mut self, folder: &str, validity: u32) -> Vec<u32> {
        let Some(account) = &self.account else {
            return Vec::new();
        };
        crate::mail_offline::index(self.app, self.id, account)
            .into_iter()
            .filter(|s| s.folder == folder && s.validity == validity)
            .flat_map(|s| s.uids)
            .collect()
    }

    fn interrupted(&mut self) -> bool {
        crate::mail_offline::interrupted(self.app, self.start)
    }

    fn room(&mut self, date: i64) -> u64 {
        let others = self.others();
        let Some(account) = &self.account else {
            return 0;
        };
        crate::mail_offline::prefetch_room(self.app, self.id, account, others, date)
    }

    fn batch_size(&self) -> usize {
        4
    }

    fn put_batch(
        &mut self,
        folder: &str,
        validity: u32,
        batch: &[(MessageView, u64)],
    ) -> Vec<papeo_core::prefetch::Put> {
        use crate::mail_offline::Stored;
        use papeo_core::prefetch::Put;
        let others = self.others();
        let Some(account) = &self.account else {
            return Vec::new();
        };
        let mut out: Vec<_> = crate::mail_offline::put_batch(
            self.app,
            self.id,
            account,
            folder,
            validity,
            batch,
            (self.start, others),
        )
        .into_iter()
        .map(|result| match result {
            Stored::Saved => Put::Saved,
            Stored::Skipped => Put::Skipped,
            Stored::Full | Stored::Failed => Put::Stop,
        })
        .collect();
        out.resize(batch.len(), Put::Stop);
        out
    }

    fn attachments(&mut self, folder: &str, validity: u32, view: &MessageView, size: u64) {
        let others = self.others();
        let Some(account) = self.account.clone() else {
            return;
        };
        store_attachments(
            self.app,
            self.id,
            &account,
            folder,
            validity,
            view,
            Some((size, others)),
        );
    }
}

/// Limite dos anexos do editor (o mesmo de `MailComposer.svelte`).
const FORWARD_MAX_BYTES: u64 = 25 * 1024 * 1024;

/// Anexo da original para o editor do encaminhamento (spec 42, R27–R29):
/// conteúdo em base64 ou, indisponível, a razão.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ForwardAttachment {
    pub index: u32,
    pub name: Option<String>,
    pub data: Option<String>,
    pub missing: Option<String>,
}

/// Converte o resultado do núcleo para a tela; sem rede, a razão diz que o
/// anexo não foi guardado para usar sem rede.
pub(crate) fn forward_view(parts: Vec<core::ForwardPart>) -> Vec<ForwardAttachment> {
    use base64::Engine;
    parts
        .into_iter()
        .map(|(index, part)| match part {
            Ok((name, bytes)) => ForwardAttachment {
                index,
                name: Some(name),
                data: Some(base64::engine::general_purpose::STANDARD.encode(bytes)),
                missing: None,
            },
            Err(why) => ForwardAttachment {
                index,
                name: None,
                data: None,
                missing: Some(match why {
                    core::ForwardMissing::TooBig => tr("Os anexos passam de 25 MB.").into(),
                    core::ForwardMissing::NotFound => tr("Anexo não encontrado.").into(),
                    core::ForwardMissing::Failed(e) if is_offline(&e) => {
                        tr("Não foi guardado para usar sem rede.").into()
                    }
                    core::ForwardMissing::Failed(e) => e,
                }),
            },
        })
        .collect()
}

/// Anexos da mensagem para encaminhar (spec 42, R27–R29): a cópia guardada
/// (conferida, R25) e, para os outros, uma busca no servidor. Sem rede, os
/// não guardados voltam indisponíveis, com a razão, sem erro no todo.
pub async fn forward_attachments(
    app: AppHandle,
    scope: Scope,
    folder: String,
    uid: u32,
    indices: Vec<u32>,
    validity: Option<u32>,
) -> Result<Vec<ForwardAttachment>, String> {
    // Sem a geração, os UIDs não têm como ser conferidos: recusa.
    if validity.is_none() {
        return Err(mail::describe(&ImapError::Stale));
    }
    blocking(move || {
        scoped_account(&app, &scope)?;
        let parts = core::forward_parts(
            &indices,
            FORWARD_MAX_BYTES,
            |i| stored_attachment(&app, &scope, &folder, uid, i, validity),
            |missing| {
                let result = with_scoped_reader(&app, &scope, |r, _, last| {
                    r.check_validity(&folder, validity, false)?;
                    // Mensagem enorme: nem baixa (o tamanho vem do servidor,
                    // sem os bytes). O limite do editor é conferido por anexo.
                    let cached = last
                        .as_ref()
                        .is_some_and(|(f, u, v, _)| f == &folder && *u == uid && *v == validity);
                    if !cached && !core::forward_fetch_fits(r.message_size(&folder, uid)?) {
                        return Err(ImapError::Rejected(
                            tr("A mensagem é grande demais para baixar os anexos.").into(),
                        ));
                    }
                    let raw = full_raw(r, last, &folder, uid, validity)?;
                    Ok(missing.iter().map(|&i| core::attachment(&raw, i)).collect())
                });
                stale_check(&app, &scope.id, &folder, result)
            },
        );
        scoped_account(&app, &scope)?;
        Ok(forward_view(parts))
    })
    .await
}

/// Grava o anexo na pasta de downloads e devolve o caminho.
pub async fn save_attachment(
    app: AppHandle,
    scope: Scope,
    folder: String,
    uid: u32,
    index: u32,
    validity: Option<u32>,
) -> Result<String, String> {
    blocking(move || {
        scoped_account(&app, &scope)?;
        let (name, bytes) = match stored_attachment(&app, &scope, &folder, uid, index, validity) {
            Some(file) => file,
            None => {
                let result = with_scoped_reader(&app, &scope, |r, _, last| {
                    r.check_validity(&folder, validity, false)?;
                    let raw = full_raw(r, last, &folder, uid, validity)?;
                    core::attachment(&raw, index)
                        .ok_or_else(|| ImapError::Rejected(tr("Anexo não encontrado.").into()))
                });
                stale_check(&app, &scope.id, &folder, result)?
            }
        };
        scoped_account(&app, &scope)?;
        let dir = crate::downloads::downloads_dir(&app);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = write_new(&dir, &name, &bytes, &crate::downloads::reserved(&app))?;
        Ok(path.to_string_lossy().into_owned())
    })
    .await
}

/// Grava vários anexos de uma mensagem numa pasta nova em Downloads, com o
/// nome do assunto (spec 24), e devolve o caminho da pasta.
pub async fn save_attachments(
    app: AppHandle,
    scope: Scope,
    folder: String,
    uid: u32,
    indices: Vec<u32>,
    subject: String,
    validity: Option<u32>,
) -> Result<String, String> {
    if indices.is_empty() {
        return Err(tr("Anexo não encontrado.").into());
    }
    blocking(move || {
        scoped_account(&app, &scope)?;
        let stored: Option<Vec<_>> = indices
            .iter()
            .map(|&i| stored_attachment(&app, &scope, &folder, uid, i, validity))
            .collect();
        let files = match stored {
            Some(files) => files,
            None => {
                let result = with_scoped_reader(&app, &scope, |r, _, last| {
                    r.check_validity(&folder, validity, false)?;
                    let raw = full_raw(r, last, &folder, uid, validity)?;
                    indices
                        .iter()
                        .map(|&i| {
                            core::attachment(&raw, i).ok_or_else(|| {
                                ImapError::Rejected(tr("Anexo não encontrado.").into())
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()
                });
                stale_check(&app, &scope.id, &folder, result)?
            }
        };
        scoped_account(&app, &scope)?;
        let base = crate::downloads::downloads_dir(&app);
        // Pasta: o assunto sem barras nem pontos (o ponto viraria extensão).
        let name: String = subject
            .replace(['/', '\\', '.'], " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(80)
            .collect();
        let name = papeo_core::safe_file_name(&name);
        let name = if name.trim().is_empty() || name == "download" {
            tr("Anexos").to_string()
        } else {
            name
        };
        let dir = papeo_core::create_unique_dir(&base, &name)
            .map_err(|e| trf("Não deu para salvar o anexo ({erro}).", &[("erro", &e)]))?;
        let mut written: Vec<std::path::PathBuf> = Vec::new();
        for (file, bytes) in files {
            scoped_account(&app, &scope)?;
            let path = write_new(&dir, &file, &bytes, &written)?;
            written.push(path);
        }
        Ok(dir.to_string_lossy().into_owned())
    })
    .await
}

/// Abre o anexo na janela de visualização (spec 21). `false`: o tipo não
/// tem visualização (a tela salva em Downloads).
pub async fn preview_attachment(
    app: AppHandle,
    scope: Scope,
    folder: String,
    uid: u32,
    index: u32,
    validity: Option<u32>,
) -> Result<bool, String> {
    blocking(move || {
        scoped_account(&app, &scope)?;
        let (name, bytes) = match stored_attachment(&app, &scope, &folder, uid, index, validity) {
            Some(file) => file,
            None => {
                let result = with_scoped_reader(&app, &scope, |r, _, last| {
                    r.check_validity(&folder, validity, false)?;
                    let raw = full_raw(r, last, &folder, uid, validity)?;
                    core::attachment(&raw, index)
                        .ok_or_else(|| ImapError::Rejected(tr("Anexo não encontrado.").into()))
                });
                stale_check(&app, &scope.id, &folder, result)?
            }
        };
        scoped_account(&app, &scope)?;
        crate::attachment::show_bytes(&app, &scope.id, &name, &bytes)
    })
    .await
}

/// Transcreve neste computador um anexo de áudio (spec 59, R2): o guardado
/// para ler sem rede ou o do servidor, como em [`preview_attachment`]. O
/// texto volta só para quem pediu (`who`: a janela e o número do pedido).
pub async fn transcribe(
    app: AppHandle,
    who: crate::speech::Ticket,
    scope: Scope,
    folder: String,
    uid: u32,
    index: u32,
    validity: Option<u32>,
) -> Result<String, String> {
    let wipes = crate::lock::wipes();
    // Só a conta, para as guardas: a senha é lida por quem abre a conexão.
    let account = scoped_account(&app, &scope)?;
    let fetch = {
        let (app, scope) = (app.clone(), scope.clone());
        blocking(move || {
            let (_, bytes) = match stored_attachment(&app, &scope, &folder, uid, index, validity) {
                Some(file) => file,
                None => {
                    let result = with_scoped_reader(&app, &scope, |r, _, last| {
                        r.check_validity(&folder, validity, false)?;
                        let raw = full_raw(r, last, &folder, uid, validity)?;
                        core::attachment(&raw, index)
                            .ok_or_else(|| ImapError::Rejected(tr("Anexo não encontrado.").into()))
                    });
                    stale_check(&app, &scope.id, &folder, result)?
                }
            };
            if bytes.len() > papeo_speech::MAX_BYTES {
                return Err(crate::speech::too_big());
            }
            scoped_account(&app, &scope)?;
            Ok(bytes)
        })
    };
    // Bloqueou, a conta saiu ou mudou, ou "Esqueci o PIN": encerra (R8).
    let stop = {
        let app = app.clone();
        move || {
            crate::lock::wipes() != wipes
                || !scoped_account(&app, &scope).is_ok_and(|now| same_server(&now, &account))
        }
    };
    crate::speech::transcribe_for(&app, who, fetch, stop).await
}

/// Grava `bytes` num arquivo novo de `dir` (nome livre reservado pela
/// criação exclusiva: dois salvamentos do mesmo nome não se sobrescrevem).
pub(crate) fn write_new(
    dir: &std::path::Path,
    name: &str,
    bytes: &[u8],
    reserved: &[std::path::PathBuf],
) -> Result<std::path::PathBuf, String> {
    use std::io::Write;
    let fail = |e: std::io::Error| trf("Não deu para salvar o anexo ({erro}).", &[("erro", &e)]);
    std::fs::create_dir_all(dir).map_err(fail)?;
    let (path, mut file) =
        papeo_core::create_unique(dir, &papeo_core::safe_file_name(name), reserved)
            .map_err(fail)?;
    if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err(fail(err));
    }
    drop(file);
    mark_downloaded(&path);
    Ok(path)
}

/// O arquivo tem a marca de baixado da internet (para mantê-la ao trocar o
/// arquivo por uma versão nova).
pub(crate) fn is_marked_downloaded(path: &std::path::Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let (Ok(file), Ok(name)) = (
            std::ffi::CString::new(path.as_os_str().as_bytes()),
            std::ffi::CString::new("com.apple.quarantine"),
        ) else {
            return false;
        };
        // SAFETY: ponteiros válidos durante a chamada; buffer nulo com
        // tamanho 0 só pergunta se o atributo existe.
        let size =
            unsafe { libc::getxattr(file.as_ptr(), name.as_ptr(), std::ptr::null_mut(), 0, 0, 0) };
        size >= 0
    }
    #[cfg(windows)]
    {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        std::fs::metadata(std::path::PathBuf::from(stream)).is_ok()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = path;
        false
    }
}

/// Marca o arquivo como baixado da internet: o sistema avisa antes de abrir
/// um executável (Gatekeeper no macOS, SmartScreen no Windows).
pub(crate) fn mark_downloaded(path: &std::path::Path) {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let value = format!("0083;{secs:x};Papeo;");
        let (Ok(file), Ok(name)) = (
            std::ffi::CString::new(path.as_os_str().as_bytes()),
            std::ffi::CString::new("com.apple.quarantine"),
        ) else {
            return;
        };
        // SAFETY: ponteiros válidos durante a chamada; tamanho do valor exato.
        unsafe {
            libc::setxattr(
                file.as_ptr(),
                name.as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
                0,
            );
        }
    }
    #[cfg(windows)]
    {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let _ = std::fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = path;
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftAttachment {
    pub name: String,
    pub mime: String,
    /// Conteúdo em base64.
    pub data: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    /// Só no processo, nunca recebida do cliente nem guardada nas filas.
    #[serde(skip)]
    pub(crate) permit: Option<MailPermit>,
    /// Origem fixada ao abrir o editor. Filas e rascunhos antigos podem
    /// não ter este campo e conservam a verificação prévia da fila.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<papeo_core::communication::Scope>,
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub bcc: Vec<String>,
    pub subject: String,
    pub body: String,
    /// Texto com formatação (spec 31): HTML do editor, com o marcador da
    /// assinatura; limpo de novo no envio. Sem valor, só o texto.
    #[serde(default)]
    pub body_html: Option<String>,
    /// Resposta: `Message-ID` da original e a cadeia dela.
    #[serde(default)]
    pub in_reply_to: Option<String>,
    #[serde(default)]
    pub references: Vec<String>,
    /// Original respondida (para marcar como respondida).
    #[serde(default)]
    pub reply_folder: Option<String>,
    #[serde(default)]
    pub reply_uid: Option<u32>,
    /// Geração (UIDVALIDITY) da pasta da original quando ela foi aberta: a
    /// marca de respondida só vai se a pasta ainda for a mesma (sem valor:
    /// rascunho de antes deste campo; não marca).
    #[serde(default)]
    pub reply_validity: Option<u32>,
    #[serde(default)]
    pub attachments: Vec<DraftAttachment>,
    /// Rascunho no servidor (spec 18): vira o `Message-ID` das versões
    /// salvas. Só o formato gerado pelo Papeo.
    #[serde(default)]
    pub draft_token: Option<String>,
    /// Rascunho de outro programa aberto no editor: sai ao salvar ou enviar.
    #[serde(default)]
    pub replaces: Option<DraftRef>,
    /// Pede confirmação de leitura a quem receber (spec 56). Arquivo de
    /// antes deste campo (espera do envio, agendado): não pede.
    #[serde(default)]
    pub receipt: bool,
    /// Pede ao servidor a confirmação de entrega (spec 61). Arquivo de
    /// antes deste campo: não pede.
    #[serde(default)]
    pub delivery: bool,
    /// Cria a pendência se ninguém responder em tantos dias (spec 65).
    /// Arquivo de antes deste campo: não lembra.
    #[serde(default)]
    pub remind_days: Option<u32>,
    /// De qual dos "Meus endereços" sai (spec 67). Sem valor, e em arquivo
    /// de antes deste campo: o principal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

/// Mensagem de uma pasta (rascunho de outro programa).
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftRef {
    pub folder: String,
    pub uid: u32,
    /// `Message-ID` do rascunho: confere que o UID ainda é ele antes de
    /// apagar (vazio: o rascunho não tinha, só o `\\Draft` é conferido).
    #[serde(default)]
    pub message_id: String,
    /// Geração (UIDVALIDITY) da pasta quando o rascunho foi aberto: outra
    /// geração, nada é apagado.
    #[serde(default)]
    pub validity: Option<u32>,
}

/// `Message-ID` das versões salvas de um rascunho do Papeo.
fn draft_message_id(token: &str) -> Option<String> {
    crate::outbox::valid_id(token).then(|| format!("<papeo-draft-{token}@papeo.draft>"))
}

/// Token de um rascunho salvo pelo Papeo, pelo `Message-ID` (sem `<>`).
fn token_of(message_id: &str) -> Option<String> {
    let token = message_id
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .strip_prefix("papeo-draft-")?
        .strip_suffix("@papeo.draft")?;
    crate::outbox::valid_id(token).then(|| token.to_owned())
}

/// Rascunho aberto no editor.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedDraft {
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub body: String,
    /// HTML limpo do texto (spec 31), se o rascunho tem formatação.
    pub body_html: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub attachments: Vec<DraftAttachment>,
    pub draft_token: Option<String>,
    pub replaces: Option<DraftRef>,
    /// O rascunho pede confirmação de leitura (spec 56).
    pub receipt: bool,
    /// O rascunho pede confirmação de entrega (spec 61).
    pub delivery: bool,
    /// O rascunho pede o lembrete sem resposta (spec 65).
    pub remind_days: Option<u32>,
    /// O outro endereço escolhido no rascunho, se ainda é da pessoa
    /// (spec 67).
    pub from: Option<String>,
}

/// A lista, o agendamento e a fila de devoluções podem sobreviver à
/// reconfiguração do mesmo id. Itens antigos ainda têm o usuário/host/porta.
pub fn sender_scope(app: &AppHandle, id: &str) -> Result<papeo_core::communication::Scope, String> {
    let state = app.state::<AppState>();
    let inner = state.lock();
    let service = inner.service(id)?;
    if service.mail.is_none() {
        return Err(tr("Conta inválida.").into());
    }
    Ok(papeo_core::communication::Scope::of(service))
}

pub fn belongs_to(scope: &papeo_core::communication::Scope, draft: &Draft, from: &str) -> bool {
    if let Some(owner) = &draft.owner {
        return owner == scope;
    }
    scope
        .mail
        .as_ref()
        .is_some_and(|(user, host, port)| from == format!("{user}@{host}:{port}"))
}

/// Captura a autorização antes de ceder a execução ao cofre, à rede ou
/// à montagem dos anexos. O cliente nunca escolhe a geração.
pub fn authorize_draft(app: &AppHandle, id: &str, mut draft: Draft) -> Result<Draft, String> {
    let owner = draft
        .owner
        .as_ref()
        .filter(|s| s.id == id)
        .ok_or(tr("Conta inválida."))?;
    draft.permit = Some(app.state::<AppState>().lock().mail_permit(owner)?);
    Ok(draft)
}

impl Draft {
    /// Ponto de aceitação sob o lock da fila. Sem acesso ao AppState aqui.
    /// Uma entrega aceita segue a política da fila, mesmo com a tela bloqueada.
    pub(crate) fn accept(&mut self) -> Result<(), String> {
        if self.permit.as_ref().is_some_and(|p| !p.active()) {
            return Err(tr("Conta inválida.").into());
        }
        self.permit = None;
        Ok(())
    }
}

/// O editor deve apresentar a identidade que recebeu ao abrir, inclusive
/// quando uma leitura de anexo termina muito depois do clique. Esta regra
/// não interrompe entregas que já tinham sido explicitamente agendadas.
pub fn interactive_draft<'a>(
    app: &AppHandle,
    id: &str,
    draft: &'a Draft,
) -> Result<&'a Scope, String> {
    let scope = draft
        .owner
        .as_ref()
        .filter(|s| s.id == id)
        .ok_or(tr("Conta inválida."))?;
    if draft.permit.as_ref().is_some_and(|p| !p.active()) {
        return Err(tr("Conta inválida.").into());
    }
    scoped_account(app, scope)?;
    Ok(scope)
}

fn verify_draft(
    app: &AppHandle,
    id: &str,
    draft: &Draft,
    account: &MailAccount,
) -> Result<(), String> {
    if let Some(owner) = &draft.owner {
        let state = app.state::<AppState>();
        let inner = state.lock();
        let current = inner.service(id)?;
        if *owner != papeo_core::communication::Scope::of(current)
            || current
                .mail
                .as_ref()
                .is_none_or(|a| !same_server(a, account))
        {
            return Err(
                tr("A conta de e-mail mudou durante a espera. Confira antes de enviar.").into(),
            );
        }
    }
    Ok(())
}

/// Confere o e-mail como o envio conferiria (endereços, tamanhos, anexos),
/// sem enviar: usado antes da espera para desfazer (spec 16, R5).
pub fn validate(app: &AppHandle, id: &str, draft: &Draft) -> Result<(), String> {
    let account = app
        .state::<AppState>()
        .lock()
        .service(id)?
        .mail
        .clone()
        .ok_or(tr("Esta conta não tem o e-mail por IMAP configurado."))?;
    verify_draft(app, id, draft, &account)?;
    build(&account, draft).map(|_| ())
}

/// Monta a mensagem (sem enviar).
fn build(account: &MailAccount, draft: &Draft) -> Result<lettre::Message, String> {
    build_as(account, draft, None)
}

/// Monta a mensagem; com `draft_id`, como rascunho: aceita ficar sem
/// destinatário, guarda o Cco e usa esse `Message-ID`.
fn build_as(
    account: &MailAccount,
    draft: &Draft,
    draft_id: Option<&str>,
) -> Result<lettre::Message, String> {
    use base64::Engine;
    use lettre::message::header::ContentType;
    use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
    // Só um endereço cadastrado pela pessoa (spec 67, R4). O rascunho salva
    // mesmo assim, pelo principal: quem recusa é o envio.
    let sender = match draft.from.as_deref().map(str::trim) {
        None | Some("") => account.user.as_str(),
        Some(chosen) if account.owns(chosen) => chosen,
        Some(_) if draft_id.is_some() => account.user.as_str(),
        Some(chosen) => {
            return Err(trf(
                "{endereco} não está mais em Meus endereços. Escolha outro remetente.",
                &[("endereco", &papeo_core::clip(chosen, 80))],
            ))
        }
    };
    let from: Mailbox = sender
        .parse()
        .map_err(|_| tr("O usuário da conta não é um endereço de e-mail.").to_owned())?;
    // Rascunho: endereço ainda incompleto ("ana@") não impede salvar; vai
    // num cabeçalho próprio do Papeo e volta ao editor ao reabrir.
    let mut unparsed: Vec<(&'static str, Vec<String>)> = Vec::new();
    let mut parse = |list: &[String], header: &'static str| -> Result<Vec<Mailbox>, String> {
        let mut ok = Vec::new();
        let mut bad = Vec::new();
        for a in list.iter().map(|a| a.trim()).filter(|a| !a.is_empty()) {
            match a.parse::<Mailbox>() {
                Ok(m) => ok.push(m),
                Err(_) if draft_id.is_some() => bad.push(papeo_core::clip(a, 300)),
                Err(_) => {
                    return Err(trf(
                        "Endereço inválido: {endereco}",
                        &[("endereco", &papeo_core::clip(a, 80))],
                    ));
                }
            }
        }
        if !bad.is_empty() {
            unparsed.push((header, bad));
        }
        Ok(ok)
    };
    let to = parse(&draft.to, core::UNPARSED_TO)?;
    let cc = parse(&draft.cc, core::UNPARSED_CC)?;
    let bcc = parse(&draft.bcc, core::UNPARSED_BCC)?;
    if draft_id.is_none() && to.is_empty() && cc.is_empty() && bcc.is_empty() {
        return Err(tr("Informe para quem enviar.").into());
    }
    if to.len() + cc.len() + bcc.len() > RECIPIENTS_MAX {
        return Err(tr("Destinatários demais.").into());
    }
    // As imagens do texto (spec 64, R6) contam com os anexos, não no texto.
    let (image_chars, image_bytes) = draft
        .body_html
        .as_deref()
        .map(papeo_core::signature::embedded_images)
        .unwrap_or_default();
    if draft.body.len() > BODY_MAX
        || draft
            .body_html
            .as_ref()
            .is_some_and(|h| h.len() - image_chars > BODY_MAX)
    {
        return Err(tr("Texto longo demais.").into());
    }
    let too_big = || {
        if image_bytes > 0 {
            tr("Os anexos e as imagens do texto passam de 25 MB.").to_owned()
        } else {
            tr("Os anexos passam de 25 MB.").to_owned()
        }
    };
    if image_bytes > ATTACHMENTS_MAX {
        return Err(too_big());
    }
    let subject: String = draft.subject.chars().filter(|c| !c.is_control()).collect();
    let mut builder = lettre::Message::builder()
        .from(from.clone())
        .subject(papeo_core::clip(subject.trim(), 500));
    if let Some(id) = draft_id {
        // Rascunho não é enviado: o envelope (exigido pelo lettre) aponta
        // para o próprio remetente e o Cco fica no cabeçalho.
        let envelope =
            lettre::address::Envelope::new(Some(from.email.clone()), vec![from.email.clone()])
                .map_err(|e| e.to_string())?;
        builder = builder
            .message_id(Some(id.to_owned()))
            .keep_bcc()
            .envelope(envelope);
    }
    for m in to {
        builder = builder.to(m);
    }
    for m in cc {
        builder = builder.cc(m);
    }
    for m in bcc {
        builder = builder.bcc(m);
    }
    for (name, list) in unparsed {
        use lettre::message::header::{HeaderName, HeaderValue};
        builder = builder.raw_header(HeaderValue::new(
            HeaderName::new_from_ascii_str(name),
            core::encode_unparsed(&list),
        ));
    }
    // Confirmação de leitura (spec 56): pedida para o endereço da conta.
    // No rascunho também, para a escolha voltar ao editor. Endereço que
    // não é simples (fora do ASCII) não vai cru para o cabeçalho.
    if draft.receipt {
        use lettre::message::header::{HeaderName, HeaderValue};
        match core::receipt_address(from.email.as_ref()) {
            Some(own) => {
                builder = builder.raw_header(HeaderValue::new(
                    HeaderName::new_from_ascii_str(core::RECEIPT_HEADER),
                    own,
                ));
            }
            // No envio, a pessoa fica sabendo; o rascunho salva sem o pedido.
            None if draft_id.is_none() => {
                return Err(tr("O endereço desta conta não serve para receber confirmação de leitura. Desligue a opção para enviar.").into());
            }
            None => {}
        }
    }
    // Confirmação de entrega (spec 61): o pedido vai no envelope, não na
    // mensagem. A escolha só fica no rascunho, para voltar ao editor.
    if draft.delivery && draft_id.is_some() {
        use lettre::message::header::{HeaderName, HeaderValue};
        builder = builder.raw_header(HeaderValue::new(
            HeaderName::new_from_ascii_str(core::DELIVERY_HEADER),
            "1".to_owned(),
        ));
    }
    // Remetente que saiu de Meus endereços (spec 67, R4): volta ao editor.
    if let Some(chosen) = draft.from.as_deref().map(str::trim) {
        if draft_id.is_some() && !account.owns(chosen) && core::from_header(chosen) {
            use lettre::message::header::{HeaderName, HeaderValue};
            builder = builder.raw_header(HeaderValue::new(
                HeaderName::new_from_ascii_str(core::FROM_HEADER),
                chosen.to_owned(),
            ));
        }
    }
    // Lembrete sem resposta (spec 65): a escolha fica só no rascunho; no
    // envio, um identificador próprio para achar a cópia e a resposta.
    if let Some(days) = core::remind_days(draft.remind_days) {
        use lettre::message::header::{HeaderName, HeaderValue};
        builder = if draft_id.is_some() {
            builder.raw_header(HeaderValue::new(
                HeaderName::new_from_ascii_str(core::REMIND_HEADER),
                days.to_string(),
            ))
        } else {
            builder.message_id(Some(format!(
                "<{}@{}>",
                crate::outbox::new_id(),
                from.email.domain()
            )))
        };
    }
    let msg_id = |id: &str| -> Option<String> {
        let id = id.trim().trim_start_matches('<').trim_end_matches('>');
        (!id.is_empty()
            && id.len() < 1000
            && !id
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || c == '<' || c == '>'))
        .then(|| format!("<{id}>"))
    };
    if let Some(parent) = draft.in_reply_to.as_deref().and_then(msg_id) {
        builder = builder.in_reply_to(parent.clone());
        let mut chain: Vec<String> = draft.references.iter().filter_map(|r| msg_id(r)).collect();
        if !chain.contains(&parent) {
            chain.push(parent);
        }
        let keep = chain.len().saturating_sub(20);
        builder = builder.references(chain[keep..].join(" "));
    }
    let body = draft.body.replace("\r\n", "\n");
    let text = SinglePart::plain(body.clone());
    // Assinatura formatada no corpo sem mudanças (spec 22): texto + HTML,
    // com as imagens dentro do e-mail.
    // Com formatação (spec 31): o HTML do editor, limpo de novo aqui.
    let html = match draft.body_html.as_deref().filter(|h| !h.trim().is_empty()) {
        Some(edited) => Some(papeo_core::signature::html_body(
            &body,
            edited,
            &account.signature,
            &account.signature_html,
        )),
        None => {
            papeo_core::signature::html_message(&body, &account.signature, &account.signature_html)
        }
    };
    let rich = html.map(|html| {
        let (html, images) =
            papeo_core::signature::inline_images(&html, &papeo_core::new_item_id());
        let mut related = MultiPart::related().singlepart(SinglePart::html(html));
        for image in images {
            let mime = ContentType::parse(&image.mime).unwrap_or_else(|_| {
                ContentType::parse("application/octet-stream").expect("tipo fixo")
            });
            related = related.singlepart(Attachment::new_inline(image.cid).body(image.bytes, mime));
        }
        MultiPart::alternative()
            .singlepart(text.clone())
            .multipart(related)
    });
    if draft.attachments.is_empty() {
        return match rich {
            Some(alternative) => builder.multipart(alternative),
            None => builder.singlepart(text),
        }
        .map_err(|e| e.to_string());
    }
    let mut total = image_bytes;
    let mut multipart = match rich {
        Some(alternative) => MultiPart::mixed().multipart(alternative),
        None => MultiPart::mixed().singlepart(text),
    };
    for file in &draft.attachments {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(file.data.as_bytes())
            .map_err(|_| tr("Anexo inválido.").to_owned())?;
        total += bytes.len();
        if total > ATTACHMENTS_MAX {
            return Err(too_big());
        }
        let mime = ContentType::parse(&file.mime)
            .unwrap_or_else(|_| ContentType::parse("application/octet-stream").expect("tipo fixo"));
        let name = papeo_core::safe_file_name(&file.name);
        multipart = multipart.singlepart(Attachment::new(name).body(bytes, mime));
    }
    builder.multipart(multipart).map_err(|e| e.to_string())
}

/// Envia por SMTP; guarda em Enviados (se o provedor não guarda sozinho) e
/// marca a original como respondida.
///
/// Falha em que o SMTP já tinha o e-mail e não respondeu (`unsure`) diz
/// que ele pode ter saído, para a pessoa conferir antes de mandar de novo.
pub async fn send(app: AppHandle, id: String, draft: Draft) -> Result<(), String> {
    send_full(app, id, draft, None)
        .await
        .map_err(|f| f.message())
}

/// Como `send`, sem juntar a dúvida ao texto (a fila de envio a guarda).
pub async fn send_full(
    app: AppHandle,
    id: String,
    draft: Draft,
    expected: Option<String>,
) -> Result<(), SendFailure> {
    tauri::async_runtime::spawn_blocking(move || send_checked(app, id, draft, expected.as_deref()))
        .await
        .unwrap_or_else(|e| Err(e.to_string().into()))
}

/// Falha de um envio. `unsure`: o SMTP não respondeu (tempo esgotado,
/// conexão caída depois de começar), então a mensagem pode ter saído
/// (spec 41: o agendado vira "pode ter sido enviado", não "Falhou").
#[derive(Debug)]
pub struct SendFailure {
    pub text: String,
    pub unsure: bool,
}

impl SendFailure {
    /// Texto para a pessoa: com a dúvida, avisa que pode ter saído.
    pub fn message(self) -> String {
        if self.unsure {
            trf(
                "Pode ter sido enviado: {erro}. Confira em Enviados antes de mandar de novo.",
                &[("erro", &self.text)],
            )
        } else {
            self.text
        }
    }
}

impl From<String> for SendFailure {
    fn from(text: String) -> Self {
        Self {
            text,
            unsure: false,
        }
    }
}

impl From<&str> for SendFailure {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

/// Servidor de envio da conta, onde o app conecta (envio e checagem de rede
/// do agendado).
pub(crate) fn smtp_of(account: &papeo_core::mail::MailAccount) -> papeo_core::mail::SmtpServer {
    #[allow(unused_mut)]
    let mut server = account.smtp();
    // Autoteste: o SMTP falso escuta numa porta livre (o macOS não deixa
    // escutar na 465 sem root).
    #[cfg(feature = "selftest")]
    if let Some(port) = crate::selftest::smtp_port() {
        server.port = port;
    }
    server
}

/// Envia no thread de quem chama (o envio agendado já roda num thread
/// próprio), dizendo se a falha deixa dúvida.
pub fn send_checked(
    app: AppHandle,
    id: String,
    draft: Draft,
    expected: Option<&str>,
) -> Result<(), SendFailure> {
    let (account, mut saved) = account_of(&app, &id)?;
    let built = crate::state::now_secs() as i64;
    let email = build(&account, &draft)?;
    verify_draft(&app, &id, &draft, &account)?;
    if expected.is_none() {
        interactive_draft(&app, &id, &draft)?;
    }
    let dsn = submit(
        &app,
        &id,
        &account,
        &mut saved,
        Outgoing {
            email: &email,
            delivery: draft.delivery,
            permit: draft.permit.as_ref(),
        },
        expected,
    )?;
    // Confirmação de entrega pedida e o servidor não aceita (spec 61, R3):
    // a mensagem saiu sem o pedido, e a pessoa fica sabendo.
    if dsn == Dsn::Unsupported {
        crate::scheduled::notice(
            &app,
            &id,
            tr("E-mail enviado sem o pedido de confirmação de entrega: o servidor de envio desta conta não aceitou esse pedido.").into(),
        );
    }
    // Já enviado. Se a conta saiu, não escrever histórico ou marcas na nova.
    if verify_draft(&app, &id, &draft, &account).is_err() {
        return Ok(());
    }
    note_recipients(&app, &id, &account, &draft);
    let raw = email.formatted();
    let reminder = reminder_of(&draft, &email, built);
    // Depois de enviado, o resto é melhor esforço: falhar aqui não
    // desfaz o envio.
    let _ = with_reader(&app, &id, |r, live| {
        if !same_server(&account, live) {
            return Ok(());
        }
        if !live.saves_sent() {
            if let Some(sent) = r.role_path(Role::Sent)? {
                r.append(&sent, &raw)?;
            }
        }
        if let (Some(folder), Some(uid)) = (&draft.reply_folder, draft.reply_uid) {
            r.check_validity(folder, draft.reply_validity, true)?;
            r.set_flags(folder, &[uid], &["\\Answered"], true)?;
        }
        Ok(())
    });
    // O rascunho deste e-mail sai do servidor (melhor esforço).
    let _ = with_reader(&app, &id, |r, live| {
        if !same_server(&account, live) {
            return Ok(());
        }
        drop_draft(r, draft.draft_token.as_deref(), draft.replaces.as_ref())
    });
    if let Some((scope, sent, days)) = reminder {
        crate::reminders::after_send(&app, scope, sent, days);
    }
    Ok(())
}

/// O lembrete sem resposta pedido neste e-mail (spec 65).
fn reminder_of(
    draft: &Draft,
    email: &lettre::Message,
    built: i64,
) -> Option<(Scope, crate::reminders::Sent, u32)> {
    let days = core::remind_days(draft.remind_days)?;
    let scope = draft.owner.clone()?;
    let headers = email.headers();
    let person = [&draft.to, &draft.cc, &draft.bcc]
        .into_iter()
        .flatten()
        .map(|a| a.trim())
        .find(|a| !a.is_empty())?;
    let address: lettre::message::Mailbox = person.parse().ok()?;
    let sent = crate::reminders::Sent {
        message_id: headers
            .get::<lettre::message::header::MessageId>()?
            .as_ref()
            .to_owned(),
        subject: headers
            .get::<lettre::message::header::Subject>()
            .map(|s| s.as_ref().to_owned())
            .unwrap_or_default(),
        person: address
            .name
            .clone()
            .unwrap_or_else(|| address.email.to_string()),
        peer: address.email.to_string(),
        built,
    };
    Some((scope, sent, days))
}

/// Entrega `email` pelo servidor de envio da conta (login por senha ou
/// pela Microsoft), sem guardar nada. `delivery`: pede a confirmação de
/// entrega (spec 61); a resposta diz se o pedido foi.
fn submit(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    saved: &mut Saved,
    outgoing: Outgoing<'_>,
    expected: Option<&str>,
) -> Result<Dsn, SendFailure> {
    let (server, custom) = crate::relay::resolve(app, id, account, expected)?;
    let microsoft = account.auth == MailAuth::Microsoft;
    if let Some(login) = custom {
        return smtp_send(
            &server,
            &login.relay.user,
            &login.password,
            false,
            Some(outgoing),
        )
        .map_err(SmtpError::failure);
    }
    if microsoft {
        let slot = {
            let readers = app.state::<MailReaders>();
            let mut map = readers.slots.lock().unwrap_or_else(|e| e.into_inner());
            map.entry(id.to_owned()).or_default().clone()
        };
        let mut access = slot.lock().unwrap_or_else(|e| e.into_inner()).send.clone();
        let before = access.as_ref().map(|a| a.0.clone());
        let token = |access: &mut mail::Access, saved: &mut Saved| {
            mail::microsoft_token(
                app,
                id,
                saved,
                access,
                &Control::detached(),
                crate::microsoft::Scope::Send,
            )
            .map_err(|e| match e {
                ImapError::Auth(_) => {
                    tr("Para enviar, entre de novo com a conta da Microsoft (o login antigo só liberava a leitura).").to_owned()
                }
                other => mail::describe(&other),
            })
        };
        let first = token(&mut access, saved)?;
        // Usou o guardado (não acabou de renovar): só esse pode estar
        // revogado sem a Microsoft ter avisado.
        let reused = before.is_some() && access.as_ref().map(|a| &a.0) == before.as_ref();
        let mut result = smtp_send(&server, &saved.user, &first, true, Some(outgoing));
        if matches!(result, Err(SmtpError::AuthRefused(_))) {
            // Recusado: sai do guardado já, mesmo que renovar falhe
            // abaixo (o próximo envio não tenta o mesmo de novo).
            slot.lock().unwrap_or_else(|e| e.into_inner()).send = None;
            access = None;
            // Token guardado recusado no AUTH (revogado ou vencido
            // durante o repouso): renova e tenta uma vez. A recusa do
            // AUTH vem antes da mensagem, então repetir não duplica.
            if reused {
                let fresh = token(&mut access, saved)?;
                result = smtp_send(&server, &saved.user, &fresh, true, Some(outgoing));
                if matches!(result, Err(SmtpError::AuthRefused(_))) {
                    access = None;
                }
            }
        }
        slot.lock().unwrap_or_else(|e| e.into_inner()).send = access;
        result.map_err(SmtpError::failure)
    } else {
        let secret = account.login_secret(&saved.secret);
        smtp_send(&server, &saved.user, &secret, false, Some(outgoing)).map_err(SmtpError::failure)
    }
}

type ReceiptKey = (Scope, String, Option<u32>, u32);

/// Confirmações de leitura respondidas (`true`) ou sendo respondidas
/// (`false`) nesta execução, por conta, pasta, geração e UID (spec 56, R6,
/// R7): dois cliques não enviam duas, e o servidor que não guarda a marca
/// `$MDNSent` não faz o Papeo perguntar de novo.
static RECEIPTS: Mutex<Option<HashMap<ReceiptKey, bool>>> = Mutex::new(None);

fn receipts<T>(f: impl FnOnce(&mut HashMap<ReceiptKey, bool>) -> T) -> T {
    let mut guard = RECEIPTS.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::new))
}

/// Reserva a resposta de uma mensagem. `None`: reservada agora; senão, já
/// havia uma, respondida (`true`) ou em curso (`false`).
fn reserve_receipt(key: &ReceiptKey) -> Option<bool> {
    receipts(|map| match map.get(key) {
        Some(done) => Some(*done),
        None => {
            map.insert(key.clone(), false);
            None
        }
    })
}

/// Fecha a reserva: respondida (fica até o Papeo fechar) ou solta (falhou
/// sem nada ter saído; a pessoa pode tentar de novo).
fn settle_receipt(key: ReceiptKey, answered: bool) {
    receipts(|map| {
        if answered {
            map.insert(key, true);
        } else {
            map.remove(&key);
        }
    });
}

/// O pedido de confirmação de leitura vale nesta pasta, para esta conta
/// (spec 56, R4)? Não vale em Enviados, Rascunhos e Spam, em mensagem da
/// própria pessoa, nem quando o endereço da conta não pode ir no
/// relatório. Erro ao ler as pastas volta a quem chamou.
fn receipt_applies(
    r: &mut Reader<Tls>,
    account: &MailAccount,
    folder: &str,
    from: &[core::Addr],
    to: &str,
) -> Result<bool, ImapError> {
    let own = |email: &str| account.owns(email);
    if own(to) || from.iter().any(|a| own(&a.email)) {
        return Ok(false);
    }
    if core::receipt_address(account.user.trim()).is_none() {
        return Ok(false);
    }
    incoming_folder(r, folder)
}

/// Pasta de mensagens recebidas: nem Enviados, Rascunhos ou Spam.
fn incoming_folder(r: &mut Reader<Tls>, folder: &str) -> Result<bool, ImapError> {
    for role in [Role::Sent, Role::Drafts, Role::Junk] {
        if r.role_path(role)?.as_deref() == Some(folder) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// A mensagem da confirmação de leitura (spec 56, R5): de quem leu para o
/// endereço pedido, com o relatório montado pelo núcleo.
fn receipt_message(
    account: &MailAccount,
    report: &core::ReceiptReport,
) -> Result<lettre::Message, String> {
    use lettre::message::header::{ContentTransferEncoding, ContentType, MIME_VERSION_1_0};
    use lettre::message::{Body, Mailbox};
    let failed = || tr("Não foi possível montar a confirmação de leitura.").to_owned();
    let from: Mailbox = account
        .user
        .parse()
        .map_err(|_| tr("O usuário da conta não é um endereço de e-mail.").to_owned())?;
    let to: Mailbox = report.to.parse().map_err(|_| failed())?;
    let content_type = ContentType::parse(&report.content_type).map_err(|_| failed())?;
    // O relatório já vem pronto (7bit) do núcleo; o lettre só aceitaria
    // como 7bit linhas de até 74 caracteres, e o identificador da mensagem
    // original pode passar disso. Vale o limite do SMTP, conferido aqui.
    let seven_bit = report.body.is_ascii()
        && !report.body.contains('\0')
        && report
            .body
            .split("\r\n")
            .all(|line| line.len() <= 998 && !line.contains(['\r', '\n']));
    if !seven_bit {
        return Err(failed());
    }
    let body = Body::dangerous_pre_encoded(
        report.body.clone().into_bytes(),
        ContentTransferEncoding::SevenBit,
    );
    let subject: String = report.subject.chars().filter(|c| !c.is_control()).collect();
    let mut builder = lettre::Message::builder()
        .from(from)
        .to(to)
        .subject(subject)
        .header(MIME_VERSION_1_0)
        .header(content_type);
    if let Some(id) = &report.message_id {
        builder = builder.in_reply_to(id.clone()).references(id.clone());
    }
    builder.body(body).map_err(|_| failed())
}

/// Responde ao pedido de confirmação de leitura de uma mensagem (spec 56):
/// `send` envia a confirmação; sem ele, só registra que a pessoa não quis.
/// Vale o que o servidor diz da mensagem agora, não o que a tela mostrava.
///
/// `Ok`: o pedido está respondido e o aviso some; com texto, há algo a
/// dizer à pessoa (já tinha sido respondido, a mensagem não pede, ou o
/// servidor de envio não respondeu e a confirmação pode ter saído). `Err`:
/// nada saiu e o aviso continua.
pub async fn receipt(
    app: AppHandle,
    scope: Scope,
    folder: String,
    uid: u32,
    validity: Option<u32>,
    send: bool,
) -> Result<Option<String>, String> {
    let permit = app.state::<AppState>().lock().mail_permit(&scope)?;
    blocking(move || {
        scoped_account(&app, &scope)?;
        let key: ReceiptKey = (scope.clone(), folder.clone(), validity, uid);
        // Reserva antes de tudo: o segundo pedido da mesma mensagem para aqui.
        match reserve_receipt(&key) {
            Some(true) => {
                return Ok(Some(
                    tr("Esta confirmação de leitura já foi respondida.").into(),
                ))
            }
            Some(false) => {
                return Err(tr("Esta confirmação de leitura já está sendo respondida.").into())
            }
            None => {}
        }
        let mut hold = ReceiptHold(Some(key));
        let result = receipt_now(&app, &scope, &folder, uid, validity, send, &permit);
        if let Some(key) = hold.0.take() {
            settle_receipt(key, result.is_ok());
        }
        result
    })
    .await
}

/// Reserva em curso: se o pedido parar no meio sem fechá-la (pânico), ela
/// é solta, em vez de ficar "sendo respondida" até o Papeo fechar.
struct ReceiptHold(Option<ReceiptKey>);

impl Drop for ReceiptHold {
    fn drop(&mut self) {
        if let Some(key) = self.0.take() {
            settle_receipt(key, false);
        }
    }
}

fn receipt_now(
    app: &AppHandle,
    scope: &Scope,
    folder: &str,
    uid: u32,
    validity: Option<u32>,
    send: bool,
    permit: &MailPermit,
) -> Result<Option<String>, String> {
    let id = scope.id.as_str();
    let (account, mut saved) = account_of(app, id)?;
    let active = || -> Result<(), String> {
        if !permit.active() || !same_server(&scoped_account(app, scope)?, &account) {
            return Err(tr("Conta inválida.").into());
        }
        Ok(())
    };
    active()?;
    let result = with_scoped_reader(app, scope, |r, account, _| {
        r.check_validity(folder, validity, true)?;
        let (header, done) = r.receipt_header(folder, uid)?;
        let view = core::message_view(uid, &header);
        let applies = match view.receipt_to.as_deref() {
            Some(to) => receipt_applies(r, account, folder, &view.from, to)?,
            None => false,
        };
        Ok((header, done, applies))
    });
    let (header, done, applies) = stale_check(app, id, folder, result)?;
    if done {
        return Ok(Some(
            tr("Esta confirmação de leitura já foi respondida.").into(),
        ));
    }
    let Some(report) = applies
        .then(|| core::receipt_report(&header, &account.user))
        .flatten()
    else {
        return Ok(Some(
            tr("Esta mensagem não pede confirmação de leitura.").into(),
        ));
    };
    let mut notice = None;
    if send {
        let email = receipt_message(&account, &report)?;
        active()?;
        match submit(
            app,
            id,
            &account,
            &mut saved,
            Outgoing {
                email: &email,
                delivery: false,
                permit: Some(permit),
            },
            None,
        ) {
            Ok(_) => {}
            // Sem resposta do servidor depois de entregue o texto: pode ter
            // saído. Conta como respondida (um segundo envio duplicaria, e
            // não há cópia em Enviados para conferir), com o alerta.
            Err(f) if f.unsure => {
                notice = Some(trf(
                    "A confirmação de leitura pode ter sido enviada: {erro}",
                    &[("erro", &f.text)],
                ));
            }
            Err(f) => {
                return Err(trf(
                    "Não foi possível enviar a confirmação de leitura: {erro}",
                    &[("erro", &f.text)],
                ));
            }
        }
    }
    // A marca no servidor é melhor esforço (há servidor que não guarda
    // palavras-chave): nesta execução, a reserva já responde.
    let _ = with_scoped_reader(app, scope, |r, _, _| {
        r.check_validity(folder, validity, true)?;
        r.mark_receipt(folder, uid)
    });
    Ok(notice)
}

/// Convites respondidos (com a resposta) ou sendo respondidos (`None`)
/// nesta execução (spec 69): dois cliques não enviam duas respostas.
static INVITES: Mutex<Option<HashMap<ReceiptKey, Option<Answer>>>> = Mutex::new(None);

fn invites<T>(f: impl FnOnce(&mut HashMap<ReceiptKey, Option<Answer>>) -> T) -> T {
    let mut guard = INVITES.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::new))
}

/// Resposta em curso: ao sair, guarda a resposta que foi ou volta à de
/// antes (nada saiu, ou o pedido parou no meio).
struct InviteHold {
    key: ReceiptKey,
    answer: Option<Answer>,
}

impl InviteHold {
    fn reserve(key: ReceiptKey) -> Option<Self> {
        invites(|map| match map.insert(key.clone(), None) {
            // Já em curso.
            Some(None) => None,
            Some(before) => Some(Self {
                key,
                answer: before,
            }),
            None => Some(Self { key, answer: None }),
        })
    }
}

impl Drop for InviteHold {
    fn drop(&mut self) {
        invites(|map| match self.answer {
            Some(answer) => {
                map.insert(self.key.clone(), Some(answer));
            }
            None => {
                map.remove(&self.key);
            }
        });
    }
}

/// A mensagem da resposta: um texto para quem lê e o `REPLY` para a agenda
/// do organizador.
fn invitation_message(
    request: &papeo_core::invitation::Request,
    answer: Answer,
    stamp: &str,
) -> Result<lettre::Message, String> {
    use lettre::message::header::ContentType;
    use lettre::message::{Mailbox, MultiPart, SinglePart};
    let failed = || tr("Não foi possível montar a resposta do convite.").to_owned();
    let from: Mailbox = request.to.from.parse().map_err(|_| failed())?;
    let to: Mailbox = request.to.organizer.parse().map_err(|_| failed())?;
    let title = if request.title.is_empty() {
        tr("(sem título)")
    } else {
        request.title.as_str()
    };
    let subject = match answer {
        Answer::Accepted => trf("Aceito: {titulo}", &[("titulo", &title)]),
        Answer::Tentative => trf("Talvez: {titulo}", &[("titulo", &title)]),
        Answer::Declined => trf("Recusado: {titulo}", &[("titulo", &title)]),
    };
    let calendar =
        ContentType::parse("text/calendar; method=REPLY; charset=utf-8").map_err(|_| failed())?;
    lettre::Message::builder()
        .from(from)
        .to(to)
        .subject(papeo_core::clip(&subject, 500))
        .multipart(
            MultiPart::alternative()
                .singlepart(SinglePart::plain(format!(
                    "{subject}\n{}\n",
                    request.to.from
                )))
                .singlepart(
                    SinglePart::builder()
                        .header(calendar)
                        .body(request.reply(answer, stamp)),
                ),
        )
        .map_err(|_| failed())
}

/// Responde a um convite de reunião (spec 69), só pelo clique da pessoa.
/// Vale o convite lido agora no servidor. `Ok` com texto: há algo a dizer
/// (a resposta pode ter saído). `Err`: nada saiu.
pub async fn invitation_reply(
    app: AppHandle,
    scope: Scope,
    folder: String,
    uid: u32,
    validity: Option<u32>,
    answer: Answer,
) -> Result<Option<String>, String> {
    let permit = app.state::<AppState>().lock().mail_permit(&scope)?;
    blocking(move || {
        scoped_account(&app, &scope)?;
        let key: ReceiptKey = (scope.clone(), folder.clone(), validity, uid);
        let mut hold =
            InviteHold::reserve(key).ok_or(tr("Este convite já está sendo respondido."))?;
        let id = scope.id.as_str();
        let (account, mut saved) = account_of(&app, id)?;
        let active = || -> Result<(), String> {
            if !permit.active() || !same_server(&scoped_account(&app, &scope)?, &account) {
                return Err(tr("Conta inválida.").into());
            }
            Ok(())
        };
        active()?;
        let result = with_scoped_reader(&app, &scope, |r, live, _| {
            r.check_validity(&folder, validity, true)?;
            if !incoming_folder(r, &folder)? {
                return Ok(None);
            }
            let (raw, ..) = r.fetch_raw(&folder, uid, false)?;
            Ok(core::invitation_body(&raw)
                .and_then(|b| papeo_core::invitation::request(&b, &live.own_addresses())))
        });
        let request =
            stale_check(&app, id, &folder, result)?.ok_or(tr("Este convite não pede resposta."))?;
        let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let email = invitation_message(&request, answer, &stamp)?;
        active()?;
        match submit(
            &app,
            id,
            &account,
            &mut saved,
            Outgoing {
                email: &email,
                delivery: false,
                permit: Some(&permit),
            },
            None,
        ) {
            Ok(_) => {}
            Err(f) if f.unsure => {
                // Na dúvida, a mensagem não fica como respondida.
                return Ok(Some(trf(
                    "A resposta do convite pode ter sido enviada: {erro}",
                    &[("erro", &f.text)],
                )));
            }
            Err(f) => {
                return Err(trf(
                    "Não foi possível responder ao convite: {erro}",
                    &[("erro", &f.text)],
                ));
            }
        }
        hold.answer = Some(answer);
        // Já saiu: a cópia em Enviados e a marca são melhor esforço.
        let raw = email.formatted();
        let _ = with_scoped_reader(&app, &scope, |r, live, _| {
            if !same_server(&account, live) {
                return Ok(());
            }
            if !live.saves_sent() {
                if let Some(sent) = r.role_path(Role::Sent)? {
                    r.append(&sent, &raw)?;
                }
            }
            r.check_validity(&folder, validity, true)?;
            r.set_flags(&folder, &[uid], &["\\Answered"], true)
        });
        Ok(None)
    })
    .await
}

/// "Adicionar à agenda" (spec 74): grava o evento em Downloads, só com o
/// que descreve a reunião, e abre no programa de calendário. `Ok(false)`:
/// nenhum programa abriu (o arquivo fica lá, R3).
pub async fn invitation_calendar(
    app: AppHandle,
    scope: Scope,
    folder: String,
    uid: u32,
    validity: Option<u32>,
) -> Result<bool, String> {
    blocking(move || {
        let result = with_scoped_reader(&app, &scope, |r, _, last| {
            r.check_validity(&folder, validity, false)?;
            full_raw(r, last, &folder, uid, validity)
        });
        let raw = stale_check(&app, &scope.id, &folder, result)?;
        let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let body =
            core::invitation_body(&raw).ok_or(tr("Este convite não pode ir para a agenda."))?;
        // Estável (adicionar de novo não duplica o evento) e só deste convite:
        // UIDs se repetem entre pastas e contas.
        let fallback = format!(
            "papeo-{}",
            papeo_core::mail_rules::fnv(&[scope.id.as_bytes(), &body].concat())
        );
        let event = papeo_core::invitation::event(&body, &stamp, &fallback)
            .ok_or(tr("Este convite não pode ir para a agenda."))?;
        let title = papeo_core::invitation::parse(&body)
            .map(|i| i.title)
            .unwrap_or_default();
        // O nome do arquivo nunca muda a extensão que vai ser aberta.
        let name: String = title
            .replace(['/', '\\', '.'], " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(80)
            .collect();
        let name = if name.is_empty() {
            tr("convite").to_owned()
        } else {
            name
        };
        scoped_account(&app, &scope)?;
        let path = write_new(
            &crate::downloads::downloads_dir(&app),
            &format!("{name}.ics"),
            event.as_bytes(),
            &[],
        )?;
        use tauri_plugin_opener::OpenerExt;
        Ok(app
            .opener()
            .open_path(path.to_string_lossy(), None::<&str>)
            .is_ok())
    })
    .await
}

/// Aplica as regras da conta à Caixa de Entrada inteira (spec 71, R3), uma
/// leva por vez: entre elas, a conta é conferida de novo e outra ação da
/// pessoa pode entrar. O que já foi feito fica marcado mesmo se cair.
pub async fn apply_rules(app: AppHandle, scope: Scope) -> Result<core::RuleRun, String> {
    blocking(move || {
        let mut run = core::RuleRun::default();
        let Some((inbox, uids, validity)) = with_scoped_reader(&app, &scope, |r, account, _| {
            let Some(inbox) = r.role_path(Role::Inbox)? else {
                return Ok(None);
            };
            let (last, gen) = r.newest(&inbox)?;
            crate::mail_rules::begin(&app, &scope, account, last, gen);
            let (uids, validity) = r.rules_find(&inbox, &account.rules)?;
            Ok(Some((inbox, uids, validity)))
        })?
        else {
            return Ok(run);
        };
        for chunk in uids.chunks(core::RULES_BATCH) {
            let known = run.done.len();
            let result = with_scoped_reader(&app, &scope, |r, account, _| {
                r.rules_on(&inbox, validity, chunk, &account.rules, &mut run)
            });
            crate::mail_rules::remember(&app, &scope, &run.done[known..]);
            result?;
        }
        Ok(run)
    })
    .await
}

/// Destinatários de um e-mail enviado entram nos endereços conhecidos.
fn note_recipients(app: &AppHandle, id: &str, account: &MailAccount, draft: &Draft) {
    use lettre::message::Mailbox;
    let addrs: Vec<core::Addr> = draft
        .to
        .iter()
        .chain(&draft.cc)
        .chain(&draft.bcc)
        .filter_map(|a| a.trim().parse::<Mailbox>().ok())
        .map(|m| core::Addr {
            name: m.name.unwrap_or_default(),
            email: m.email.to_string(),
        })
        .filter(|a: &core::Addr| !account.owns(&a.email))
        .collect();
    crate::address_book::note(
        app,
        id,
        &account.user,
        addrs.iter().map(|a| (a, Seen::Sent)),
    );
}

/// Lê os destinatários dos últimos enviados (uma vez por conta), para a
/// pessoa já achar quem ela costuma escrever (spec 25).
pub fn backfill_contacts(app: AppHandle, id: String) {
    tauri::async_runtime::spawn_blocking(move || {
        let result = with_reader(&app, &id, |r, account| {
            let mut seen = Vec::new();
            if let Some(sent) = r.role_path(Role::Sent)? {
                for page in 0..4 {
                    let list = r.list(&sent, page, "")?;
                    let done = list.messages.is_empty();
                    seen.extend(list.messages.into_iter().flat_map(|m| m.to));
                    if done {
                        break;
                    }
                }
            }
            seen.retain(|a| !account.owns(&a.email));
            Ok((seen, account.user.clone()))
        });
        let ok = match result {
            Ok((seen, own)) => {
                crate::address_book::note(&app, &id, &own, seen.iter().map(|a| (a, Seen::Sent)));
                true
            }
            Err(_) => false,
        };
        crate::address_book::backfilled(&app, &id, ok);
    });
}

/// Apaga as versões salvas do rascunho e o de outro programa substituído.
fn drop_draft(
    r: &mut Reader<Tls>,
    token: Option<&str>,
    replaces: Option<&DraftRef>,
) -> Result<(), ImapError> {
    if let Some(id) = token.and_then(draft_message_id) {
        if let Some(folder) = r.role_path(Role::Drafts)? {
            r.discard_drafts(&folder, &id)?;
        }
    }
    if let Some(old) = replaces {
        if let Some(folder) = r.role_path(Role::Drafts)? {
            replace_foreign(r, &folder, old)?;
        }
    }
    Ok(())
}

/// Sem a pasta: o editor para de salvar sozinho (spec 18, R8).
pub const NO_DRAFTS: &str = "Esta conta não tem pasta Rascunhos no servidor.";

/// Apaga o rascunho de outro programa que o editor substituiu: só na pasta
/// Rascunhos e só se o UID ainda for daquele rascunho (`Message-ID`).
fn replace_foreign(r: &mut Reader<Tls>, drafts: &str, old: &DraftRef) -> Result<(), ImapError> {
    if old.folder != drafts {
        return Ok(());
    }
    // Pasta recriada desde que o rascunho foi aberto: o UID pode ser de
    // outra mensagem; fica como está.
    match r.check_validity(drafts, old.validity, true) {
        Err(ImapError::Stale) => return Ok(()),
        other => other?,
    }
    r.discard_checked(drafts, old.uid, &old.message_id)
}

/// Salva o rascunho na pasta Rascunhos (spec 18). Devolve o token dele.
pub async fn save_draft(app: AppHandle, id: String, draft: Draft) -> Result<String, String> {
    blocking(move || {
        let scope = interactive_draft(&app, &id, &draft)?;
        let account = scoped_account(&app, scope)?;
        let token = draft
            .draft_token
            .clone()
            .filter(|t| crate::outbox::valid_id(t))
            .unwrap_or_else(crate::outbox::new_id);
        let message_id = draft_message_id(&token).ok_or(tr("Rascunho inválido."))?;
        let raw = build_as(&account, &draft, Some(&message_id))?.formatted();
        // Uma ida só à conexão da conta: dois salvamentos não se cruzam
        // (a ordem é a de chegada).
        let saved = with_scoped_reader(&app, scope, |r, live, _| {
            if !same_server(&account, live) {
                return Err(ImapError::Stale);
            }
            let Some(folder) = r.role_path(Role::Drafts)? else {
                return Ok(false);
            };
            if draft.permit.as_ref().is_some_and(|p| !p.active()) {
                return Err(ImapError::Stale);
            }
            r.save_draft(&folder, &raw, &message_id)?;
            if let Some(old) = &draft.replaces {
                replace_foreign(r, &folder, old)?;
            }
            Ok(true)
        })?;
        if !saved {
            return Err(NO_DRAFTS.into());
        }
        Ok(token)
    })
    .await
}

/// Descarta o rascunho: apaga do servidor as versões salvas.
pub async fn discard_draft(
    app: AppHandle,
    scope: Scope,
    token: Option<String>,
    replaces: Option<DraftRef>,
) -> Result<(), String> {
    blocking(move || {
        with_scoped_reader(&app, &scope, |r, _, _| {
            drop_draft(r, token.as_deref(), replaces.as_ref())
        })
    })
    .await
}

/// Abre uma mensagem da pasta Rascunhos no editor.
pub async fn open_draft(
    app: AppHandle,
    scope: Scope,
    folder: String,
    uid: u32,
    validity: Option<u32>,
) -> Result<OpenedDraft, String> {
    use base64::Engine;
    blocking(move || {
        let id = scope.id.clone();
        let result = with_scoped_reader(&app, &scope, |r, account, _| {
            r.check_validity(&folder, validity, false)?;
            r.fetch_raw(&folder, uid, false)
                .map(|(raw, ..)| (raw, account.clone()))
        });
        let (raw, account) = stale_check(&app, &id, &folder, result)?;
        let view = core::draft_view(&raw).ok_or(tr("Os anexos deste rascunho passam de 25 MB."))?;
        let token = token_of(&view.message_id);
        let other =
            account.owns(&view.from) && !view.from.eq_ignore_ascii_case(account.user.trim());
        Ok(OpenedDraft {
            from: view
                .chosen_from
                .or_else(|| other.then(|| view.from.clone())),
            to: view.to,
            cc: view.cc,
            bcc: view.bcc,
            subject: view.subject,
            body: view.text.replace("\r\n", "\n"),
            body_html: view.html,
            in_reply_to: view.in_reply_to,
            references: view.references,
            attachments: view
                .attachments
                .into_iter()
                .map(|(name, mime, bytes)| DraftAttachment {
                    name,
                    mime,
                    data: base64::engine::general_purpose::STANDARD.encode(bytes),
                })
                .collect(),
            replaces: token.is_none().then(|| DraftRef {
                folder: folder.clone(),
                uid,
                message_id: view.message_id.clone(),
                validity,
            }),
            draft_token: token,
            receipt: view.receipt,
            delivery: view.delivery,
            remind_days: view.remind_days,
        })
    })
    .await
}

/// Falha do SMTP. `AuthRefused`: o servidor recusou o login (535), antes
/// de receber a mensagem. `Unsure`: sem resposta do servidor (pode ter
/// sido depois do DATA).
enum SmtpError {
    AuthRefused(String),
    Other(String),
    Unsure(String),
}

impl SmtpError {
    fn failure(self) -> SendFailure {
        match self {
            Self::AuthRefused(text) | Self::Other(text) => SendFailure {
                text,
                unsure: false,
            },
            Self::Unsure(text) => SendFailure { text, unsure: true },
        }
    }
}

/// O que houve com o pedido de confirmação de entrega (spec 61).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dsn {
    /// A mensagem não pedia.
    NotAsked,
    /// O servidor recebeu o pedido.
    Asked,
    /// O servidor não anuncia `DSN`, ou recusou o pedido: a mensagem saiu
    /// sem ele.
    Unsupported,
}

/// A mensagem a entregar e se ela pede a confirmação de entrega.
#[derive(Clone, Copy)]
struct Outgoing<'a> {
    email: &'a lettre::Message,
    delivery: bool,
    permit: Option<&'a MailPermit>,
}

/// Só negociação TLS e AUTH. A ausência de uma mensagem impede qualquer
/// MAIL FROM, RCPT TO ou DATA, mesmo quando o servidor aceita o login.
pub fn test_login(p: &papeo_core::mail::Relay, password: &str) -> Result<(), String> {
    smtp_send(&p.server(), &p.user, password, false, None)
        .map(|_| ())
        .map_err(|e| e.failure().message())
}

fn smtp_send(
    server: &papeo_core::mail::SmtpServer,
    user: &str,
    secret: &str,
    microsoft: bool,
    outgoing: Option<Outgoing<'_>>,
) -> Result<Dsn, SmtpError> {
    use lettre::transport::smtp::authentication::{Credentials, Mechanism};
    use lettre::transport::smtp::client::{Tls, TlsParameters};
    #[allow(unused_mut)]
    let mut params = TlsParameters::builder(server.host.clone());
    // Autoteste: confia também na raiz dos servidores falsos (nunca no app
    // publicado, que não tem a feature).
    #[cfg(feature = "selftest")]
    if let Some(pem) = crate::selftest::tls_root() {
        let root = lettre::transport::smtp::client::Certificate::from_pem(pem.as_bytes())
            .map_err(|e| SmtpError::Other(format!("TLS: {e}")))?;
        params = params.add_root_certificate(root);
    }
    let params = params
        .build()
        .map_err(|e| SmtpError::Other(format!("TLS: {e}")))?;
    let tls = if server.starttls {
        Tls::Required(params)
    } else {
        Tls::Wrapper(params)
    };
    let mechanisms = if microsoft {
        vec![Mechanism::Xoauth2]
    } else {
        vec![Mechanism::Plain, Mechanism::Login]
    };
    smtp_deliver(
        &server.host,
        server.port,
        &tls,
        &Credentials::new(user.to_owned(), secret.to_owned()),
        &mechanisms,
        Duration::from_secs(if outgoing.is_some() { 60 } else { 20 }),
        outgoing,
    )
}

/// O mesmo que o `SmtpTransport` do lettre sem pool (conectar, TLS, login,
/// enviar e fechar), em duas fases para saber se a mensagem pode ter saído
/// (spec 41, R11): falha ao conectar, no TLS ou no login nunca deixa
/// dúvida; só a transação (`MAIL`, `RCPT`, `DATA` e o corpo) pode.
fn smtp_deliver(
    host: &str,
    port: u16,
    tls: &lettre::transport::smtp::client::Tls,
    credentials: &lettre::transport::smtp::authentication::Credentials,
    mechanisms: &[lettre::transport::smtp::authentication::Mechanism],
    timeout: Duration,
    mail: Option<Outgoing<'_>>,
) -> Result<Dsn, SmtpError> {
    use lettre::transport::smtp::client::{SmtpConnection, Tls};
    use lettre::transport::smtp::extension::ClientId;
    let delivery = mail.as_ref().is_some_and(|m| m.delivery);
    let hello = ClientId::default();
    let wrapper = match tls {
        Tls::Wrapper(params) => Some(params),
        _ => None,
    };
    let connect = || -> Result<SmtpConnection, lettre::transport::smtp::Error> {
        let mut conn = SmtpConnection::connect((host, port), Some(timeout), &hello, wrapper, None)?;
        match tls {
            Tls::Required(params) => conn.starttls(params, &hello)?,
            Tls::Opportunistic(params) if conn.can_starttls() => conn.starttls(params, &hello)?,
            _ => {}
        }
        Ok(conn)
    };
    // Devolve também se o servidor anuncia `DSN` (só perguntado quando a
    // mensagem pede a confirmação de entrega).
    let open = || -> Result<(SmtpConnection, bool), lettre::transport::smtp::Error> {
        let mut conn = connect()?;
        let mut announced = false;
        // Antes do login: uma falha aqui ainda é da fase que nunca deixa
        // dúvida (nada da mensagem foi ao servidor).
        if delivery {
            match announces_dsn(&mut conn, &hello) {
                Some(yes) => announced = yes,
                // Sem resposta à pergunta: a conexão não serve mais (uma
                // resposta atrasada seria lida como a do login). Começa
                // outra, sem perguntar.
                None => {
                    conn.abort();
                    conn = connect()?;
                }
            }
        }
        conn.auth(mechanisms, credentials)?;
        Ok((conn, announced))
    };
    let (mut conn, announced) = open().map_err(|e| smtp_error(&e, host, false))?;
    let Some(Outgoing { email, permit, .. }) = mail else {
        conn.abort();
        return Ok(Dsn::NotAsked);
    };
    let envelope = email.envelope();
    let body = email.formatted();
    // O login SMTP também pode demorar. Última conferência antes de MAIL FROM.
    if permit.is_some_and(|p| !p.active()) {
        conn.abort();
        return Err(SmtpError::Other(tr("Conta inválida.").into()));
    }
    let result = if announced {
        deliver_tracked(&mut conn, host, envelope, &body)
    } else {
        // Sem o pedido (ou sem o servidor aceitar): o envio de sempre.
        conn.send(envelope, &body)
            .map(|_| {
                if delivery {
                    Dsn::Unsupported
                } else {
                    Dsn::NotAsked
                }
            })
            .map_err(|e| smtp_error(&e, host, true))
    };
    // Sem pool: fecha como o `SmtpTransport` (o `send` já fecha no erro).
    conn.abort();
    result
}

/// O servidor anuncia a extensão `DSN` (RFC 3461)? O lettre não a guarda:
/// um `EHLO` a mais responde. Recusa do comando conta como "não anuncia";
/// `None`: a conexão não serve mais (sem resposta, caída ou fechando).
fn announces_dsn(
    conn: &mut lettre::transport::smtp::client::SmtpConnection,
    hello: &lettre::transport::smtp::extension::ClientId,
) -> Option<bool> {
    use lettre::transport::smtp::commands::Ehlo;
    match conn.command(Ehlo::new(hello.clone())) {
        // A primeira linha é o nome do servidor; as outras, as extensões.
        Ok(reply) => Some(reply.message().skip(1).any(|line| {
            line.split_whitespace()
                .next()
                .is_some_and(|word| word.eq_ignore_ascii_case("DSN"))
        })),
        // 421: o servidor avisa que vai fechar a conexão.
        Err(e) if e.status().is_some_and(|code| u16::from(code) != 421) => Some(false),
        Err(_) => None,
    }
}

/// A transação com o pedido de confirmação de entrega (spec 61, R2): aviso
/// de entrega, de falha e de atraso para cada destinatário, e só os
/// cabeçalhos de volta. Se o servidor recusa o `MAIL` ou um `RCPT` (ele
/// anuncia e não aceita, ou recusa por outro motivo), nada saiu: a
/// transação recomeça pelo envio comum, sem o pedido (R3), e uma recusa
/// que não era do pedido volta igual de lá.
fn deliver_tracked(
    conn: &mut lettre::transport::smtp::client::SmtpConnection,
    host: &str,
    envelope: &lettre::address::Envelope,
    body: &[u8],
) -> Result<Dsn, SmtpError> {
    use lettre::transport::smtp::commands::{Data, Mail, Rcpt, Rset};
    use lettre::transport::smtp::extension::{
        Extension, MailBodyParameter, MailParameter, RcptParameter,
    };
    use lettre::transport::smtp::response::{Response, Severity};
    type Conn = lettre::transport::smtp::client::SmtpConnection;
    let failed = |e: lettre::transport::smtp::Error| smtp_error(&e, host, true);
    let plain = |conn: &mut Conn| {
        conn.send(envelope, body)
            .map(|_| Dsn::Unsupported)
            .map_err(failed)
    };
    // O servidor respondeu que não: recomeça sem o pedido. Se nem o `RSET`
    // passa, vale a recusa que ele deu (nada saiu, sem dúvida).
    let retry = |conn: &mut Conn, refusal: lettre::transport::smtp::Error| {
        if refusal.status().is_none() {
            return Err(failed(refusal));
        }
        match conn.command(Rset) {
            Ok(_) => plain(conn),
            Err(_) => Err(failed(refusal)),
        }
    };
    // Como o `send` do lettre: a resposta ao `DATA` e ao corpo precisa ser
    // da classe esperada. Outra resposta positiva quer dizer que a conversa
    // saiu do passo, e o que houve com a mensagem não se sabe.
    let expect = |reply: &Response, severity: Severity| {
        if reply.code().severity == severity {
            return Ok(());
        }
        Err(SmtpError::Unsure(trf(
            "Não deu para falar com o servidor de envio ({servidor}): {erro}",
            &[
                ("servidor", &host),
                ("erro", &format!("unexpected reply code {}", reply.code())),
            ],
        )))
    };
    let mut mail = Vec::new();
    // Fora do ASCII, as mesmas extensões que o envio comum exige; sem elas,
    // é ele quem recusa, com o erro de sempre.
    let ascii = |a: &lettre::Address| AsRef::<str>::as_ref(a).is_ascii();
    if !envelope.from().is_none_or(ascii) || !envelope.to().iter().all(ascii) {
        if !conn.server_info().supports_feature(Extension::SmtpUtfEight) {
            return plain(conn);
        }
        mail.push(MailParameter::SmtpUtfEight);
    }
    if !body.is_ascii() {
        if !conn.server_info().supports_feature(Extension::EightBitMime) {
            return plain(conn);
        }
        mail.push(MailParameter::Body(MailBodyParameter::EightBitMime));
    }
    mail.push(MailParameter::Other {
        keyword: "RET".into(),
        value: Some("HDRS".into()),
    });
    // Identificador ao acaso: nada da pessoa nem da mensagem.
    mail.push(MailParameter::Other {
        keyword: "ENVID".into(),
        value: Some(crate::outbox::new_id()),
    });
    if let Err(e) = conn.command(Mail::new(envelope.from().cloned(), mail)) {
        return retry(conn, e);
    }
    for to in envelope.to() {
        let mut notify = vec![RcptParameter::Other {
            keyword: "NOTIFY".into(),
            value: Some("SUCCESS,FAILURE,DELAY".into()),
        }];
        // O endereço como a pessoa escreveu, para o relatório citá-lo (o
        // `lettre` põe o valor em `xtext`).
        if ascii(to) {
            notify.push(RcptParameter::Other {
                keyword: "ORCPT".into(),
                value: Some(format!("rfc822;{}", AsRef::<str>::as_ref(to))),
            });
        }
        if let Err(e) = conn.command(Rcpt::new(to.clone(), notify)) {
            return retry(conn, e);
        }
    }
    let reply = conn.command(Data).map_err(failed)?;
    expect(&reply, Severity::PositiveIntermediate)?;
    let reply = conn.message(body).map_err(failed)?;
    expect(&reply, Severity::PositiveCompletion)?;
    Ok(Dsn::Asked)
}

/// Classifica a falha; `started`: a transação de envio já tinha começado.
fn smtp_error(e: &lettre::transport::smtp::Error, host: &str, started: bool) -> SmtpError {
    if e.is_permanent() {
        let text = e.to_string();
        let refused = || {
            trf(
                "O servidor de envio ({servidor}) recusou o login. Alguns provedores pedem liberar o SMTP ou uma senha de app.",
                &[("servidor", &host)],
            )
        };
        // Recusa do login só antes da transação: um 5xx depois (DMARC,
        // SPF) que cite "auth" ou "535" é recusa da mensagem, e não deve
        // descartar o token guardado da Microsoft.
        if !started && text.contains("535") {
            SmtpError::AuthRefused(refused())
        } else if !started && text.to_ascii_lowercase().contains("auth") {
            SmtpError::Other(refused())
        } else {
            SmtpError::Other(trf(
                "O servidor de envio recusou a mensagem ({texto}).",
                &[("texto", &papeo_core::clip(&text, 200))],
            ))
        }
    } else {
        let text = trf(
            "Não deu para falar com o servidor de envio ({servidor}): {erro}",
            &[
                ("servidor", &host),
                ("erro", &papeo_core::clip(&e.to_string(), 200)),
            ],
        );
        if started && papeo_core::mail_schedule::smtp_unsure(e.is_transient(), e.is_client()) {
            SmtpError::Unsure(text)
        } else {
            SmtpError::Other(text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Baixo (g) da revisão: trocar de pasta não repete a rodada de não
    /// lidas antes de 30 s.
    #[test]
    fn folder_counts_wait_thirty_seconds() {
        let t = Instant::now();
        assert!(counts_due(None, t));
        let later = |s| t + Duration::from_secs(s);
        assert!(!counts_due(Some(t), later(5)));
        assert!(!counts_due(Some(t), later(29)));
        assert!(counts_due(Some(t), later(30)));
    }

    fn account() -> MailAccount {
        MailAccount {
            host: "imap.hostinger.com".into(),
            port: 993,
            user: "ana@x.com".into(),
            sleep_site: false,
            starttls: false,
            whole_inbox: false,
            auth: MailAuth::Password,
            signature: String::new(),
            signature_html: Default::default(),
            aliases: Vec::new(),
            rules: Vec::new(),
        }
    }

    fn draft() -> Draft {
        Draft {
            permit: None,
            owner: None,
            to: vec!["Bia <bia@y.com>".into(), " ".into()],
            cc: vec![],
            bcc: vec!["oculto@z.com".into()],
            subject: "Re: Olá\r\nBcc: x@y".into(),
            body: "Oi\nTudo bem?".into(),
            body_html: None,
            in_reply_to: Some("m1@x.com".into()),
            references: vec!["<m0@x.com>".into(), "ruim <".into()],
            reply_folder: None,
            reply_uid: None,
            reply_validity: None,
            attachments: vec![],
            draft_token: None,
            replaces: None,
            receipt: false,
            delivery: false,
            from: None,
            remind_days: None,
        }
    }

    #[test]
    fn a_removed_sender_stays_in_the_draft_and_blocks_the_send() {
        let mut acc = account();
        let mut d = draft();
        d.from = Some("vendas@x.com".into());
        assert!(build(&acc, &d).is_err());
        let raw = build_as(&acc, &d, Some("t1")).unwrap().formatted();
        let view = core::draft_view(&raw).unwrap();
        assert_eq!(view.chosen_from.as_deref(), Some("vendas@x.com"));
        assert!(view.from.eq_ignore_ascii_case(&acc.user));
        // Cadastrado: é o remetente, e nada do Papeo sai na mensagem.
        acc.aliases = vec!["vendas@x.com".into()];
        let sent = String::from_utf8(build(&acc, &d).unwrap().formatted()).unwrap();
        assert!(sent.contains("From: vendas@x.com"), "{sent}");
        assert!(!sent.contains(core::FROM_HEADER), "{sent}");
    }

    #[test]
    fn reminder_choice_stays_in_the_draft_only() {
        let acc = account();
        let mut d = draft();
        let plain = String::from_utf8(build(&acc, &d).unwrap().formatted()).unwrap();
        assert!(!plain.contains("Message-ID:"), "{plain}");
        assert!(reminder_of(&d, &build(&acc, &d).unwrap(), 5).is_none());
        d.remind_days = Some(3);
        d.owner = Some(papeo_core::communication::Scope {
            id: "svc-1".into(),
            session: String::new(),
            url: String::new(),
            mail: None,
            talk: None,
            whatsapp: false,
        });
        // No envio: só um identificador próprio, sem o prazo.
        let email = build(&acc, &d).unwrap();
        let sent = String::from_utf8(email.formatted()).unwrap();
        assert!(!sent.contains(core::REMIND_HEADER), "{sent}");
        let (_, info, days) = reminder_of(&d, &email, 5).unwrap();
        assert!(
            sent.contains(&format!("Message-ID: {}", info.message_id)),
            "{sent}"
        );
        assert_eq!(
            (info.person.as_str(), info.peer.as_str()),
            ("Bia", "bia@y.com")
        );
        assert_eq!(
            (info.subject.as_str(), info.built, days),
            ("Re: OláBcc: x@y", 5, 3)
        );
        // No rascunho: volta ao editor, com o identificador do rascunho.
        let id = draft_message_id(&crate::outbox::new_id()).unwrap();
        let saved = build_as(&acc, &d, Some(&id)).unwrap().formatted();
        assert_eq!(core::draft_view(&saved).unwrap().remind_days, Some(3));
        let text = String::from_utf8(saved).unwrap();
        assert_eq!(text.matches("Message-ID:").count(), 1, "{text}");
        // Prazo fora da lista e arquivo antigo: não lembra.
        d.remind_days = Some(0);
        assert!(reminder_of(&d, &build(&acc, &d).unwrap(), 5).is_none());
        let old: Draft = serde_json::from_value(serde_json::json!({
            "to": ["a@x.com"], "subject": "s", "body": "b",
        }))
        .unwrap();
        assert_eq!(old.remind_days, None);
    }

    #[test]
    fn body_images_go_inside_the_email_and_count_with_the_attachments() {
        use base64::Engine;
        let image = |n: usize| {
            format!(
                "<b>veja</b><img src=\"data:image/png;base64,{}\" width=\"700\">",
                base64::engine::general_purpose::STANDARD.encode(vec![7u8; n])
            )
        };
        let acc = account();
        let mut d = draft();
        d.body_html = Some(image(300));
        let raw = build(&acc, &d).unwrap().formatted();
        let text = String::from_utf8_lossy(&raw);
        assert!(text.contains("multipart/related") && text.contains("Content-ID: <imagem1."));
        assert!(!text.contains("data:image"), "{text}");
        // O rascunho reaberto devolve a imagem ao texto, fora dos anexos.
        let id = draft_message_id(&crate::outbox::new_id()).unwrap();
        let saved = build_as(&acc, &d, Some(&id)).unwrap().formatted();
        let view = core::draft_view(&saved).unwrap();
        assert!(view.html.unwrap().contains("src=\"data:image/png;base64,"));
        assert!(view.attachments.is_empty());
        // Maior que o teto do texto: a imagem não conta nele.
        d.body_html = Some(image(BODY_MAX + 10));
        assert!(build(&acc, &d).is_ok());
        // Soma com os anexos.
        d.attachments = vec![DraftAttachment {
            name: "a.bin".into(),
            mime: "application/octet-stream".into(),
            data: base64::engine::general_purpose::STANDARD
                .encode(vec![1u8; ATTACHMENTS_MAX - BODY_MAX]),
        }];
        let err = build(&acc, &d).unwrap_err();
        assert!(err.contains("25 MB"), "{err}");
        d.attachments.clear();
        d.body_html = Some("a".repeat(BODY_MAX + 1));
        assert!(build(&acc, &d).is_err());
    }

    #[test]
    fn delivery_choice_stays_in_the_draft_only() {
        let acc = account();
        let mut d = draft();
        d.delivery = true;
        // Na mensagem enviada não vai nada: o pedido é do envelope.
        let sent = String::from_utf8(build(&acc, &d).unwrap().formatted()).unwrap();
        assert!(!sent.contains(core::DELIVERY_HEADER), "{sent}");
        // No rascunho, a escolha volta ao editor.
        let id = draft_message_id(&crate::outbox::new_id()).unwrap();
        let saved = build_as(&acc, &d, Some(&id)).unwrap().formatted();
        let view = core::draft_view(&saved).unwrap();
        assert!(view.delivery && !view.receipt);
        d.delivery = false;
        let saved = build_as(&acc, &d, Some(&id)).unwrap().formatted();
        assert!(!core::draft_view(&saved).unwrap().delivery);
        // Arquivo de antes do campo (espera do envio, agendado): não pede.
        let old: Draft = serde_json::from_value(serde_json::json!({
            "to": ["a@x.com"], "subject": "s", "body": "b",
        }))
        .unwrap();
        assert!(!old.delivery);
        // E o campo vai e volta no arquivo do agendado e da fila.
        d.delivery = true;
        let json = serde_json::to_value(&d).unwrap();
        assert_eq!(json["delivery"], true);
        assert!(serde_json::from_value::<Draft>(json).unwrap().delivery);
    }

    #[test]
    fn receipt_is_asked_only_when_chosen() {
        let acc = account();
        let mut d = draft();
        let raw = String::from_utf8(build(&acc, &d).unwrap().formatted()).unwrap();
        assert!(!raw.contains(core::RECEIPT_HEADER), "{raw}");
        d.receipt = true;
        let raw = String::from_utf8(build(&acc, &d).unwrap().formatted()).unwrap();
        assert!(
            raw.contains(&format!("{}: {}\r\n", core::RECEIPT_HEADER, acc.user)),
            "{raw}"
        );
        // Conta cujo endereço não pode receber a confirmação: o envio
        // avisa; o rascunho salva sem o pedido.
        let mut odd = account();
        odd.user = "ana@servidor".into();
        assert!(build(&odd, &d).is_err());
        let id = draft_message_id(&crate::outbox::new_id()).unwrap();
        let saved = build_as(&odd, &d, Some(&id)).unwrap().formatted();
        assert!(!core::draft_view(&saved).unwrap().receipt);
        // No rascunho também: a escolha volta ao editor.
        let id = draft_message_id(&crate::outbox::new_id()).unwrap();
        let saved = build_as(&acc, &d, Some(&id)).unwrap().formatted();
        assert!(core::draft_view(&saved).unwrap().receipt);
        d.receipt = false;
        let saved = build_as(&acc, &d, Some(&id)).unwrap().formatted();
        assert!(!core::draft_view(&saved).unwrap().receipt);
        // Arquivo de antes do campo (espera do envio, agendado): não pede.
        let old: Draft = serde_json::from_value(serde_json::json!({
            "to": ["a@x.com"], "subject": "s", "body": "b",
        }))
        .unwrap();
        assert!(!old.receipt);
    }

    #[test]
    fn receipt_is_answered_once() {
        let owner = Scope {
            id: "svc-teste-recibo".into(),
            session: "s".into(),
            url: "https://example.com".into(),
            mail: Some(("a@example.com".into(), "imap.example.com".into(), 993)),
            talk: None,
            whatsapp: false,
        };
        let key: ReceiptKey = (owner.clone(), "INBOX".into(), Some(7), 42);
        // Reservada: o segundo pedido vê uma resposta em curso.
        assert_eq!(reserve_receipt(&key), None);
        assert_eq!(reserve_receipt(&key), Some(false));
        // Falhou sem nada sair: solta, e dá para tentar de novo.
        settle_receipt(key.clone(), false);
        assert_eq!(reserve_receipt(&key), None);
        // Respondida: fica até o Papeo fechar.
        settle_receipt(key.clone(), true);
        assert_eq!(reserve_receipt(&key), Some(true));
        assert_eq!(reserve_receipt(&key), Some(true));
        // Pedido que para no meio sem fechar a reserva: ela é solta.
        settle_receipt(key.clone(), false);
        assert_eq!(reserve_receipt(&key), None);
        drop(ReceiptHold(Some(key.clone())));
        assert_eq!(reserve_receipt(&key), None);
        settle_receipt(key.clone(), true);
        // Outra mensagem (ou outra geração da pasta) é outra reserva.
        let other: ReceiptKey = (owner, "INBOX".into(), Some(8), 42);
        assert_eq!(reserve_receipt(&other), None);
        settle_receipt(other, false);
        // UID, pasta e geração idênticos, mas outro login no mesmo serviço.
        let mut another = key.clone();
        another.0.mail.as_mut().unwrap().0 = "b@example.com".into();
        assert_eq!(reserve_receipt(&another), None);
        settle_receipt(another, false);
        settle_receipt(key, false);
    }

    #[test]
    fn receipt_message_is_a_standard_report() {
        let acc = account();
        let header = b"From: Chefe <chefe@x.com>\r\nSubject: Oi\r\nMessage-ID: <abc@x.com>\r\nDisposition-Notification-To: Chefe <chefe@x.com>\r\n\r\n";
        let report = core::receipt_report(header, &acc.user).unwrap();
        let email = receipt_message(&acc, &report).unwrap();
        // Vai só para o endereço pedido, em nome da conta.
        let to: Vec<String> = email
            .envelope()
            .to()
            .iter()
            .map(|a| a.to_string())
            .collect();
        assert_eq!(to, ["chefe@x.com"]);
        assert_eq!(
            email.envelope().from().map(|a| a.to_string()).as_deref(),
            Some(acc.user.as_str())
        );
        let raw = String::from_utf8(email.formatted()).unwrap();
        let flat = raw.replace("\r\n ", " ");
        for line in [
            "To: chefe@x.com\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Transfer-Encoding: 7bit\r\n",
            "In-Reply-To: <abc@x.com>\r\n",
            "Content-Type: multipart/report; report-type=disposition-notification; boundary=\"papeo-",
            "\r\nFinal-Recipient: rfc822;",
            "\r\nDisposition: manual-action/MDN-sent-manually; displayed\r\n",
        ] {
            assert!(flat.contains(line), "{line:?} em {flat}");
        }
        // A confirmação não pede confirmação.
        assert!(!raw.contains(core::RECEIPT_HEADER), "{raw}");
        // Quem lê o e-mail acha as duas partes.
        let view = core::message_view(1, raw.as_bytes());
        assert!(
            view.text.contains("confirmação de leitura"),
            "{:?}",
            view.text
        );
        assert_eq!(view.receipt_to, None);
    }

    #[test]
    fn formatted_body_goes_as_clean_html_with_the_signature() {
        const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let mut acc = account();
        acc.signature = "Ana Souza".into();
        acc.signature_html = format!(r#"<b>Ana</b><img src="data:image/png;base64,{PNG}">"#).into();
        let mut d = draft();
        d.body = "Olá grande\n\n-- \nAna Souza".into();
        d.body_html = Some(format!(
            r#"<div><b>Olá</b> <font size="5">grande</font><img src=x onerror=alert(1)></div>{}"#,
            papeo_core::signature::SIGNATURE_TOKEN
        ));
        let raw = String::from_utf8(build(&acc, &d).unwrap().formatted()).unwrap();
        assert!(
            raw.contains("multipart/alternative") && raw.contains("multipart/related"),
            "{raw}"
        );
        // Parte HTML (quoted-printable): negrito e tamanho; sem o script.
        let flat = raw.replace("=\r\n", "").replace("=3D", "=");
        assert!(
            flat.contains("<b>Ol") && flat.contains(r#"<font size="5">grande</font>"#),
            "{flat}"
        );
        assert!(
            !flat.contains("onerror") && !flat.contains("src=x"),
            "{flat}"
        );
        assert!(flat.contains("Content-ID: <imagem1."), "{flat}");
        // Parte de texto continua.
        assert!(raw.contains("Content-Type: text/plain"), "{raw}");
        // HTML grande demais.
        d.body_html = Some("x".repeat(BODY_MAX + 1));
        assert!(build(&acc, &d).is_err());
    }

    #[test]
    fn rich_signature_goes_as_html_with_inline_images() {
        const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let mut acc = account();
        acc.signature = "Ana Souza".into();
        acc.signature_html = format!(r#"<b>Ana</b><img src="data:image/png;base64,{PNG}">"#).into();
        let mut d = draft();
        d.body = "Olá\n\n-- \nAna Souza\n\n> citado".into();
        let raw = String::from_utf8(build(&acc, &d).unwrap().formatted()).unwrap();
        assert!(raw.contains("multipart/alternative"), "{raw}");
        assert!(raw.contains("multipart/related"), "{raw}");
        assert!(raw.contains("Content-Type: text/html"), "{raw}");
        assert!(raw.contains("Content-Disposition: inline"), "{raw}");
        assert!(raw.contains("Content-ID: <imagem1."), "{raw}");
        assert!(!raw.contains("data:image"), "{raw}");
        // Assinatura apagada no editor: só texto.
        d.body = "Olá".into();
        let raw = String::from_utf8(build(&acc, &d).unwrap().formatted()).unwrap();
        assert!(!raw.contains("multipart"), "{raw}");
        assert!(!raw.contains("text/html"), "{raw}");
        // Com anexo: misto, com a alternativa dentro.
        d.body = "Olá\n-- \nAna Souza".into();
        d.attachments = vec![DraftAttachment {
            name: "a.txt".into(),
            mime: "text/plain".into(),
            data: "b2k=".into(),
        }];
        let raw = String::from_utf8(build(&acc, &d).unwrap().formatted()).unwrap();
        assert!(
            raw.contains("multipart/mixed") && raw.contains("multipart/alternative"),
            "{raw}"
        );
    }

    #[test]
    fn draft_keeps_bcc_and_may_have_no_recipient() {
        let token = crate::outbox::new_id();
        let id = draft_message_id(&token).unwrap();
        let mut d = draft();
        d.to.clear();
        let raw =
            String::from_utf8(build_as(&account(), &d, Some(&id)).unwrap().formatted()).unwrap();
        assert!(raw.contains("Bcc: oculto@z.com"), "{raw}");
        assert!(raw.contains(&format!("Message-ID: {id}")), "{raw}");
        d.bcc.clear();
        assert!(build_as(&account(), &d, Some(&id)).is_ok());
        // Endereço incompleto: salva no rascunho, mas não envia.
        d.to = vec!["ana@".into(), "bia@y.com".into()];
        let raw =
            String::from_utf8(build_as(&account(), &d, Some(&id)).unwrap().formatted()).unwrap();
        assert!(raw.contains(papeo_core::mailbox::UNPARSED_TO), "{raw}");
        assert!(raw.contains("To: bia@y.com"), "{raw}");
        assert_eq!(
            papeo_core::mailbox::draft_view(raw.as_bytes()).unwrap().to,
            ["bia@y.com", "ana@"]
        );
        assert!(build(&account(), &d).is_err());
        // O Papeo reconhece o próprio rascunho pelo `Message-ID`.
        assert_eq!(token_of(id.trim_matches(['<', '>'])), Some(token.clone()));
        assert_eq!(token_of(&id), Some(token));
        assert_eq!(token_of("papeo-draft-../x@papeo.draft"), None);
        assert_eq!(token_of("abc@gmail.com"), None);
        assert!(draft_message_id("../x").is_none());
    }

    #[test]
    fn builds_reply_without_header_injection() {
        let email = build(&account(), &draft()).unwrap();
        let raw = String::from_utf8(email.formatted()).unwrap();
        assert!(raw.contains("From: ana@x.com"), "{raw}");
        assert!(raw.contains("bia@y.com"), "{raw}");
        assert!(!raw.contains("oculto@z.com"), "{raw}");
        assert!(!raw.contains("\r\nBcc:"), "{raw}");
        assert!(raw.contains("In-Reply-To: <m1@x.com>"), "{raw}");
        assert!(raw.contains("References: <m0@x.com> <m1@x.com>"), "{raw}");
        assert_eq!(email.envelope().to().len(), 2);
    }

    #[test]
    fn rejects_bad_drafts() {
        let mut d = draft();
        d.to = vec!["não é endereço".into()];
        assert!(build(&account(), &d).is_err());
        let mut d = draft();
        d.to.clear();
        d.bcc.clear();
        assert!(build(&account(), &d).is_err());
        let mut a = account();
        a.user = "ana".into();
        assert!(build(&a, &draft()).is_err());
    }

    #[test]
    fn attaches_files() {
        let mut d = draft();
        d.attachments.push(DraftAttachment {
            name: "../conta.pdf".into(),
            mime: "application/pdf".into(),
            data: "JVBERi0=".into(),
        });
        let raw = String::from_utf8(build(&account(), &d).unwrap().formatted()).unwrap();
        assert!(raw.contains("multipart/mixed"), "{raw}");
        assert!(raw.contains("conta.pdf") && !raw.contains("../"), "{raw}");
    }
}

/// Envio contra um servidor SMTP falso (spec 41, R11): a dúvida "pode ter
/// sido enviado" só aparece quando a transação já começou.
#[cfg(test)]
mod smtp_tests {
    use super::*;
    use crate::fake_smtp::{Fail, FakeSmtp};
    use lettre::transport::smtp::authentication::{Credentials, Mechanism};
    use lettre::transport::smtp::client::Tls;

    fn message() -> lettre::Message {
        lettre::Message::builder()
            .from("ana@exemplo.test".parse().unwrap())
            .to("bia@exemplo.test".parse().unwrap())
            .subject("teste")
            .body("oi".to_owned())
            .unwrap()
    }

    /// Resultado com o servidor falhando em `fail`, e o que ele recebeu.
    /// Prazo folgado (máquina de CI lenta), curto só para o servidor mudo.
    fn run(fail: Fail) -> (Result<Dsn, SmtpError>, Vec<String>) {
        run_with(fail, false, false)
    }

    /// `dsn`: o servidor anuncia a extensão; `delivery`: a mensagem pede a
    /// confirmação de entrega (spec 61).
    fn run_with(fail: Fail, dsn: bool, delivery: bool) -> (Result<Dsn, SmtpError>, Vec<String>) {
        run_mail(fail, dsn, delivery, &message())
    }

    fn run_mail(
        fail: Fail,
        dsn: bool,
        delivery: bool,
        email: &lettre::Message,
    ) -> (Result<Dsn, SmtpError>, Vec<String>) {
        let server = FakeSmtp::start(fail);
        server.set_dsn(dsn);
        let timeout = if fail == Fail::SilentAfterData { 1 } else { 10 };
        let result = smtp_deliver(
            "127.0.0.1",
            server.addr().port(),
            &Tls::None,
            &Credentials::new("ana@exemplo.test".into(), "segredo".into()),
            &[Mechanism::Plain, Mechanism::Login],
            Duration::from_secs(timeout),
            Some(Outgoing {
                email,
                delivery,
                permit: None,
            }),
        );
        // O servidor registra cada comando antes de responder e `<corpo>`
        // antes da resposta ao corpo; só falta o que vem depois de a
        // conexão cair. Espera, com limite, o corpo aparecer quando a
        // transação chegou até ele.
        let log = |s: &FakeSmtp| s.state().log.clone();
        if matches!(
            fail,
            Fail::Nothing
                | Fail::AfterData
                | Fail::SilentAfterData
                | Fail::TransientAfterData
                | Fail::RejectedAfterData
                | Fail::DsnAtMail
                | Fail::DsnAtRcpt(_)
                | Fail::SecondEhlo
                | Fail::BodyOutOfStep
        ) {
            for _ in 0..200 {
                if log(&server).iter().any(|c| c == "<corpo>") {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        let log = log(&server);
        (result, log)
    }

    fn kind(result: &Result<Dsn, SmtpError>) -> &'static str {
        match result {
            Ok(_) => "ok",
            Err(SmtpError::AuthRefused(_)) => "auth",
            Err(SmtpError::Other(_)) => "falhou",
            Err(SmtpError::Unsure(_)) => "duvida",
        }
    }

    #[test]
    fn accepted_message_is_sent() {
        let (result, log) = run(Fail::Nothing);
        assert_eq!(kind(&result), "ok");
        assert!(log.iter().any(|c| c == "<corpo>"), "{log:?}");
    }

    #[test]
    fn failures_before_the_transaction_are_never_unsure() {
        // Nada saiu: "Falhou", nunca "pode ter sido enviado".
        assert_eq!(kind(&run(Fail::Greeting).0), "falhou");
        let (result, log) = run(Fail::Auth);
        assert_eq!(kind(&result), "auth");
        assert!(!log.iter().any(|c| c.starts_with("MAIL")), "{log:?}");
    }

    #[test]
    fn server_answers_are_definite() {
        assert_eq!(kind(&run(Fail::Rcpt).0), "falhou");
        // 5xx depois do corpo que cita "auth" e "535": recusa da mensagem,
        // não do login.
        assert_eq!(kind(&run(Fail::RejectedAfterData).0), "falhou");
        let (result, log) = run(Fail::TransientAfterData);
        assert_eq!(kind(&result), "falhou");
        assert!(log.iter().any(|c| c == "<corpo>"));
    }

    #[test]
    fn no_answer_after_the_body_is_unsure() {
        // Caiu depois do DATA: a mensagem pode ter saído (R11).
        let (result, log) = run(Fail::AfterData);
        assert_eq!(kind(&result), "duvida");
        assert!(log.iter().any(|c| c == "<corpo>"));
        assert_eq!(kind(&run(Fail::SilentAfterData).0), "duvida");
        // Caiu já dentro da transação: também fica a dúvida (conservador).
        assert_eq!(kind(&run(Fail::AtMail).0), "duvida");
    }

    /// Os comandos da transação, sem o login nem o corpo.
    fn transaction(log: &[String]) -> Vec<&str> {
        log.iter()
            .map(String::as_str)
            .filter(|c| !c.starts_with("AUTH") && *c != "<corpo>" && *c != "QUIT")
            .collect()
    }

    #[test]
    fn delivery_is_not_asked_without_the_choice() {
        // R7: com a opção desligada, os mesmos comandos de antes, anuncie o
        // servidor a extensão ou não.
        let (plain, before) = run(Fail::Nothing);
        let (result, log) = run_with(Fail::Nothing, true, false);
        assert_eq!(plain.ok(), Some(Dsn::NotAsked));
        assert_eq!(result.ok(), Some(Dsn::NotAsked));
        assert_eq!(transaction(&log), transaction(&before), "{log:?}");
        assert_eq!(log.iter().filter(|c| c.starts_with("EHLO")).count(), 1);
        assert!(!log
            .iter()
            .any(|c| c.contains("NOTIFY") || c.contains("RET=")));
    }

    #[test]
    fn delivery_is_asked_when_the_server_announces_it() {
        // R2: entrega, falha e atraso por destinatário; só os cabeçalhos.
        let (result, log) = run_with(Fail::Nothing, true, true);
        assert_eq!(result.ok(), Some(Dsn::Asked));
        let mail = log.iter().find(|c| c.starts_with("MAIL")).unwrap();
        assert!(mail.starts_with("MAIL FROM:<ana@exemplo.test>"), "{mail}");
        assert!(
            mail.contains(" RET=HDRS") && mail.contains(" ENVID="),
            "{mail}"
        );
        let rcpt = log.iter().find(|c| c.starts_with("RCPT")).unwrap();
        assert_eq!(
            rcpt,
            "RCPT TO:<bia@exemplo.test> NOTIFY=SUCCESS,FAILURE,DELAY ORCPT=rfc822;bia@exemplo.test"
        );
        // Um corpo só, depois do DATA.
        assert_eq!(log.iter().filter(|c| *c == "<corpo>").count(), 1);
        assert!(!log.iter().any(|c| c == "RSET"), "{log:?}");
        // O ENVID não leva nada da mensagem: 24 hexadecimais ao acaso.
        let envid = mail.split(" ENVID=").nth(1).unwrap();
        assert!(envid.len() == 24 && envid.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn delivery_is_asked_for_every_recipient() {
        // R2: Para, Cc e Cco, cada um com o seu pedido; o corpo com acento
        // segue como no envio comum.
        let email = lettre::Message::builder()
            .from("ana@exemplo.test".parse().unwrap())
            .to("bia@exemplo.test".parse().unwrap())
            .cc("caio+lista@exemplo.test".parse().unwrap())
            .bcc("duda@exemplo.test".parse().unwrap())
            .subject("Reunião")
            .body("Até amanhã, às 9h.".to_owned())
            .unwrap();
        let (result, log) = run_mail(Fail::Nothing, true, true, &email);
        assert_eq!(result.ok(), Some(Dsn::Asked));
        let rcpt: Vec<&String> = log.iter().filter(|c| c.starts_with("RCPT")).collect();
        assert_eq!(rcpt.len(), 3, "{log:?}");
        assert!(
            rcpt.iter()
                .all(|c| c.contains(" NOTIFY=SUCCESS,FAILURE,DELAY ")),
            "{rcpt:?}"
        );
        assert!(
            rcpt.iter()
                .any(|c| c.ends_with("ORCPT=rfc822;caio+2Blista@exemplo.test")),
            "{rcpt:?}"
        );
        // Recusa no terceiro destinatário, com dois já aceitos: recomeça sem
        // o pedido, para os três.
        let (result, log) = run_mail(Fail::DsnAtRcpt(3), true, true, &email);
        assert_eq!(result.ok(), Some(Dsn::Unsupported));
        let at = log.iter().position(|c| c == "RSET").expect("RSET");
        let asked = log[..at].iter().filter(|c| c.contains(" NOTIFY=")).count();
        assert_eq!(asked, 3, "{log:?}");
        let plain = log[at + 1..]
            .iter()
            .filter(|c| c.starts_with("RCPT"))
            .count();
        assert_eq!(plain, 3, "{log:?}");
        assert_eq!(log.iter().filter(|c| *c == "<corpo>").count(), 1, "{log:?}");
    }

    #[test]
    fn delivery_falls_back_when_the_server_does_not_take_it() {
        // R3, servidor que não anuncia: o envio comum, e a resposta diz.
        let (result, log) = run_with(Fail::Nothing, false, true);
        assert_eq!(result.ok(), Some(Dsn::Unsupported));
        assert!(!log
            .iter()
            .any(|c| c.contains("NOTIFY") || c.contains("RET=")));
        assert_eq!(log.iter().filter(|c| *c == "<corpo>").count(), 1);
        // R3, servidor que anuncia e recusa antes do DATA: recomeça a
        // transação sem o pedido, e a mensagem sai uma vez só.
        for fail in [Fail::DsnAtMail, Fail::DsnAtRcpt(1)] {
            let (result, log) = run_with(fail, true, true);
            assert_eq!(result.ok(), Some(Dsn::Unsupported), "{fail:?}");
            let at = log.iter().position(|c| c == "RSET").expect("RSET");
            let after = &log[at + 1..];
            assert!(
                after.iter().any(|c| c == "MAIL FROM:<ana@exemplo.test>"),
                "{log:?}"
            );
            assert!(
                after.iter().any(|c| c == "RCPT TO:<bia@exemplo.test>"),
                "{log:?}"
            );
            assert_eq!(log.iter().filter(|c| *c == "<corpo>").count(), 1, "{log:?}");
        }
    }

    #[test]
    fn delivery_request_keeps_the_two_phases() {
        // Com o pedido, a dúvida continua só depois de a transação começar
        // (spec 41, R11), e a recusa do destinatário continua sendo falha.
        assert_eq!(kind(&run_with(Fail::Greeting, true, true).0), "falhou");
        let (result, log) = run_with(Fail::Auth, true, true);
        assert_eq!(kind(&result), "auth");
        assert!(!log.iter().any(|c| c.starts_with("MAIL")), "{log:?}");
        // Destinatário recusado: tenta sem o pedido, recebe a mesma recusa,
        // e nada sai.
        let (result, log) = run_with(Fail::Rcpt, true, true);
        assert_eq!(kind(&result), "falhou");
        assert!(!log.iter().any(|c| c == "<corpo>"), "{log:?}");
        // Servidor que recusa e fecha (421): nem o `RSET` passa, e vale a
        // recusa que ele deu, como no envio comum.
        assert_eq!(kind(&run(Fail::BusyAtMail).0), "falhou");
        assert_eq!(kind(&run_with(Fail::BusyAtMail, true, true).0), "falhou");
        assert_eq!(kind(&run_with(Fail::AfterData, true, true).0), "duvida");
        assert_eq!(kind(&run_with(Fail::AtMail, true, true).0), "duvida");
        assert_eq!(
            kind(&run_with(Fail::RejectedAfterData, true, true).0),
            "falhou"
        );
    }

    #[test]
    fn delivery_request_checks_the_reply_class() {
        // Resposta positiva da classe errada ao `DATA` ou ao corpo: a
        // conversa saiu do passo, e a mensagem não conta como enviada (como
        // no envio comum do lettre).
        for fail in [Fail::DataOutOfStep, Fail::BodyOutOfStep] {
            assert_eq!(kind(&run(fail).0), "duvida", "{fail:?}");
            assert_eq!(kind(&run_with(fail, true, true).0), "duvida", "{fail:?}");
        }
    }

    #[test]
    fn delivery_question_without_answer_starts_over() {
        // O servidor cai na pergunta pela extensão: outra conexão, sem
        // perguntar, e a mensagem sai uma vez, sem o pedido (R3).
        let (result, log) = run_with(Fail::SecondEhlo, true, true);
        assert_eq!(result.ok(), Some(Dsn::Unsupported));
        assert_eq!(log.iter().filter(|c| c.starts_with("EHLO")).count(), 3);
        assert_eq!(log.iter().filter(|c| c.starts_with("AUTH")).count(), 1);
        assert_eq!(log.iter().filter(|c| *c == "<corpo>").count(), 1, "{log:?}");
        assert!(!log.iter().any(|c| c.contains(" NOTIFY=")), "{log:?}");
        // Sem a opção, a pergunta nem é feita.
        let (result, log) = run_with(Fail::SecondEhlo, true, false);
        assert_eq!(result.ok(), Some(Dsn::NotAsked));
        assert_eq!(log.iter().filter(|c| c.starts_with("EHLO")).count(), 1);
    }

    #[test]
    fn unsure_becomes_maybe_sent_and_the_rest_failed() {
        use papeo_core::mail_schedule::{after_failure, State};
        let state = |fail| after_failure(run(fail).0.unwrap_err().failure().unsure);
        assert_eq!(state(Fail::AfterData), State::MaybeSent);
        assert_eq!(state(Fail::Greeting), State::Failed);
        assert_eq!(state(Fail::Rcpt), State::Failed);
    }
}
