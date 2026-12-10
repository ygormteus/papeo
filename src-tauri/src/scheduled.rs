//! Envio agendado de e-mail (spec 41): fila local, um arquivo cifrado por
//! agendado em `scheduled/<id>.json` (só do usuário; XChaCha20-Poly1305 com
//! a chave `mail-scheduled` do cofre de senhas, como a spec 42; arquivo da
//! primeira versão, em texto, é lido e regravado cifrado), enviado pelo laço
//! de manutenção quando a hora chega. Irmão de `outbox.rs` (a espera curta da spec 16), que
//! nunca envia sobra; aqui a sobra é a regra: o agendado espera dias.
//!
//! Quem tirar o item do mapa primeiro vence (laço × cancelar × editar), e um
//! `forget` vale para o que está em voo: gravações conferem, sob o lock da
//! fila, que o item ainda está nela.
//!
//! Locks: o mapa tem `Mutex` próprio, nunca pego junto com o do estado; o
//! envio roda num thread próprio, sem webview, bandeja nem menu.

use crate::mailbox::{self, Draft};
use crate::state::{AppState, UI_WEBVIEW};
use crate::vault_key::{self, KeySource};
use papeo_core::i18n::{tr, trf};
use papeo_core::mail_schedule::{self as rules, BadTime, Due, State};
use papeo_core::sync::SyncKey;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

/// A fila de agendados de uma conta mudou (`{id}`): as janelas releem
/// `mail_scheduled`.
pub const CHANGED: &str = "papeo://mail-scheduled";
/// Espera da conexão com o SMTP para saber se há rede (R9).
const NET_CHECK: Duration = Duration::from_secs(3);
/// Nome da chave no cofre de senhas.
const KEY_ID: &str = "mail-scheduled";
/// Dados associados: os arquivos não servem a outro uso da mesma chave.
const AAD: &str = "papeo/mail-scheduled/v1";

/// Como fica no arquivo (e na memória).
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    account: String,
    /// Usuário, servidor e porta ao agendar (R12).
    #[serde(default)]
    from: String,
    draft: Draft,
    /// Hora marcada, segundos Unix (UTC).
    at: u64,
    #[serde(default)]
    created: u64,
    /// Marcado logo antes do SMTP (R10).
    #[serde(default)]
    sending: bool,
    #[serde(default)]
    state: State,
    #[serde(default)]
    error: Option<String>,
}

/// Agendado como a lista mostra.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledView {
    pub sched_id: String,
    pub subject: String,
    pub to: Vec<String>,
    pub at: u64,
    pub state: State,
    pub error: Option<String>,
}

#[derive(Default)]
struct Queue {
    items: HashMap<String, Item>,
    /// Quantos `forget` já passaram (como em `outbox.rs`).
    forgets: u64,
}

