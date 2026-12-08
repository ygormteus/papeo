//! WhatsApp pelo leitor do Papeo (spec 52): uma sessão nativa por conta
//! (crate `papeo-whatsapp`), conversas guardadas na pasta da sessão,
//! avisos, contador, resposta rápida e os comandos da tela.
//!
//! Locks: o do estado (`AppState`) só por um instante (ler a conta, gravar a
//! situação), nunca junto com os daqui nem durante rede; o registro das
//! contas e o guarda de cada conta têm `Mutex` próprio, sempre nesta ordem
//! (registro, depois guarda; nunca o registro com um guarda pego).
//!
//! Os eventos de cada sessão são tratados em ordem por uma thread da conta
//! (`run_events`), que também grava o guarda em disco.

use crate::state::{publish, AppState, MailLive, MailStatus, MAIN_WINDOW, UI_WEBVIEW};
use base64::Engine as _;
use papeo_core::i18n::{tr, trf};
use papeo_whatsapp::session::{MediaTarget, Outgoing, QuoteRef};
use papeo_whatsapp::store::Msg;
use papeo_whatsapp::{
    qr, Change, ChatView, Incoming, Kind, Options, Quote, Session, Store, WaEvent,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// Situação da vinculação e da conexão (`{ id, link }`).
pub const STATE_EVENT: &str = "papeo://wa-state";
/// A lista de conversas mudou (`{ id }`; a tela pede `wa_chats`).
pub const CHATS_EVENT: &str = "papeo://wa-chats";
/// Mensagem nova ou alterada (`{ id, chat, msg }`), só desbloqueado.
pub const MESSAGE_EVENT: &str = "papeo://wa-message";
/// Clique num aviso: abre a conversa no leitor (`{ id, chat }`).
pub const REVEAL_EVENT: &str = "papeo://wa-reveal";
/// Prefixo do `open` dos avisos (vira o JID da conversa).
pub const OPEN_PREFIX: &str = "wa:";
/// Pasta do leitor dentro da pasta da sessão da conta.
const DIR: &str = "papeo-whatsapp";
/// Marca de conta vinculada (as chaves em `wa.db` valem).
const LINKED: &str = "linked";
/// Mensagens por pedido da tela.
const PAGE: usize = 50;
/// Avisa só mensagens recentes (a fila de quando o Papeo estava fechado
/// já tocou no celular).
const NOTIFY_MAX_AGE: i64 = 15 * 60;
/// Prazo da resposta rápida e dos envios.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(40);
/// Texto máximo de uma mensagem.
const TEXT_MAX: usize = 65_536;
/// Teto de um arquivo baixado ou enviado (R19, R20).
const MEDIA_MAX: u64 = 100 * 1024 * 1024;
/// Teto do que vai à tela como `data:` (áudio, figurinha).
const DATA_MAX: u64 = 16 * 1024 * 1024;
/// Prazo para baixar ou enviar um arquivo.
const MEDIA_TIMEOUT: Duration = Duration::from_secs(600);
/// Teto do cache de mídia baixada por conta (R39) e maior arquivo guardado
/// nele (vídeo grande baixa de novo).
const CACHE_MAX: u64 = 500 * 1024 * 1024;
const CACHE_FILE_MAX: u64 = 64 * 1024 * 1024;
/// Nomes dos grupos: no máximo uma consulta neste intervalo (R22).
const GROUPS_EVERY: Duration = Duration::from_secs(5 * 60);
/// Fotos de perfil na memória de cada conta (R24).
const AVATARS_MAX: usize = 20 * 1024 * 1024;
/// Conversa sem foto: não pergunta de novo antes disto.
const AVATAR_RETRY: Duration = Duration::from_secs(60 * 60);
const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

static GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// Sem vínculo: a tela oferece vincular.
    #[default]
    Unlinked,
    /// Mostrando o QR (ou o código) até o celular aprovar.
    Linking,
    Connecting,
    Connected,
    /// Sem conexão; a biblioteca tenta de novo sozinha.
    Offline,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LinkState {
    pub phase: Phase,
    /// QR em SVG enquanto vincula.
    pub qr: Option<String>,
    /// Código de 8 letras (vincular pelo número).
    pub code: Option<String>,
    /// Os QR acabaram sem vincular.
    pub expired: bool,
    /// O celular desvinculou o Papeo.
    pub logged_out: bool,
    /// Falha ao abrir a sessão.
    pub error: Option<String>,
}

struct Account {
    session_key: String,
    dir: PathBuf,
    store: Arc<Mutex<Store>>,
    session: Option<Arc<Session>>,
    generation: u64,
    link: LinkState,
    /// Conversa aberta no leitor (para não contar como não lida).
    open_chat: Option<String>,
    /// Última consulta dos nomes dos grupos.
    groups_at: Option<Instant>,
    /// Fotos de perfil (`data:`; `None` = sem foto) e quando foram pedidas.
    avatars: HashMap<String, (Option<String>, Instant)>,
    avatar_bytes: usize,
}

#[derive(Default)]
pub struct Whatsapps {
    accounts: Mutex<HashMap<String, Account>>,
    /// Uma operação por vez na pasta de cada conta: parar, apagar e começar
    /// uma sessão nova esperam a anterior (desvincular e vincular de novo
    /// logo em seguida não apaga a vinculação nova).
    dirs: Mutex<HashMap<PathBuf, Arc<DirGate>>>,
}

/// Vez na pasta de uma conta.
#[derive(Default)]
struct DirGate {
    lock: Arc<tokio::sync::Mutex<()>>,
    /// Paradas e limpezas pedidas e ainda não terminadas: passam na frente
    /// de uma sessão nova, mesmo que a tarefa delas ainda não tenha rodado.
    cleanups: AtomicUsize,
}

fn dir_gate(w: &Whatsapps, dir: &Path) -> Arc<DirGate> {
    w.dirs
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(dir.to_owned())
        .or_default()
        .clone()
}

/// Uma parada ou limpeza marcada já, na ordem do pedido (antes de a tela
/// saber); a vez na pasta vem depois, com `hold`.
struct Cleanup(Arc<DirGate>);

impl Cleanup {
    fn new(gate: Arc<DirGate>) -> Self {
        gate.cleanups.fetch_add(1, Ordering::SeqCst);
        Self(gate)
    }

    async fn hold(&self) -> tokio::sync::OwnedMutexGuard<()> {
        self.0.lock.clone().lock_owned().await
    }
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        self.0.cleanups.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A vez de começar uma sessão: depois de toda parada ou limpeza pedida.
async fn hold_for_start(gate: &DirGate) -> tokio::sync::OwnedMutexGuard<()> {
    loop {
        let guard = gate.lock.clone().lock_owned().await;
        if gate.cleanups.load(Ordering::SeqCst) == 0 {
            return guard;
        }
        drop(guard);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Para a sessão sem esperar para sempre (a pasta fica presa enquanto isso).
async fn stop_session(s: &Session) {
    let _ = tokio::time::timeout(Duration::from_secs(10), s.stop()).await;
}

fn registry(app: &AppHandle) -> Option<tauri::State<'_, Whatsapps>> {
    app.try_state::<Whatsapps>()
}

fn lock_accounts(w: &Whatsapps) -> std::sync::MutexGuard<'_, HashMap<String, Account>> {
    w.accounts.lock().unwrap_or_else(|e| e.into_inner())
}

fn lock_store(s: &Mutex<Store>) -> std::sync::MutexGuard<'_, Store> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn init(app: &AppHandle) {
    app.manage(Whatsapps::default());
    sync(app);
}

/// Pasta do leitor da conta (dentro da pasta da sessão: some junto com ela
/// ao remover a conta, sair dela ou esquecer o PIN).
fn data_dir(app: &AppHandle, session: &str) -> PathBuf {
    app.state::<AppState>().sessions_dir.join(session).join(DIR)
}

fn is_linked(dir: &Path) -> bool {
    dir.join(LINKED).exists()
}

/// Apaga as chaves de uma vinculação que não terminou.
fn remove_keys(dir: &Path) {
    for name in [
        papeo_whatsapp::session::DB_FILE,
        "wa.db-wal",
        "wa.db-shm",
        "wa.db-journal",
    ] {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

fn now() -> i64 {
    crate::state::now_secs().min(i64::MAX as u64) as i64
}

// ---------------------------------------------------------------------------
// Situação, contador e eventos para a tela

fn set_live(app: &AppHandle, id: &str, status: Option<MailStatus>, unread: Option<u32>) {
    let changed = {
        let state = app.state::<AppState>();
        let mut inner = state.lock();
        match inner.wa.get_mut(id) {
            Some(live) => {
                let mut changed = false;
                if let Some(s) = status.filter(|s| *s != live.status) {
                    live.status = s;
                    changed = true;
                }
                if let Some(u) = unread
                    .map(|u| u.min(crate::webviews::UNREAD_MAX))
                    .filter(|u| *u != live.unread)
                {
                    live.unread = u;
                    changed = true;
                }
                changed
            }
            None => false,
        }
    };
    if changed {
        publish(app);
    }
}

fn emit_ui<S: Serialize + Clone>(app: &AppHandle, id: &str, event: &str, payload: &S) {
    let _ = app.emit_to(UI_WEBVIEW, event, payload.clone());
    let _ = app.emit_to(
        format!("{}{id}", crate::detach::READER_PREFIX).as_str(),
        event,
        payload.clone(),
    );
}

fn emit_link(app: &AppHandle, id: &str, link: &LinkState) {
    emit_ui(
        app,
        id,
        STATE_EVENT,
        &serde_json::json!({ "id": id, "link": link }),
    );
}

fn emit_chats(app: &AppHandle, id: &str) {
    emit_ui(app, id, CHATS_EVENT, &serde_json::json!({ "id": id }));
}

/// Muda a situação da vinculação, se a sessão `generation` ainda vale.
fn set_link(app: &AppHandle, id: &str, generation: u64, f: impl FnOnce(&mut LinkState)) {
    let Some(w) = registry(app) else {
        return;
    };
    let link = {
        let mut accounts = lock_accounts(&w);
        let Some(acc) = accounts.get_mut(id).filter(|a| a.generation == generation) else {
            return;
        };
        let before = acc.link.clone();
        f(&mut acc.link);
        (acc.link != before).then(|| acc.link.clone())
    };
    if let Some(link) = link {
        emit_link(app, id, &link);
    }
}

fn store_of(app: &AppHandle, id: &str) -> Result<Arc<Mutex<Store>>, String> {
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    let accounts = lock_accounts(&w);
    accounts
        .get(id)
        .map(|a| a.store.clone())
        .ok_or_else(|| tr("Conta não encontrada.").into())
}

/// Pasta do leitor da conta.
fn dir_of(app: &AppHandle, id: &str) -> Result<PathBuf, String> {
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    let accounts = lock_accounts(&w);
    accounts
        .get(id)
        .map(|a| a.dir.clone())
        .ok_or_else(|| tr("Conta não encontrada.").into())
}

fn session_of(app: &AppHandle, id: &str) -> Result<Arc<Session>, String> {
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    let accounts = lock_accounts(&w);
    let acc = accounts.get(id).ok_or(tr("Conta não encontrada."))?;
    match (&acc.session, acc.link.phase) {
        (Some(s), Phase::Connected) => Ok(s.clone()),
        _ => Err(tr("Sem conexão com o WhatsApp. Tente de novo em instantes.").into()),
    }
}

fn unread_now(store: &Mutex<Store>) -> u32 {
    lock_store(store).unread_total(now())
}

// ---------------------------------------------------------------------------
// Ciclo de vida

/// Liga e desliga as sessões conforme as contas no leitor.
pub fn sync(app: &AppHandle) {
    let Some(w) = registry(app) else {
        return;
    };
    let state = app.state::<AppState>();
    let wanted: HashMap<String, String> = state
        .lock()
        .config
        .services
        .iter()
        .filter(|s| s.wa_reader())
        .map(|s| (s.id.clone(), s.session.clone()))
        .collect();
    let mut stopped = Vec::new();
    let mut start = Vec::new();
    let mut statuses = Vec::new();
    {
        let mut accounts = lock_accounts(&w);
        accounts.retain(|id, acc| {
            let keep = wanted.get(id).is_some_and(|s| *s == acc.session_key);
            if !keep {
                if let Some(s) = acc.session.take() {
                    stopped.push((s, Cleanup::new(dir_gate(&w, &acc.dir))));
                }
                let _ = lock_store(&acc.store).flush();
            }
            keep
        });
        for (id, session) in &wanted {
            if accounts.contains_key(id) {
                continue;
            }
            let dir = data_dir(app, session);
            let linked = is_linked(&dir);
            let store = Store::open(&dir);
            let unread = store.unread_total(now());
            accounts.insert(
                id.clone(),
                Account {
                    session_key: session.clone(),
                    dir,
                    store: Arc::new(Mutex::new(store)),
                    session: None,
                    generation: 0,
                    link: LinkState {
                        phase: if linked {
                            Phase::Connecting
                        } else {
                            Phase::Unlinked
                        },
                        ..LinkState::default()
                    },
                    open_chat: None,
                    groups_at: None,
                    avatars: HashMap::new(),
                    avatar_bytes: 0,
                },
            );
            statuses.push((
                id.clone(),
                if linked {
                    MailStatus::Connecting
                } else {
                    MailStatus::NoPassword
                },
                unread,
            ));
            if linked {
                start.push(id.clone());
            }
        }
    }
    {
        let mut inner = state.lock();
        inner.wa.retain(|id, _| wanted.contains_key(id));
        for (id, status, unread) in statuses {
            inner.wa.insert(
                id,
                MailLive {
                    status,
                    unread,
                    generation: 0,
                },
            );
        }
    }
    for (s, cleanup) in stopped {
        tauri::async_runtime::spawn(async move {
            let dir = cleanup.hold().await;
            stop_session(&s).await;
            drop(cleanup);
            drop(dir);
        });
    }
    for id in start {
        start_session(app, &id, None);
    }
    publish(app);
}

/// Encerra todas as sessões e esquece as contas da memória (`sync`
/// recomeça). `logout`: desvincula também no WhatsApp (esquecer o PIN: os
/// dados das contas vão ser apagados).
pub fn stop_all(app: &AppHandle, logout: bool) {
    let Some(w) = registry(app) else {
        return;
    };
    let sessions: Vec<Arc<Session>> = {
        let mut accounts = lock_accounts(&w);
        accounts
            .drain()
            .filter_map(|(_, mut a)| {
                let _ = lock_store(&a.store).flush();
                a.session.take()
            })
            .collect()
    };
    for s in sessions {
        tauri::async_runtime::spawn(async move {
            if logout {
                let _ = tokio::time::timeout(Duration::from_secs(15), s.logout()).await;
            } else {
                s.stop().await;
            }
        });
    }
}

/// Grava as conversas de todas as contas (o app vai fechar).
pub fn flush_all(app: &AppHandle) {
    let Some(w) = registry(app) else {
        return;
    };
    let stores: Vec<Arc<Mutex<Store>>> = lock_accounts(&w)
        .values()
        .map(|a| a.store.clone())
        .collect();
    for store in stores {
        let _ = lock_store(&store).flush();
    }
}

/// Começa (ou recomeça) a sessão: conecta com as chaves que existem ou, sem
/// elas, vincula (QR, ou o código para `phone`).
fn start_session(app: &AppHandle, id: &str, phone: Option<String>) {
    let Some(w) = registry(app) else {
        return;
    };
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let (dir, store, old, linked, lock) = {
        let mut accounts = lock_accounts(&w);
        let Some(acc) = accounts.get_mut(id) else {
            return;
        };
        acc.generation = generation;
        let linked = is_linked(&acc.dir);
        acc.link = LinkState {
            phase: if linked {
                Phase::Connecting
            } else {
                Phase::Linking
            },
            ..LinkState::default()
        };
        emit_link(app, id, &acc.link);
        (
            acc.dir.clone(),
            acc.store.clone(),
            acc.session.take(),
            linked,
            dir_gate(&w, &acc.dir),
        )
    };
    set_live(
        app,
        id,
        Some(if linked {
            MailStatus::Connecting
        } else {
            MailStatus::NoPassword
        }),
        None,
    );
    let (tx, rx) = std::sync::mpsc::channel::<WaEvent>();
    {
        let app = app.clone();
        let id = id.to_owned();
        let store = store.clone();
        let dir = dir.clone();
        std::thread::Builder::new()
            .name("papeo-wa-events".into())
            .spawn(move || run_events(&app, &id, generation, &store, &dir, rx))
            .ok();
    }
    let app = app.clone();
    let id = id.to_owned();
    tauri::async_runtime::spawn(async move {
        // Depois de parar ou apagar o que veio antes (desvincular, o celular
        // desvinculou, desistir de vincular).
        let _dir = hold_for_start(&lock).await;
        if let Some(old) = old {
            stop_session(&old).await;
        }
        if !current(&app, &id, generation) {
            return;
        }
        if !is_linked(&dir) {
            // Chaves de uma tentativa anterior que não terminou.
            remove_keys(&dir);
        }
        let marker = dir.clone();
        let sink: papeo_whatsapp::Sink = Arc::new(move |e| {
            let _ = tx.send(e);
        });
        let opts = Options {
            dir,
            pair_phone: phone,
            history_per_chat: papeo_whatsapp::store::MSGS_MAX,
        };
        match Session::start(opts, sink).await {
            Ok(session) => {
                let stale = {
                    let Some(w) = registry(&app) else {
                        return;
                    };
                    let mut accounts = lock_accounts(&w);
                    match accounts.get_mut(&id).filter(|a| a.generation == generation) {
                        Some(acc) => {
                            acc.session = Some(session.clone());
                            None
                        }
                        None => Some(session),
                    }
                };
                if let Some(s) = stale {
                    // Desvincularam enquanto conectava: desvincula também no
                    // WhatsApp (melhor esforço), senão o aparelho fica na
                    // lista do celular.
                    if linked && !is_linked(&marker) {
                        let _ = tokio::time::timeout(Duration::from_secs(15), s.logout()).await;
                    } else {
                        stop_session(&s).await;
                    }
                }
            }
            Err(err) => {
                // Sem vínculo, a tela volta ao "vincular" mostrando o erro.
                set_link(&app, &id, generation, |l| {
                    l.phase = if linked {
                        Phase::Offline
                    } else {
                        Phase::Unlinked
                    };
                    l.qr = None;
                    l.code = None;
                    l.error = Some(err.clone());
                });
                if linked {
                    set_live(&app, &id, Some(MailStatus::Offline { detail: err }), None);
                }
            }
        }
    });
}

/// Geração da conta agora e a contagem de apagamentos (bloqueio que apaga,
/// "Esqueci o PIN"): o que vale conferir depois de esperar a rede.
fn epoch(app: &AppHandle, id: &str) -> (Option<u64>, u64) {
    let generation = registry(app).and_then(|w| lock_accounts(&w).get(id).map(|a| a.generation));
    (generation, crate::lock::wipes())
}

/// A sessão `generation` ainda é a da conta.
fn current(app: &AppHandle, id: &str, generation: u64) -> bool {
    registry(app).is_some_and(|w| {
        lock_accounts(&w)
            .get(id)
            .is_some_and(|a| a.generation == generation)
    })
}

/// Trata os eventos da sessão em ordem; grava o guarda no máximo a cada
/// 2 s (e no fim).
fn run_events(
    app: &AppHandle,
    id: &str,
    generation: u64,
    store: &Mutex<Store>,
    dir: &Path,
    rx: Receiver<WaEvent>,
) {
    let mut last_flush = Instant::now();
    let flush = |store: &Mutex<Store>| {
        let mut s = lock_store(store);
        if s.is_dirty() {
            let _ = s.flush();
        }
    };
    loop {
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(event) => {
                if !current(app, id, generation) {
                    break;
                }
                handle(app, id, generation, store, dir, event);
                if last_flush.elapsed() > Duration::from_secs(2) && current(app, id, generation) {
                    flush(store);
                    last_flush = Instant::now();
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if !current(app, id, generation) {
                    break;
                }
                flush(store);
                last_flush = Instant::now();
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    // A conta saiu, desvinculou ou esqueceu o PIN: quem a tirou já gravou
    // (ou apagou); gravar aqui recriaria a pasta apagada.
    if current(app, id, generation) {
        flush(store);
    }
}

fn handle(
    app: &AppHandle,
    id: &str,
    generation: u64,
    store: &Mutex<Store>,
    dir: &Path,
    event: WaEvent,
) {
    match event {
        WaEvent::Qr(code) => set_link(app, id, generation, |l| {
            l.phase = Phase::Linking;
            // `data:` para um `<img>`: a tela nunca põe HTML recebido por
            // evento na página.
            l.qr =
                qr::svg(&code).map(|svg| format!("data:image/svg+xml;base64,{}", B64.encode(svg)));
            l.expired = false;
            l.error = None;
        }),
        WaEvent::PairCode(code) => set_link(app, id, generation, |l| {
            l.phase = Phase::Linking;
            l.code = Some(code);
        }),
        WaEvent::PairTimeout => {
            set_link(app, id, generation, |l| {
                l.phase = Phase::Unlinked;
                l.qr = None;
                l.code = None;
                l.expired = true;
            });
            stop_quiet(app, id, generation, false);
        }
        WaEvent::Paired { .. } => {
            let _ = std::fs::write(dir.join(LINKED), b"1");
            set_link(app, id, generation, |l| {
                l.phase = Phase::Connecting;
                l.qr = None;
                l.code = None;
                l.expired = false;
                l.logged_out = false;
            });
            set_live(app, id, Some(MailStatus::Connecting), None);
        }
        WaEvent::Connected => {
            // Sem a marca (conta que já tinha chaves de antes da marca):
            // conectou, então está vinculada.
            if !is_linked(dir) {
                let _ = std::fs::write(dir.join(LINKED), b"1");
            }
            set_link(app, id, generation, |l| {
                l.phase = Phase::Connected;
                l.error = None;
            });
            set_live(app, id, Some(MailStatus::Ok), Some(unread_now(store)));
            refresh_groups(app, id, true);
        }
        WaEvent::Disconnected => {
            set_link(app, id, generation, |l| {
                if l.phase == Phase::Connected {
                    l.phase = Phase::Offline;
                }
            });
            if is_linked(dir) {
                set_live(
                    app,
                    id,
                    Some(MailStatus::Offline {
                        detail: String::new(),
                    }),
                    None,
                );
            }
        }
        WaEvent::LoggedOut => {
            // O celular desvinculou: as chaves não valem mais (R17).
            stop_quiet(app, id, generation, true);
            set_link(app, id, generation, |l| {
                *l = LinkState {
                    phase: Phase::Unlinked,
                    logged_out: true,
                    ..LinkState::default()
                };
            });
            set_live(app, id, Some(MailStatus::Auth), Some(0));
            emit_chats(app, id);
        }
        WaEvent::Message(inc) => on_message(app, id, store, &inc),
        WaEvent::History(h) => {
            lock_store(store).apply_history(&h);
            set_live(app, id, None, Some(unread_now(store)));
            emit_chats(app, id);
        }
        WaEvent::ReadElsewhere { chat } => {
            let changed = {
                let mut s = lock_store(store);
                let key = s.resolve(&chat);
                let before = s.chat(&key).map(|c| c.unread);
                s.mark_read_local(&key);
                before.is_some_and(|n| n > 0)
            };
            if changed {
                set_live(app, id, None, Some(unread_now(store)));
                emit_chats(app, id);
            }
        }
        WaEvent::PushName { jid, name } => lock_store(store).push_name(&jid, &name),
        WaEvent::Muted { chat, until } => {
            let changed = {
                let mut s = lock_store(store);
                let key = s.resolve(&chat);
                s.set_muted(&key, until)
            };
            if changed {
                set_live(app, id, None, Some(unread_now(store)));
                emit_chats(app, id);
            }
        }
    }
}

/// Encerra a sessão desta geração sem pedir nada ao WhatsApp. `wipe`:
/// apaga também as chaves e as conversas (desvinculada pelo celular).
fn stop_quiet(app: &AppHandle, id: &str, generation: u64, wipe: bool) {
    let Some(w) = registry(app) else {
        return;
    };
    let (session, dir, store, lock) = {
        let mut accounts = lock_accounts(&w);
        let Some(acc) = accounts.get_mut(id).filter(|a| a.generation == generation) else {
            return;
        };
        acc.open_chat = None;
        if wipe {
            acc.avatars.clear();
            acc.avatar_bytes = 0;
            acc.groups_at = None;
        }
        (
            acc.session.take(),
            acc.dir.clone(),
            acc.store.clone(),
            dir_gate(&w, &acc.dir),
        )
    };
    // Na ordem: um "vincular" pedido depois disto espera a limpeza.
    let cleanup = Cleanup::new(lock);
    if wipe {
        let _ = std::fs::remove_file(dir.join(LINKED));
        *lock_store(&store) = Store::empty(&dir);
    }
    tauri::async_runtime::spawn(async move {
        let held = cleanup.hold().await;
        if let Some(s) = session {
            stop_session(&s).await;
        }
        if wipe {
            let _ = tauri::async_runtime::spawn_blocking(move || wipe_dir(&dir)).await;
        } else if !is_linked(&dir) {
            remove_keys(&dir);
        }
        drop(cleanup);
        drop(held);
    });
}

/// Apaga a pasta do leitor (algumas tentativas: o SQLite pode demorar a
/// soltar o arquivo no Windows).
fn wipe_dir(dir: &Path) {
    for attempt in 0..5u64 {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => std::thread::sleep(Duration::from_millis(400 * (attempt + 1))),
        }
    }
}

// ---------------------------------------------------------------------------
// Mensagens recebidas

/// Resumo de uma mensagem para avisos e recentes, no idioma da pessoa.
pub fn summary(kind: Kind, text: &str, file_name: Option<&str>) -> String {
    let label = match kind {
        Kind::Text => return text.to_owned(),
        Kind::Image => tr("📷 Foto"),
        Kind::Video => tr("🎥 Vídeo"),
        Kind::Audio => tr("🎵 Áudio"),
        Kind::Voice => tr("🎤 Mensagem de voz"),
        Kind::Document => {
            return match file_name {
                Some(name) => format!("📄 {name}"),
                None => tr("📄 Documento").to_owned(),
            }
        }
        Kind::Sticker => tr("Figurinha"),
        Kind::Location => tr("📍 Localização"),
        Kind::Contact => tr("👤 Contato"),
        Kind::Poll => tr("📊 Enquete"),
        Kind::Other => tr("Mensagem não suportada"),
    };
    if text.trim().is_empty() {
        label.to_owned()
    } else {
        format!("{label}: {text}")
    }
}

fn on_message(app: &AppHandle, id: &str, store: &Mutex<Store>, inc: &Incoming) {
    let Some(w) = registry(app) else {
        return;
    };
    // Conversa e quem está olhando para ela: o registro, depois o estado,
    // depois o guarda (nunca dois ao mesmo tempo).
    let open_chat = lock_accounts(&w).get(id).and_then(|a| a.open_chat.clone());
    let key = lock_store(store).canonical(&inc.chat, inc.chat_alt.as_deref());
    // `is_focused` espera a thread principal: fora de qualquer lock.
    let focused = app
        .get_window(MAIN_WINDOW)
        .and_then(|win| win.is_focused().ok())
        .unwrap_or(false);
    let (locked, visible, site_open) = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        (
            inner.locked,
            inner.on_screen(id) && inner.reader(id),
            inner.site_view.contains(id),
        )
    };
    let seen =
        !inc.from_me && !locked && focused && visible && open_chat.as_deref() == Some(key.as_str());
    let change = lock_store(store).apply(inc, !inc.from_me && !seen);
    let Some(change) = change else {
        return;
    };
    let (chat, msg, new) = match change {
        Change::New { chat, msg } => (chat, msg, true),
        Change::Updated { chat, msg } => (chat, msg, false),
    };
    if inc.is_group && lock_store(store).is_unnamed(&chat) {
        refresh_groups(app, id, false);
    }
    if !locked {
        emit_ui(
            app,
            id,
            MESSAGE_EVENT,
            &serde_json::json!({ "id": id, "chat": chat, "msg": msg.for_ui() }),
        );
    }
    emit_chats(app, id);
    set_live(app, id, None, Some(unread_now(store)));
    if seen && new {
        // Aberta e à vista: lida já.
        let ids = vec![(msg.id.clone(), msg.sender.clone())];
        let app = app.clone();
        let id = id.to_owned();
        let chat = chat.clone();
        tauri::async_runtime::spawn(async move {
            if let Ok(s) = session_of(&app, &id) {
                let _ = s.mark_read(&chat, &ids).await;
            }
        });
        return;
    }
    // O site aberto por cima avisa sozinho; mensagens velhas da fila, as
    // nossas e as alterações não avisam.
    if !new || inc.from_me || site_open || now() - msg.ts > NOTIFY_MAX_AGE {
        return;
    }
    let (title, muted, sender) = {
        let s = lock_store(store);
        let view = s.chat(&chat);
        let muted = s.is_muted(&chat, now());
        let title = view
            .as_ref()
            .and_then(|v| v.name.clone().or_else(|| v.phone.clone()))
            .or_else(|| (!inc.push_name.trim().is_empty()).then(|| inc.push_name.clone()))
            .unwrap_or_else(|| "WhatsApp".to_owned());
        let sender = inc.is_group.then(|| {
            s.name_of(&inc.sender)
                .or_else(|| (!inc.push_name.trim().is_empty()).then(|| inc.push_name.clone()))
                .or_else(|| papeo_whatsapp::store::phone_of(&inc.sender))
                .unwrap_or_default()
        });
        (title, muted, sender)
    };
    if muted {
        return;
    }
    let text = summary(msg.kind, &msg.text, msg.file_name.as_deref());
    let body = match sender.filter(|s| !s.is_empty()) {
        Some(who) => format!("{who}: {text}"),
        None => text,
    };
    let open = format!("{OPEN_PREFIX}{chat}");
    let _ = crate::notify::deliver(app, id, &title, &body, Some(&open), false);
}

// ---------------------------------------------------------------------------
// Comandos

fn ensure_reader(app: &AppHandle, id: &str) -> Result<(), String> {
    let state = app.state::<AppState>();
    let inner = state.lock();
    if inner.locked {
        return Err(tr("Desbloqueie o Papeo primeiro.").into());
    }
    if !inner.service(id)?.wa_reader() {
        return Err(tr("Esta conta não está no leitor do Papeo.").into());
    }
    Ok(())
}

pub fn link_state(app: &AppHandle, id: &str) -> Result<LinkState, String> {
    ensure_reader(app, id)?;
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    let accounts = lock_accounts(&w);
    Ok(accounts.get(id).map(|a| a.link.clone()).unwrap_or_default())
}

/// Começa a vincular (R9): QR na tela ou, com `phone`, o código para
/// digitar no celular.
pub fn link(app: &AppHandle, id: &str, phone: Option<String>) -> Result<(), String> {
    ensure_reader(app, id)?;
    let phone = match phone.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(raw) => Some(papeo_whatsapp::phone_digits(raw).ok_or(tr(
            "Número inválido: use o código do país e o DDD (ex.: +55 11 98765-4321).",
        ))?),
        None => None,
    };
    {
        let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
        let accounts = lock_accounts(&w);
        let acc = accounts.get(id).ok_or(tr("Conta não encontrada."))?;
        if is_linked(&acc.dir) {
            return Err(tr("Esta conta já está vinculada.").into());
        }
    }
    start_session(app, id, phone);
    Ok(())
}

/// Desiste de vincular.
pub fn link_cancel(app: &AppHandle, id: &str) -> Result<(), String> {
    let Some(w) = registry(app) else {
        return Ok(());
    };
    let generation = {
        let accounts = lock_accounts(&w);
        match accounts.get(id) {
            Some(acc) if !is_linked(&acc.dir) => acc.generation,
            _ => return Ok(()),
        }
    };
    stop_quiet(app, id, generation, false);
    let fresh = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let link = {
        let mut accounts = lock_accounts(&w);
        accounts.get_mut(id).map(|acc| {
            acc.generation = fresh;
            acc.link = LinkState::default();
            acc.link.clone()
        })
    };
    if let Some(link) = link {
        emit_link(app, id, &link);
    }
    Ok(())
}

/// Desvincula no WhatsApp (melhor esforço) e apaga chaves e conversas
/// deste computador (R17).
pub async fn unlink(app: &AppHandle, id: &str) -> Result<(), String> {
    ensure_reader(app, id)?;
    let (session, dir, link, cleanup) = {
        let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
        let mut accounts = lock_accounts(&w);
        let acc = accounts.get_mut(id).ok_or(tr("Conta não encontrada."))?;
        // Antes de a tela poder pedir "vincular" de novo.
        let cleanup = Cleanup::new(dir_gate(&w, &acc.dir));
        acc.generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        acc.open_chat = None;
        acc.avatars.clear();
        acc.avatar_bytes = 0;
        acc.groups_at = None;
        let _ = std::fs::remove_file(acc.dir.join(LINKED));
        *lock_store(&acc.store) = Store::empty(&acc.dir);
        acc.link = LinkState::default();
        (
            acc.session.take(),
            acc.dir.clone(),
            acc.link.clone(),
            cleanup,
        )
    };
    emit_link(app, id, &link);
    set_live(app, id, Some(MailStatus::NoPassword), Some(0));
    emit_chats(app, id);
    let held = cleanup.hold().await;
    if let Some(s) = session {
        let _ = tokio::time::timeout(Duration::from_secs(15), s.logout()).await;
    }
    let wipe = dir.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || wipe_dir(&wipe)).await;
    drop(cleanup);
    drop(held);
    Ok(())
}

/// Conta removida (ou "sair da conta"): desvincula no WhatsApp em segundo
/// plano; a pasta some com a da sessão (`sessions::remove_later`).
pub fn forget_remote(app: &AppHandle, id: &str) {
    let Some(w) = registry(app) else {
        return;
    };
    let session = {
        let mut accounts = lock_accounts(&w);
        accounts.remove(id).and_then(|mut acc| {
            let _ = std::fs::remove_file(acc.dir.join(LINKED));
            acc.session.take()
        })
    };
    app.state::<AppState>().lock().wa.remove(id);
    if let Some(s) = session {
        tauri::async_runtime::spawn(async move {
            let _ = tokio::time::timeout(Duration::from_secs(15), s.logout()).await;
        });
    }
}

pub fn chats(app: &AppHandle, id: &str) -> Result<Vec<ChatView>, String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    let list = lock_store(&store).chats(now());
    Ok(list)
}

pub fn messages(
    app: &AppHandle,
    id: &str,
    chat: &str,
    before: Option<&str>,
) -> Result<Vec<Msg>, String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    let list = lock_store(&store).messages(chat, before, PAGE);
    Ok(list)
}