pub struct Scheduled {
    dir: PathBuf,
    /// De onde vem a chave.
    source: KeySource,
    /// A chave, depois de lida do cofre.
    key: Mutex<Option<SyncKey>>,
    /// A pasta já foi lida (não foi se o cofre não respondeu ao abrir).
    loaded: AtomicBool,
    queue: Mutex<Queue>,
    /// Um envio por vez (o laço não começa outro com um em curso).
    running: AtomicBool,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn path_of(dir: &Path, sched: &str) -> PathBuf {
    dir.join(format!("{sched}.json"))
}

fn write(dir: &Path, key: &SyncKey, sched: &str, item: &Item) -> Result<(), String> {
    let plain = serde_json::to_vec(item).map_err(|e| e.to_string())?;
    let body = vault_key::seal_bytes(key, AAD, &plain)?;
    crate::secrets::write_private(&path_of(dir, sched), &body)
}

/// Um arquivo da fila lido.
enum Read {
    /// Cifrado (o formato atual).
    Sealed(Item),
    /// Em texto, da primeira versão: regravar cifrado.
    Plain(Item),
}

impl Read {
    fn item(self) -> Item {
        match self {
            Read::Sealed(i) | Read::Plain(i) => i,
        }
    }
}

/// `None`: não abre (outra chave, estragado, meio gravado).
fn read(path: &Path, key: Option<&SyncKey>) -> Option<Read> {
    let bytes = std::fs::read(path).ok()?;
    if let Ok(item) = serde_json::from_slice::<Item>(&bytes) {
        return Some(Read::Plain(item));
    }
    let plain = vault_key::open_bytes(key?, AAD, &bytes)?;
    serde_json::from_slice(&plain).ok().map(Read::Sealed)
}

/// Há algum arquivo da primeira versão (em texto) na pasta?
fn has_plain(dir: &Path) -> bool {
    entries(dir)
        .iter()
        .any(|(_, path)| matches!(read(path, None), Some(Read::Plain(_))))
}

/// Arquivos da pasta: (id, caminho), só no formato de `outbox::valid_id`.
fn entries(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(list) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    list.flatten()
        .filter_map(|e| {
            let path = e.path();
            let stem = path.file_stem()?.to_str()?.to_owned();
            (path.extension()? == "json" && crate::outbox::valid_id(&stem)).then_some((stem, path))
        })
        .collect()
}

/// Lê a pasta ao abrir: a marca de envio que sobrou vira "pode ter sido
/// enviado" (R10); gravação pela metade sai; arquivo em texto (primeira
/// versão) é regravado cifrado com `key`. Nunca apaga por idade.
fn load(dir: &Path, key: Option<&SyncKey>) -> HashMap<String, Item> {
    let mut items = HashMap::new();
    for (id, path) in entries(dir) {
        let Some(read) = read(&path, key) else {
            continue;
        };
        let plain = matches!(read, Read::Plain(_));
        let mut item = read.item();
        if plain {
            match key {
                Some(key) => {
                    if let Err(err) = write(dir, key, &id, &item) {
                        eprintln!("papeo: não deu para cifrar um e-mail agendado: {err}");
                    }
                }
                None => continue,
            }
        }
        item.state = rules::on_load(item.state, item.sending);
        item.sending = false;
        items.insert(id, item);
    }
    if let Ok(list) = std::fs::read_dir(dir) {
        for e in list.flatten() {
            if e.path().extension().is_some_and(|x| x == "tmp-papeo") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    items
}

pub fn init(app: &AppHandle, local_data: &Path) {
    init_with(app, local_data, KeySource::Vault(KEY_ID));
}

/// Autoteste: chave só na memória (nada no cofre do sistema).
#[cfg(feature = "selftest")]
pub fn init_test(app: &AppHandle, local_data: &Path) {
    init_with(app, local_data, KeySource::Memory(Mutex::new(None)));
}

fn init_with(app: &AppHandle, local_data: &Path, source: KeySource) {
    app.manage(Scheduled {
        dir: local_data.join("scheduled"),
        source,
        key: Mutex::new(None),
        loaded: AtomicBool::new(false),
        queue: Mutex::new(Queue::default()),
        running: AtomicBool::new(false),
    });
    if let Ok(s) = queue(app) {
        ensure_loaded(app, &s);
    }
}

/// A chave da fila (lida do cofre uma vez; `create`: cria se não existe).
/// `Err`: o cofre não respondeu. O lock da chave fica preso durante a
/// consulta ao cofre: um `forget_all` no meio não deixa na memória a chave
/// que ele apagou. Nunca com o lock da fila.
fn key_of(app: &AppHandle, s: &Scheduled, create: bool) -> Result<Option<SyncKey>, String> {
    let mut slot = s.key.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(key) = slot.clone() {
        return Ok(Some(key));
    }
    let key = vault_key::get(app, &s.source, create)?;
    slot.clone_from(&key);
    Ok(key)
}

/// Lê a pasta se ainda não leu (o cofre pode não ter respondido ao abrir:
/// tenta de novo a cada passada do laço, sem apagar nada).
fn ensure_loaded(app: &AppHandle, s: &Scheduled) {
    if s.loaded.load(Ordering::SeqCst) {
        return;
    }
    let key = match key_of(app, s, false) {
        Ok(None) if has_plain(&s.dir) => key_of(app, s, true),
        other => other,
    };
    let Ok(key) = key else {
        return;
    };
    load_queue(s, key.as_ref(), |account| {
        crate::mail_cache::has_mail(app, account)
    });
}

/// Lê a pasta para a fila com `key`; só ficam os itens de contas que
/// `keep` aceita (com o IMAP). `false`: não carregou (um `forget` passou
/// durante a leitura, ou outra leitura chegou antes).
fn load_queue(s: &Scheduled, key: Option<&SyncKey>, mut keep: impl FnMut(&str) -> bool) -> bool {
    let seen = s.queue.lock().unwrap_or_else(|e| e.into_inner()).forgets;
    let mut items = load(&s.dir, key);
    // Conta removida (ou sem IMAP) enquanto o cofre não respondia: o
    // `forget` dela não conseguiu ler os cifrados; não volta à fila. O lock
    // do estado fica fora do da fila.
    items.retain(|_, item| keep(&item.account));
    let mut q = s.queue.lock().unwrap_or_else(|e| e.into_inner());
    // Um `forget` durante a leitura: a lista pode trazer o que ele apagou;
    // lê de novo na próxima passada.
    if q.forgets != seen {
        return false;
    }
    if s.loaded.swap(true, Ordering::SeqCst) {
        return false;
    }
    for (id, item) in items {
        q.items.entry(id).or_insert(item);
    }
    true
}

/// A chave já lida (quem tem item na fila tem a chave).
fn cached_key(s: &Scheduled) -> Result<SyncKey, String> {
    s.key
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or_else(|| tr("Cofre de senhas indisponível.").to_owned())
}

fn queue(app: &AppHandle) -> Result<tauri::State<'_, Scheduled>, String> {
    app.try_state::<Scheduled>()
        .ok_or_else(|| tr("Fila de envio indisponível.").to_owned())
}

/// Grava o item só se ele ainda está na fila (conferido sob o lock, que
/// fica preso durante a gravação): um `forget` que já passou não volta.
fn write_live(s: &Scheduled, sched: &str, update: impl FnOnce(&mut Item)) -> Result<bool, String> {
    let mut q = s.queue.lock().unwrap_or_else(|e| e.into_inner());
    let Some(item) = q.items.get_mut(sched) else {
        return Ok(false);
    };
    update(item);
    let item = item.clone();
    write(&s.dir, &cached_key(s)?, sched, &item).map(|()| true)
}

/// Conta de envio como está agora (`None`: sem a conta ou sem o IMAP).
fn fingerprint(app: &AppHandle, id: &str) -> Option<String> {
    let state = app.state::<AppState>();
    let inner = state.lock();
    let mail = inner.service(id).ok()?.mail.as_ref()?;
    Some(format!("{}@{}:{}", mail.user, mail.host, mail.port))
}

/// Avisa as janelas da conta que a fila mudou.
fn changed(app: &AppHandle, id: &str) {
    #[derive(Clone, Serialize)]
    struct Changed<'a> {
        id: &'a str,
    }
    let _ = app.emit_to(UI_WEBVIEW, CHANGED, Changed { id });
    let _ = app.emit_to(
        format!("{}{id}", crate::detach::READER_PREFIX).as_str(),
        CHANGED,
        Changed { id },
    );
}

/// Agenda o e-mail (R1–R5): confere a hora, o limite e o e-mail como o envio
/// confere, e guarda na fila.
pub fn schedule(
    app: &AppHandle,
    id: String,
    draft: Draft,
    at: u64,
) -> Result<ScheduledView, String> {
    match rules::check_time(at, now()) {
        Err(BadTime::TooSoon) => {
            return Err(tr("Escolha uma hora pelo menos 1 minuto à frente.").into())
        }
        Err(BadTime::TooFar) => return Err(tr("Escolha uma data até 1 ano à frente.").into()),
        Ok(()) => {}
    }
    mailbox::validate(app, &id, &draft)?;
    let s = queue(app)?;
    ensure_loaded(app, &s);
    let key =
        key_of(app, &s, true)?.ok_or_else(|| tr("Cofre de senhas indisponível.").to_owned())?;
    let sched = crate::outbox::new_id();
    // Conferir a conta fora do lock da fila; um `forget` no meio obriga a
    // conferir de novo (como `outbox::enqueue`).
    let item = loop {
        let seen = s.queue.lock().unwrap_or_else(|e| e.into_inner()).forgets;
        let from = fingerprint(app, &id)
            .ok_or_else(|| tr("Esta conta não tem o e-mail por IMAP configurado.").to_owned())?;
        let mut q = s.queue.lock().unwrap_or_else(|e| e.into_inner());
        if q.forgets != seen {
            continue;
        }
        if q.items.values().filter(|i| i.account == id).count() >= rules::LIMIT {
            return Err(trf(
                "Esta conta já tem {n} e-mails agendados. Envie ou cancele um antes de agendar outro.",
                &[("n", &rules::LIMIT.to_string())],
            ));
        }
        let item = Item {
            account: id.clone(),
            from,
            draft: draft.clone(),
            at,
            created: now(),
            sending: false,
            state: State::Waiting,
            error: None,
        };
        // Grava sob o lock: o arquivo e o mapa entram juntos.
        write(&s.dir, &key, &sched, &item)?;
        q.items.insert(sched.clone(), item.clone());
        break item;
    };
    changed(app, &id);
    Ok(view(&sched, &item))
}

fn view(sched: &str, item: &Item) -> ScheduledView {
    ScheduledView {
        sched_id: sched.to_owned(),
        subject: item.draft.subject.clone(),
        to: item
            .draft
            .to
            .iter()
            .chain(&item.draft.cc)
            .chain(&item.draft.bcc)
            .cloned()
            .collect(),
        at: item.at,
        state: item.state,
        error: item.error.clone(),
    }
}

/// Agendados da conta, pela hora (R14).
/// Algum e-mail agendado está saindo agora: reiniciar o app no meio o
/// deixaria como "pode ter sido enviado" (spec 10, R11).
pub fn busy(app: &AppHandle) -> bool {
    let Ok(s) = queue(app) else {
        return false;
    };
    let q = s.queue.lock().unwrap_or_else(|e| e.into_inner());
    q.items.values().any(|i| i.sending)
}

pub fn list(app: &AppHandle, id: &str) -> Result<Vec<ScheduledView>, String> {
    let s = queue(app)?;
    ensure_loaded(app, &s);
    let q = s.queue.lock().unwrap_or_else(|e| e.into_inner());
    let mut out: Vec<ScheduledView> = q
        .items
        .iter()
        .filter(|(_, i)| i.account == id)
        .map(|(k, i)| view(k, i))
        .collect();
    out.sort_by_key(|v| (v.at, v.sched_id.clone()));
    Ok(out)
}

/// Tira o item da fila e apaga o arquivo (cancelar, editar, enviar agora).
/// Em envio agora: recusa (quem tirou primeiro vence).
fn take(app: &AppHandle, sched: &str) -> Result<Item, String> {
    if !crate::outbox::valid_id(sched) {
        return Err(tr("Este e-mail agendado não existe mais.").into());
    }
    let s = queue(app)?;
    let item = {
        let mut q = s.queue.lock().unwrap_or_else(|e| e.into_inner());
        match q.items.get(sched) {
            None => return Err(tr("Este e-mail agendado não existe mais.").into()),
            Some(i) if i.state == State::Sending => {
                return Err(tr("Este e-mail está sendo enviado agora.").into())
            }
            Some(_) => {}
        }
        let item = q.items.remove(sched).expect("conferido acima");
        if let Err(err) = std::fs::remove_file(path_of(&s.dir, sched)) {
            if err.kind() != std::io::ErrorKind::NotFound {
                // Volta: o arquivo continua e o item também.
                q.items.insert(sched.to_owned(), item);
                return Err(err.to_string());
            }
        }
        item
    };
    changed(app, &item.account);
    Ok(item)
}

/// Cancelar (R15): sai da fila e do disco.
pub fn cancel(app: &AppHandle, sched: &str) -> Result<(), String> {
    take(app, sched).map(|_| ())
}

/// Editar (R16): sai da fila e volta ao editor, com o mesmo `draftToken`.
pub fn edit(app: &AppHandle, sched: &str) -> Result<(String, Draft), String> {
    take(app, sched).map(|i| (i.account, i.draft))
}

/// Enviar agora (R17): sai da fila e passa pela espera para desfazer.
pub fn send_now(app: &AppHandle, sched: &str) -> Result<(String, crate::outbox::Hold), String> {
    let item = take(app, sched)?;
    match crate::outbox::hold(app, item.account.clone(), item.draft.clone()) {
        Ok(hold) => Ok((item.account, hold)),
        Err(err) => {
            // Não saiu: volta à fila como estava.
            if let Ok(s) = queue(app) {
                let mut q = s.queue.lock().unwrap_or_else(|e| e.into_inner());
                let saved = cached_key(&s).and_then(|key| write(&s.dir, &key, sched, &item));
                if saved.is_ok() {
                    q.items.insert(sched.to_owned(), item.clone());
                }
            }
            changed(app, &item.account);
            Err(err)
        }
    }
}

/// Conta saiu do IMAP ou dados apagados (R20): os agendados dela saem, e um
/// em voo não grava mais nada. `Err`: algum arquivo ficou.
pub fn forget(app: &AppHandle, id: &str) -> Result<(), String> {
    let Ok(s) = queue(app) else {
        return Ok(());
    };
    // Fila ainda não lida (cofre fora do ar ao abrir): tenta a chave para
    // achar no disco os cifrados da conta. Sem lock da fila.
    let _ = key_of(app, &s, false);
    let gone = forget_in(&s, Some(id));
    if gone.0 {
        changed(app, id);
    }
    gone.1
}

/// "Esqueci o PIN" (R20): a pasta inteira, de todas as contas, e a chave.
pub fn forget_all(app: &AppHandle) -> Result<(), String> {
    let Ok(s) = queue(app) else {
        return Ok(());
    };
    let files = forget_in(&s, None).1;
    // Memória e cofre sob o mesmo lock (ver `key_of`).
    let key = {
        let mut slot = s.key.lock().unwrap_or_else(|e| e.into_inner());
        *slot = None;
        vault_key::delete(app, &s.source)
    };
    files.and(key)
}

/// Tira da fila (e do disco) os agendados de `only`, ou todos. Só a conta
/// pedida perde arquivos: os dela no mapa e os que abrem com o dela no
/// disco, com as sobras de gravação (`<id>.tmp-papeo`) desses mesmos ids.
fn forget_in(s: &Scheduled, only: Option<&str>) -> (bool, Result<(), String>) {
    let key = s.key.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut q = s.queue.lock().unwrap_or_else(|e| e.into_inner());
    q.forgets += 1;
    let before = q.items.len();
    let mut ids: Vec<String> = q
        .items
        .iter()
        .filter(|(_, i)| only.is_none_or(|id| id == i.account))
        .map(|(k, _)| k.clone())
        .collect();
    q.items
        .retain(|_, i| only.is_some_and(|id| id != i.account));
    let any = q.items.len() != before;
    let mut failed: Option<String> = None;
    let mut fail = |err: std::io::Error| {
        if err.kind() != std::io::ErrorKind::NotFound {
            failed.get_or_insert(err.to_string());
        }
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    match only {
        None => match std::fs::read_dir(&s.dir) {
            Ok(list) => paths.extend(list.flatten().map(|e| e.path())),
            Err(err) => fail(err),
        },
        Some(id) => {
            // No disco e fora do mapa (não abriu ao carregar): pelo conteúdo.
            for (sched, path) in entries(&s.dir) {
                if !ids.contains(&sched)
                    && read(&path, key.as_ref()).is_some_and(|r| r.item().account == id)
                {
                    ids.push(sched);
                }
            }
            for sched in &ids {
                paths.push(path_of(&s.dir, sched));
                paths.push(s.dir.join(format!("{sched}.tmp-papeo")));
            }
        }
    }
    for path in paths {
        if let Err(err) = std::fs::remove_file(&path) {
            fail(err);
        }
    }
    let result = match failed {
        Some(err) => Err(trf(
            "Não deu para apagar os e-mails agendados: {erro}",
            &[("erro", &err)],
        )),
        None => Ok(()),
    };
    (any, result)
}

/// Laço de manutenção (a cada 15 s, R6): com um agendado vencido, envia
/// num thread próprio (um por vez). Vale bloqueado ou não (R19).
pub fn tick(app: &AppHandle) {
    let Ok(s) = queue(app) else {
        return;
    };
    ensure_loaded(app, &s);
    let t = now();
    let any = s
        .queue
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .items
        .values()
        .any(|i| rules::due(i.state, i.at, t) != Due::Wait);
    if !any || s.running.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        run_due(&app);
        if let Ok(s) = queue(&app) {
            s.running.store(false, Ordering::SeqCst);
        }
    });
}