/// Conversa aberta no leitor (ou nenhuma).
pub fn set_open(app: &AppHandle, id: &str, chat: Option<String>) -> Result<(), String> {
    ensure_reader(app, id)?;
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    if let Some(acc) = lock_accounts(&w).get_mut(id) {
        acc.open_chat = chat.filter(|c| c.len() <= 128);
    }
    Ok(())
}

/// Zera as não lidas da conversa e manda o "lido" ao WhatsApp (R14).
pub async fn read(app: &AppHandle, id: &str, chat: &str) -> Result<(), String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    let ids = lock_store(&store).mark_read(chat);
    set_live(app, id, None, Some(unread_now(&store)));
    emit_chats(app, id);
    if !ids.is_empty() {
        if let Ok(s) = session_of(app, id) {
            let _ = tokio::time::timeout(Duration::from_secs(15), s.mark_read(chat, &ids)).await;
        }
    }
    Ok(())
}

/// Confere o texto: sem espaços nas pontas, não vazio, com teto.
fn clean_text(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(tr("Escreva uma mensagem.").into());
    }
    if text.len() > TEXT_MAX {
        return Err(tr("Mensagem longa demais.").into());
    }
    Ok(text.to_owned())
}

/// Envia texto para uma conversa conhecida (citando `quote`, se vier);
/// devolve a mensagem como ficou.
pub async fn send(
    app: &AppHandle,
    id: &str,
    chat: &str,
    text: &str,
    quote: Option<&str>,
) -> Result<Msg, String> {
    ensure_reader(app, id)?;
    let text = clean_text(text)?;
    let store = store_of(app, id)?;
    if !lock_store(&store).has_chat(chat) {
        return Err(tr("Conversa não encontrada.").into());
    }
    papeo_whatsapp::chat_jid(chat).map_err(|_| tr("Conversa não encontrada."))?;
    let quoted = quote_of(&store, chat, quote)?;
    let session = session_of(app, id)?;
    let before = epoch(app, id);
    let sent = tokio::time::timeout(
        SEND_TIMEOUT,
        session.send_text_quoted(chat, &text, quoted.as_ref().map(|q| &q.0)),
    )
    .await
    .map_err(|_| tr("O WhatsApp não confirmou o envio a tempo; confira antes de mandar de novo."))?
    .map_err(|e| trf("Não deu para enviar: {erro}", &[("erro", &e)]))?;
    let msg = Msg {
        id: sent,
        from_me: true,
        ts: now(),
        text,
        quote: quoted.map(|q| q.1),
        ..Msg::default()
    };
    keep_sent(app, id, &store, chat, &msg, before);
    Ok(msg.for_ui())
}

/// Guarda a mensagem enviada, se a conta continua a mesma de antes do envio
/// (desvincular ou "Esqueci o PIN" no meio não traz a conversa de volta).
fn keep_sent(
    app: &AppHandle,
    id: &str,
    store: &Mutex<Store>,
    chat: &str,
    msg: &Msg,
    before: (Option<u64>, u64),
) -> bool {
    if epoch(app, id) != before {
        return false;
    }
    lock_store(store).push_sent(chat, msg.clone());
    set_live(app, id, None, Some(unread_now(store)));
    emit_chats(app, id);
    true
}

/// A mensagem citada guardada: o que a sessão precisa e o que fica na
/// mensagem enviada.
fn quote_of(
    store: &Mutex<Store>,
    chat: &str,
    quote: Option<&str>,
) -> Result<Option<(QuoteRef, Quote)>, String> {
    let Some(qid) = quote.filter(|q| !q.is_empty()) else {
        return Ok(None);
    };
    let m = lock_store(store)
        .find(chat, qid)
        .filter(|m| !m.revoked)
        .ok_or(tr("Mensagem não encontrada."))?;
    let sender = if m.from_me {
        String::new()
    } else if m.sender.is_empty() {
        chat.to_owned()
    } else {
        m.sender.clone()
    };
    let message = m.media.as_deref().and_then(|b| B64.decode(b).ok());
    Ok(Some((
        QuoteRef {
            id: m.id.clone(),
            sender: sender.clone(),
            message,
            text: m.text.clone(),
        },
        Quote {
            id: m.id,
            sender: (!sender.is_empty()).then_some(sender),
            text: m.text.chars().take(200).collect(),
            kind: m.kind,
        },
    )))
}