/// O SMTP da conta responde (há rede)? Sem rede, o agendado espera (R9).
fn online(app: &AppHandle, id: &str) -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    let server = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        match inner.service(id).ok().and_then(|s| s.mail.as_ref()) {
            Some(mail) => crate::mailbox::smtp_of(mail),
            None => return true,
        }
    };
    // Todos os endereços, como o envio: com IPv6 quebrado o primeiro
    // costuma ser o IPv6, e o agendado ficaria esperando a rede para sempre.
    (server.host.as_str(), server.port)
        .to_socket_addrs()
        .is_ok_and(|mut addrs| {
            addrs.any(|addr| TcpStream::connect_timeout(&addr, NET_CHECK).is_ok())
        })
}

/// Hora local para os avisos.
fn local_time(at: u64) -> String {
    use chrono::{Local, TimeZone};
    i64::try_from(at)
        .ok()
        .and_then(|s| Local.timestamp_opt(s, 0).single())
        .map(|d| d.format("%d/%m %H:%M").to_string())
        .unwrap_or_default()
}

pub(crate) fn notice(app: &AppHandle, id: &str, body: String) {
    let title = app
        .state::<AppState>()
        .lock()
        .service(id)
        .map(|s| s.name.clone())
        .unwrap_or_default();
    let _ = crate::notifications::show(
        app,
        &title,
        &body,
        None,
        crate::notifications::Target {
            service_id: id.to_owned(),
            chat: None,
            reply: false,
            later: false,
            task: None,
            remind_at: None,
        },
    );
}