/// O que fazer com a mídia de uma mensagem (R19).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaMode {
    /// Abre na visualização do Papeo; sem visualização, salva em Downloads.
    View,
    /// Salva em Downloads.
    Save,
    /// Devolve `data:` para tocar ou mostrar no leitor (áudio, figurinha).
    Data,
}

/// Tipo de conteúdo seguro para a tela, pelo tipo da mensagem.
fn safe_mime(kind: Kind, mime: Option<&str>) -> &'static str {
    let mime = mime
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    match (kind, mime.as_str()) {
        (Kind::Image | Kind::Sticker, "image/png") => "image/png",
        (Kind::Image | Kind::Sticker, "image/webp") => "image/webp",
        (Kind::Image | Kind::Sticker, "image/gif") => "image/gif",
        (Kind::Sticker, _) => "image/webp",
        (Kind::Image, _) => "image/jpeg",
        (Kind::Voice | Kind::Audio, "audio/mpeg") => "audio/mpeg",
        (Kind::Voice | Kind::Audio, "audio/mp4" | "audio/aac" | "audio/x-m4a") => "audio/mp4",
        (Kind::Voice | Kind::Audio, _) => "audio/ogg",
        (Kind::Video, _) => "video/mp4",
        (Kind::Document, "application/pdf") => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// Nome para salvar: o do documento ou `WhatsApp <data>.<ext>`.
fn media_file_name(m: &Msg) -> String {
    if let Some(name) = m.file_name.as_deref().filter(|n| !n.trim().is_empty()) {
        return name.to_owned();
    }
    let raw = m.mime.as_deref().unwrap_or_default().to_ascii_lowercase();
    let ext = match safe_mime(m.kind, Some(&raw)) {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/jpeg" => "jpg",
        "audio/mpeg" => "mp3",
        "audio/mp4" => "m4a",
        "audio/ogg" => "ogg",
        "video/mp4" => "mp4",
        "application/pdf" => "pdf",
        _ => "bin",
    };
    let stamp = utc_stamp(m.ts);
    format!("WhatsApp {stamp}.{ext}")
}

/// `aaaa-mm-dd hh.mm.ss` (UTC) de segundos Unix, sem dependência nova.
fn utc_stamp(ts: i64) -> String {
    let secs = ts.max(0);
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Algoritmo de Howard Hinnant (dias desde 1970 → data civil).
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}.{:02}.{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Baixa a mídia de uma mensagem guardada (R19): abre, salva em Downloads
/// (devolve o caminho) ou devolve `data:` para a tela.
pub async fn media(
    app: &AppHandle,
    id: &str,
    chat: &str,
    msg_id: &str,
    mode: MediaMode,
) -> Result<String, String> {
    ensure_reader(app, id)?;
    let wipes = crate::lock::wipes();
    let store = store_of(app, id)?;
    let m = lock_store(&store)
        .find(chat, msg_id)
        .ok_or(tr("Mensagem não encontrada."))?;
    let raw = m
        .media
        .as_deref()
        .and_then(|b| B64.decode(b).ok())
        .ok_or(tr("Esta mensagem não tem arquivo para baixar."))?;
    let max = if mode == MediaMode::Data {
        if !matches!(
            m.kind,
            Kind::Voice | Kind::Audio | Kind::Sticker | Kind::Image
        ) {
            return Err(tr("Esta mensagem não tem arquivo para baixar.").into());
        }
        DATA_MAX
    } else {
        MEDIA_MAX
    };
    if m.size.is_some_and(|n| n > max) {
        return Err(tr("Arquivo grande demais para abrir pelo Papeo.").into());
    }
    let dir = dir_of(app, id)?;
    let before = epoch(app, id);
    // Já baixada antes (R39): sem rede.
    let cached = {
        let (dir, chat, msg_id) = (dir.clone(), chat.to_owned(), msg_id.to_owned());
        tauri::async_runtime::spawn_blocking(move || {
            papeo_whatsapp::cache::get(&dir, &chat, &msg_id)
        })
        .await
        .ok()
        .flatten()
        .filter(|b| b.len() as u64 <= max)
    };
    let bytes = match cached {
        Some(bytes) => bytes,
        None => {
            let session = session_of(app, id)?;
            let target = MediaTarget {
                chat,
                id: msg_id,
                sender: &m.sender,
                from_me: m.from_me,
                raw: &raw,
            };
            let got = tokio::time::timeout(MEDIA_TIMEOUT, session.download(&target, max))
                .await
                .map_err(|_| tr("O WhatsApp demorou demais para entregar o arquivo."))?
                .map_err(|e| trf("Não deu para baixar o arquivo: {erro}", &[("erro", &e)]))?;
            // Desvinculou, esqueceu o PIN ou a conta mudou durante o
            // download: nada vai para o disco da conta.
            if epoch(app, id) == before {
                if let Some(updated) = &got.updated {
                    lock_store(&store).set_media(chat, msg_id, updated);
                }
                if got.bytes.len() as u64 <= CACHE_FILE_MAX {
                    let (chat, msg_id, bytes) =
                        (chat.to_owned(), msg_id.to_owned(), got.bytes.clone());
                    let _ = tauri::async_runtime::spawn_blocking(move || {
                        papeo_whatsapp::cache::put(&dir, &chat, &msg_id, &bytes, CACHE_MAX)
                    })
                    .await;
                }
            }
            got.bytes
        }
    };
    // Bloqueou, esqueceu o PIN ou a conta saiu do leitor durante o download.
    if crate::lock::wipes() != wipes || ensure_reader(app, id).is_err() {
        return Err(tr("A conta mudou durante o download. Tente de novo.").into());
    }
    if mode == MediaMode::Data {
        let mime = safe_mime(m.kind, m.mime.as_deref());
        return Ok(format!("data:{mime};base64,{}", B64.encode(&bytes)));
    }
    let name = media_file_name(&m);
    let app = app.clone();
    let id = id.to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        if mode == MediaMode::View && crate::attachment::show_bytes(&app, &id, &name, &bytes)? {
            return Ok(String::new());
        }
        let dir = crate::downloads::downloads_dir(&app);
        let reserved = crate::downloads::reserved(&app);
        let path = crate::mailbox::write_new(&dir, &name, &bytes, &reserved)?;
        Ok(path.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Tipo do arquivo enviado pela extensão; `true` = vai como foto.
fn outgoing_kind(name: &str) -> (&'static str, bool) {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" => ("image/jpeg", true),
        "png" => ("image/png", true),
        "webp" => ("image/webp", true),
        "pdf" => ("application/pdf", false),
        "txt" => ("text/plain", false),
        "csv" => ("text/csv", false),
        "zip" => ("application/zip", false),
        "docx" => (
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            false,
        ),
        "xlsx" => (
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            false,
        ),
        "pptx" => (
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            false,
        ),
        "mp3" => ("audio/mpeg", false),
        "mp4" => ("video/mp4", false),
        "gif" => ("image/gif", false),
        _ => ("application/octet-stream", false),
    }
}

/// Envia um arquivo do computador para a conversa (R20): foto (com
/// legenda) ou documento, até 100 MB.
pub async fn upload(
    app: &AppHandle,
    id: &str,
    chat: &str,
    path: &str,
    caption: Option<&str>,
    quote: Option<&str>,
) -> Result<Msg, String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    if !lock_store(&store).has_chat(chat) {
        return Err(tr("Conversa não encontrada.").into());
    }
    papeo_whatsapp::chat_jid(chat).map_err(|_| tr("Conversa não encontrada."))?;
    let caption = match caption.map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) => clean_text(c)?,
        None => String::new(),
    };
    let path = PathBuf::from(path);
    let meta = tokio::fs::metadata(&path)
        .await
        .map_err(|_| tr("Arquivo não encontrado."))?;
    if !meta.is_file() {
        return Err(tr("Arquivo não encontrado.").into());
    }
    if meta.len() > MEDIA_MAX {
        return Err(tr("Arquivo grande demais (o limite é 100 MB).").into());
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .ok_or(tr("Arquivo não encontrado."))?;
    let (mime, photo) = outgoing_kind(&name);
    let quoted = quote_of(&store, chat, quote)?;
    let session = session_of(app, id)?;
    // O arquivo pode crescer depois do `metadata`: lê no máximo o teto.
    let mut bytes = Vec::new();
    {
        use tokio::io::AsyncReadExt;
        let file = tokio::fs::File::open(&path)
            .await
            .map_err(|e| trf("Não deu para ler o arquivo: {erro}", &[("erro", &e)]))?;
        file.take(MEDIA_MAX + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|e| trf("Não deu para ler o arquivo: {erro}", &[("erro", &e)]))?;
    }
    if bytes.len() as u64 > MEDIA_MAX {
        return Err(tr("Arquivo grande demais (o limite é 100 MB).").into());
    }
    let size = bytes.len() as u64;
    let before = epoch(app, id);
    let file = Outgoing {
        bytes,
        file_name: name.clone(),
        mime: mime.to_owned(),
        caption: caption.clone(),
        photo,
    };
    let sent = tokio::time::timeout(
        MEDIA_TIMEOUT,
        session.send_file(chat, file, quoted.as_ref().map(|q| &q.0)),
    )
    .await
    .map_err(|_| tr("O WhatsApp não confirmou o envio a tempo; confira antes de mandar de novo."))?
    .map_err(|e| trf("Não deu para enviar: {erro}", &[("erro", &e)]))?;
    let msg = Msg {
        id: sent.id,
        from_me: true,
        ts: now(),
        kind: if photo { Kind::Image } else { Kind::Document },
        text: caption,
        file_name: (!photo).then_some(name),
        mime: Some(mime.to_owned()),
        size: Some(size),
        quote: quoted.map(|q| q.1),
        media: Some(B64.encode(&sent.message)),
        ..Msg::default()
    };
    keep_sent(app, id, &store, chat, &msg, before);
    Ok(msg.for_ui())
}

/// Emoji aceito como reação: vazio (tira) ou poucos caracteres, sem letras,
/// números, espaços nem controles.
fn valid_emoji(emoji: &str) -> bool {
    emoji.is_empty()
        || (emoji.chars().count() <= 10
            && !emoji
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || c.is_ascii_alphanumeric()))
}

/// Reage a uma mensagem (R21); `emoji` vazio tira a reação.
pub async fn react(
    app: &AppHandle,
    id: &str,
    chat: &str,
    msg_id: &str,
    emoji: &str,
) -> Result<Msg, String> {
    ensure_reader(app, id)?;
    if !valid_emoji(emoji) {
        return Err(tr("Reação inválida.").into());
    }
    let store = store_of(app, id)?;
    let m = lock_store(&store)
        .find(chat, msg_id)
        .filter(|m| !m.revoked)
        .ok_or(tr("Mensagem não encontrada."))?;
    let session = session_of(app, id)?;
    let before = epoch(app, id);
    tokio::time::timeout(
        SEND_TIMEOUT,
        session.react(chat, &m.id, &m.sender, m.from_me, emoji),
    )
    .await
    .map_err(|_| tr("O WhatsApp não confirmou a reação a tempo."))?
    .map_err(|e| trf("Não deu para reagir: {erro}", &[("erro", &e)]))?;
    if epoch(app, id) != before {
        return Err(tr("A conta mudou durante o envio.").into());
    }
    let msg = lock_store(&store)
        .set_my_reaction(chat, msg_id, emoji)
        .ok_or(tr("Mensagem não encontrada."))?
        .for_ui();
    // Bloqueou enquanto esperava: nada de conteúdo para a tela (R18).
    ensure_reader(app, id)?;
    emit_ui(
        app,
        id,
        MESSAGE_EVENT,
        &serde_json::json!({ "id": id, "chat": chat, "msg": msg }),
    );
    Ok(msg)
}