fn run_due(app: &AppHandle) {
    let Ok(s) = queue(app) else {
        return;
    };
    let t = now();
    let due: Vec<(String, Item, Due)> = {
        let q = s.queue.lock().unwrap_or_else(|e| e.into_inner());
        let mut list: Vec<(String, Item, Due)> = q
            .items
            .iter()
            .map(|(k, i)| (k.clone(), i.clone(), rules::due(i.state, i.at, t)))
            .filter(|(_, _, d)| *d != Due::Wait)
            .collect();
        list.sort_by_key(|(_, i, _)| i.at);
        list
    };
    for (sched, item, decision) in due {
        let id = item.account.clone();
        match decision {
            Due::Wait => {}
            Due::MarkLate => {
                if write_live(&s, &sched, |i| i.state = State::Late).unwrap_or(false) {
                    notice(
                        app,
                        &id,
                        trf(
                            "Um e-mail agendado para {hora} não saiu (o Papeo estava fechado ou sem rede). Abra Agendados para enviar, editar ou cancelar.",
                            &[("hora", &local_time(item.at))],
                        ),
                    );
                    changed(app, &id);
                }
            }
            Due::Send { late } => send_one(app, &s, &sched, &item, late),
        }
    }
}

fn send_one(app: &AppHandle, s: &Scheduled, sched: &str, item: &Item, late: bool) {
    let id = item.account.clone();
    // R12: conta trocada depois de agendar.
    if fingerprint(app, &id).as_deref() != Some(item.from.as_str()) {
        if write_live(s, sched, |i| i.state = State::AccountChanged).unwrap_or(false) {
            changed(app, &id);
        }
        return;
    }
    // R9: sem rede, espera (o atraso conta desde a hora marcada).
    if !online(app, &id) {
        return;
    }
    // R10: a marca vai ao disco antes do SMTP; saiu da fila no meio
    // (cancelar, editar, `forget`): não envia.
    match write_live(s, sched, |i| {
        i.sending = true;
        i.state = State::Sending;
    }) {
        Ok(true) => {}
        Ok(false) => return,
        Err(err) => {
            // A marca não chegou ao disco: o SMTP não começou, então não é
            // "pode ter sido enviado" (`write_live` já a pôs na memória).
            let _ = write_live(s, sched, |i| {
                i.sending = false;
                i.state = State::Failed;
                i.error = Some(err.clone());
            });
            changed(app, &id);
            return;
        }
    }
    changed(app, &id);
    let result = mailbox::send_checked(app.clone(), id.clone(), item.draft.clone());
    match result {
        Ok(()) => {
            // R13: sai da fila e do disco (Enviados e rascunho: `mailbox::send`).
            {
                let mut q = s.queue.lock().unwrap_or_else(|e| e.into_inner());
                q.items.remove(sched);
                let _ = std::fs::remove_file(path_of(&s.dir, sched));
            }
            if late {
                notice(
                    app,
                    &id,
                    trf(
                        "E-mail agendado enviado com atraso (era para {hora}).",
                        &[("hora", &local_time(item.at))],
                    ),
                );
            }
        }
        Err(failure) => {
            // R11: fica como "Falhou", com aviso, sem tentar sozinho. Sem
            // resposta do SMTP (pode ter sido depois do DATA): "pode ter
            // sido enviado", e reenviar pede confirmação na tela.
            let state = rules::after_failure(failure.unsure);
            let error = failure.text;
            let kept = write_live(s, sched, |i| {
                i.sending = false;
                i.state = state;
                i.error = Some(error.clone());
            })
            .unwrap_or(false);
            if kept {
                let body = if state == State::MaybeSent {
                    trf(
                        "Um e-mail agendado pode ter saído, mas o servidor não confirmou ({erro}). Confira em Enviados antes de enviar de novo.",
                        &[("erro", &error)],
                    )
                } else {
                    trf(
                        "Um e-mail agendado não foi enviado: {erro}",
                        &[("erro", &error)],
                    )
                };
                notice(app, &id, body);
            }
        }
    }
    changed(app, &id);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(subject: &str) -> Draft {
        serde_json::from_value(serde_json::json!({
            "to": ["a@x.com"],
            "subject": subject,
            "body": "oi",
            "draftToken": "0123456789abcdef01234567",
            "attachments": [{"name": "a.txt", "mime": "text/plain", "data": "b2k="}],
        }))
        .unwrap()
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "papeo-scheduled-{name}-{}",
            crate::outbox::new_id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn item(account: &str) -> Item {
        Item {
            account: account.into(),
            from: "a@x.com@imap.x.com:993".into(),
            draft: draft("Olá"),
            at: 1_900_000_000,
            created: 10,
            sending: false,
            state: State::Waiting,
            error: None,
        }
    }

    const KEY: [u8; 32] = [9; 32];

    fn key() -> SyncKey {
        SyncKey::from_bytes(KEY)
    }

    fn queue_in(dir: &Path) -> Scheduled {
        Scheduled {
            dir: dir.to_path_buf(),
            source: KeySource::Memory(Mutex::new(Some(KEY))),
            key: Mutex::new(Some(key())),
            loaded: AtomicBool::new(true),
            queue: Mutex::new(Queue::default()),
            running: AtomicBool::new(false),
        }
    }

    #[test]
    fn scheduled_file_round_trip_is_private() {
        let dir = temp_dir("rt");
        let id = crate::outbox::new_id();
        let mut it = item("svc-1");
        it.sending = true;
        write(&dir, &key(), &id, &it).unwrap();
        // Baixo (a) da revisão: nada do e-mail em texto no disco.
        let raw = String::from_utf8_lossy(&std::fs::read(path_of(&dir, &id)).unwrap()).into_owned();
        for plain in ["Olá", "a@x.com", "svc-1", "b2k=", "0123456789abcdef"] {
            assert!(!raw.contains(plain), "{plain}");
        }
        // Outra chave não abre.
        assert!(read(&path_of(&dir, &id), Some(&SyncKey::from_bytes([1; 32]))).is_none());
        assert!(read(&path_of(&dir, &id), None).is_none());
        let back = read(&path_of(&dir, &id), Some(&key())).unwrap().item();
        assert_eq!(back.account, "svc-1");
        assert_eq!(back.at, 1_900_000_000);
        assert_eq!(back.draft.subject, "Olá");
        assert_eq!(
            back.draft.draft_token.as_deref(),
            Some("0123456789abcdef01234567")
        );
        assert_eq!(back.draft.attachments[0].data, "b2k=");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(path_of(&dir, &id))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // Ao abrir: a marca de envio que sobrou vira "pode ter sido enviado".
        let loaded = load(&dir, Some(&key()));
        assert_eq!(loaded[&id].state, State::MaybeSent);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Baixo (a) da revisão: arquivo da primeira versão (em texto) é lido e
    /// regravado cifrado; sem a chave, fica onde está.
    #[test]
    fn plain_scheduled_file_is_migrated() {
        let dir = temp_dir("plain");
        let id = crate::outbox::new_id();
        // Arquivo antigo, sem `state`: esperando.
        std::fs::write(
            path_of(&dir, &id),
            serde_json::json!({"account": "svc-1", "draft": draft("Segredo"), "at": 5}).to_string(),
        )
        .unwrap();
        assert!(has_plain(&dir));
        assert!(load(&dir, None).is_empty());
        let loaded = load(&dir, Some(&key()));
        assert_eq!(loaded[&id].state, State::Waiting);
        assert_eq!(loaded[&id].draft.subject, "Segredo");
        let raw = String::from_utf8_lossy(&std::fs::read(path_of(&dir, &id)).unwrap()).into_owned();
        assert!(!raw.contains("Segredo") && !raw.contains("svc-1"));
        assert!(!has_plain(&dir));
        assert!(matches!(
            read(&path_of(&dir, &id), Some(&key())),
            Some(Read::Sealed(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn forget_all_drops_scheduled_and_late_writes() {
        let dir = temp_dir("forget");
        let s = queue_in(&dir);
        let (a, b) = (crate::outbox::new_id(), crate::outbox::new_id());
        for (k, acc) in [(&a, "svc-a"), (&b, "svc-b")] {
            let it = item(acc);
            write(&dir, &key(), k, &it).unwrap();
            s.queue.lock().unwrap().items.insert(k.clone(), it);
        }
        // Só no disco (não abriu ao carregar) e da conta a: sai também.
        let c = crate::outbox::new_id();
        write(&dir, &key(), &c, &item("svc-a")).unwrap();
        // Sobras de gravação: a da conta a sai; a de b fica (baixo (h)).
        std::fs::write(dir.join(format!("{a}.tmp-papeo")), b"").unwrap();
        std::fs::write(dir.join(format!("{b}.tmp-papeo")), b"").unwrap();
        // Uma conta: só a dela.
        let (any, r) = forget_in(&s, Some("svc-a"));
        r.unwrap();
        assert!(any);
        assert!(!path_of(&dir, &a).exists() && path_of(&dir, &b).exists());
        assert!(!path_of(&dir, &c).exists());
        assert!(!dir.join(format!("{a}.tmp-papeo")).exists());
        assert!(dir.join(format!("{b}.tmp-papeo")).exists());
        // Gravação atrasada do item esquecido (em voo): não volta.
        assert!(!write_live(&s, &a, |i| i.state = State::Failed).unwrap());
        assert!(!path_of(&dir, &a).exists());
        // Tudo ("Esqueci o PIN").
        let (_, r) = forget_in(&s, None);
        r.unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        assert!(s.queue.lock().unwrap().items.is_empty());
        assert!(!write_live(&s, &b, |i| i.sending = true).unwrap());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Re-checagem L3 do PR #17: um `forget` no meio da leitura descarta a
    /// lista lida (que ainda trazia o apagado); a próxima leitura não traz
    /// a conta esquecida.
    #[test]
    fn forget_during_load_discards_the_read() {
        let dir = temp_dir("race");
        let s = queue_in(&dir);
        s.loaded.store(false, Ordering::SeqCst);
        let (a, b) = (crate::outbox::new_id(), crate::outbox::new_id());
        write(&dir, &key(), &a, &item("svc-a")).unwrap();
        write(&dir, &key(), &b, &item("svc-b")).unwrap();
        let mut forgot = false;
        let loaded = load_queue(&s, Some(&key()), |_| {
            // A leitura já terminou e a fila ainda não foi tomada.
            if !forgot {
                forgot = true;
                forget_in(&s, Some("svc-a")).1.unwrap();
            }
            true
        });
        assert!(forgot && !loaded);
        assert!(!s.loaded.load(Ordering::SeqCst));
        assert!(s.queue.lock().unwrap().items.is_empty());
        assert!(load_queue(&s, Some(&key()), |_| true));
        let items = s.queue.lock().unwrap().items.clone();
        assert_eq!(items.keys().collect::<Vec<_>>(), [&b]);
        // Já carregada: outra leitura não mexe.
        assert!(!load_queue(&s, Some(&key()), |_| true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Re-checagem L3 do PR #17: conta removida (ou sem IMAP) enquanto o
    /// cofre não respondia não volta à fila ao carregar.
    #[test]
    fn load_skips_accounts_without_imap() {
        let dir = temp_dir("gone");
        let s = queue_in(&dir);
        s.loaded.store(false, Ordering::SeqCst);
        let (a, b) = (crate::outbox::new_id(), crate::outbox::new_id());
        write(&dir, &key(), &a, &item("svc-a")).unwrap();
        write(&dir, &key(), &b, &item("svc-b")).unwrap();
        assert!(load_queue(&s, Some(&key()), |account| account != "svc-a"));
        let items = s.queue.lock().unwrap().items.clone();
        assert_eq!(items.keys().collect::<Vec<_>>(), [&b]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