/// Busca os nomes dos grupos (R22) em segundo plano: ao conectar (`force`)
/// ou quando chega mensagem de grupo sem nome (no máximo a cada 5 min).
fn refresh_groups(app: &AppHandle, id: &str, force: bool) {
    let Some(w) = registry(app) else {
        return;
    };
    let (store, generation) = {
        let mut accounts = lock_accounts(&w);
        let Some(acc) = accounts.get_mut(id) else {
            return;
        };
        if !force && acc.groups_at.is_some_and(|t| t.elapsed() < GROUPS_EVERY) {
            return;
        }
        acc.groups_at = Some(Instant::now());
        (acc.store.clone(), acc.generation)
    };
    let app = app.clone();
    let id = id.to_owned();
    tauri::async_runtime::spawn(async move {
        // A sessão entra no registro logo depois do "conectado".
        let mut session = None;
        for _ in 0..10 {
            if !current(&app, &id, generation) {
                return;
            }
            if let Ok(s) = session_of(&app, &id) {
                session = Some(s);
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let Some(session) = session else {
            return;
        };
        let Ok(Ok(names)) =
            tokio::time::timeout(Duration::from_secs(30), session.group_names()).await
        else {
            return;
        };
        if !current(&app, &id, generation) {
            return;
        }
        let changed = {
            let mut s = lock_store(&store);
            names.iter().fold(false, |changed, (jid, name)| {
                s.set_chat_name(jid, name) || changed
            })
        };
        if changed {
            emit_chats(&app, &id);
        }
    });
}

/// Tipo de imagem pelos primeiros bytes (só os que a tela mostra).
fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG") {
        Some("image/png")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Foto de perfil da conversa como `data:` (R24), ou nada; cache só na
/// memória da conta.
pub async fn avatar(app: &AppHandle, id: &str, chat: &str) -> Result<Option<String>, String> {
    ensure_reader(app, id)?;
    papeo_whatsapp::chat_jid(chat).map_err(|_| tr("Conversa não encontrada."))?;
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    let generation = {
        let accounts = lock_accounts(&w);
        let acc = accounts.get(id).ok_or(tr("Conta não encontrada."))?;
        if let Some((data, at)) = acc.avatars.get(chat) {
            if data.is_some() || at.elapsed() < AVATAR_RETRY {
                return Ok(data.clone());
            }
        }
        acc.generation
    };
    // Sem conexão: sem foto agora (a tela pede de novo depois).
    let Ok(session) = session_of(app, id) else {
        return Ok(None);
    };
    let data = match tokio::time::timeout(Duration::from_secs(30), session.picture(chat)).await {
        Ok(Ok(Some(bytes))) => {
            image_mime(&bytes).map(|mime| format!("data:{mime};base64,{}", B64.encode(&bytes)))
        }
        Ok(Ok(None)) => None,
        // Falha passageira: não guarda.
        _ => return Ok(None),
    };
    let mut accounts = lock_accounts(&w);
    if let Some(acc) = accounts.get_mut(id).filter(|a| a.generation == generation) {
        let size = data.as_ref().map_or(0, String::len);
        if acc.avatar_bytes + size > AVATARS_MAX {
            acc.avatars.clear();
            acc.avatar_bytes = 0;
        }
        acc.avatar_bytes += size;
        if let Some((old, _)) = acc
            .avatars
            .insert(chat.to_owned(), (data.clone(), Instant::now()))
        {
            acc.avatar_bytes = acc
                .avatar_bytes
                .saturating_sub(old.as_ref().map_or(0, String::len));
        }
    }
    Ok(data)
}

/// Por que a resposta rápida não saiu (spec 52, R15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickFail {
    /// Sem conexão (ou sem vínculo): nada foi enviado.
    Down,
    /// Conversa desconhecida ou texto recusado.
    Refused,
    /// Sem resposta no prazo: pode ter saído.
    Unsure,
}

/// Resposta rápida pela conexão nativa, sem citação; a conversa fica lida.
pub async fn quick_reply(
    app: &AppHandle,
    id: &str,
    chat: &str,
    text: &str,
) -> Result<(), QuickFail> {
    let store = store_of(app, id).map_err(|_| QuickFail::Down)?;
    if !lock_store(&store).has_chat(chat) {
        return Err(QuickFail::Refused);
    }
    papeo_whatsapp::chat_jid(chat).map_err(|_| QuickFail::Refused)?;
    let session = session_of(app, id).map_err(|_| QuickFail::Down)?;
    let before = epoch(app, id);
    let sent = match tokio::time::timeout(SEND_TIMEOUT, session.send_text(chat, text)).await {
        Err(_) => return Err(QuickFail::Unsure),
        Ok(Err(_)) => return Err(QuickFail::Unsure),
        Ok(Ok(id)) => id,
    };
    let msg = Msg {
        id: sent,
        from_me: true,
        ts: now(),
        text: text.to_owned(),
        ..Msg::default()
    };
    if epoch(app, id) != before {
        return Ok(());
    }
    // As recebidas por ler antes de a enviada entrar (o "lido" para nela).
    let ids = lock_store(&store).mark_read(chat);
    keep_sent(app, id, &store, chat, &msg, before);
    if !ids.is_empty() {
        let _ = tokio::time::timeout(Duration::from_secs(15), session.mark_read(chat, &ids)).await;
    }
    Ok(())
}

/// Clique num aviso ou numa recente (`wa:<jid>`): abre a conversa no leitor.
pub fn reveal(app: &AppHandle, id: &str, chat: &str) {
    emit_ui(
        app,
        id,
        REVEAL_EVENT,
        &serde_json::json!({ "id": id, "chat": chat }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_helpers() {
        assert_eq!(utc_stamp(0), "1970-01-01 00.00.00");
        assert_eq!(utc_stamp(1_765_195_200), "2025-12-08 12.00.00");
        assert_eq!(
            safe_mime(Kind::Sticker, Some("image/svg+xml")),
            "image/webp"
        );
        assert_eq!(safe_mime(Kind::Image, Some("text/html")), "image/jpeg");
        assert_eq!(
            safe_mime(Kind::Voice, Some("audio/ogg; codecs=opus")),
            "audio/ogg"
        );
        assert_eq!(
            safe_mime(Kind::Document, Some("text/html")),
            "application/octet-stream"
        );
        assert_eq!(outgoing_kind("Foto.JPG"), ("image/jpeg", true));
        assert_eq!(outgoing_kind("contrato.pdf"), ("application/pdf", false));
        assert_eq!(
            outgoing_kind("sem-extensao"),
            ("application/octet-stream", false)
        );
        assert!(valid_emoji("👍") && valid_emoji("❤️") && valid_emoji(""));
        assert!(!valid_emoji("ok") && !valid_emoji("👍 ") && !valid_emoji("\u{7}"));
        assert_eq!(image_mime(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(image_mime(b"<svg"), None);
        let m = Msg {
            kind: Kind::Voice,
            ts: 0,
            mime: Some("audio/ogg; codecs=opus".into()),
            ..Msg::default()
        };
        assert_eq!(media_file_name(&m), "WhatsApp 1970-01-01 00.00.00.ogg");
    }

    #[test]
    fn summaries() {
        assert_eq!(summary(Kind::Text, "oi", None), "oi");
        assert_eq!(summary(Kind::Image, "", None), "📷 Foto");
        assert_eq!(summary(Kind::Image, "praia", None), "📷 Foto: praia");
        assert_eq!(summary(Kind::Document, "", Some("a.pdf")), "📄 a.pdf");
        assert_eq!(summary(Kind::Voice, "", None), "🎤 Mensagem de voz");
    }

    #[test]
    fn text_is_checked() {
        assert_eq!(clean_text("  oi \n").unwrap(), "oi");
        assert!(clean_text("   ").is_err());
        assert!(clean_text(&"x".repeat(TEXT_MAX + 1)).is_err());
    }
}
