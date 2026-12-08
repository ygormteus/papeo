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
use papeo_core::i18n::{tr, trf};
use papeo_whatsapp::store::Msg;
use papeo_whatsapp::{qr, Change, ChatView, Incoming, Kind, Options, Session, Store, WaEvent};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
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
}

#[derive(Default)]
pub struct Whatsapps {
    accounts: Mutex<HashMap<String, Account>>,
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
                    stopped.push(s);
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
    for s in stopped {
        tauri::async_runtime::spawn(async move { s.stop().await });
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
    let (dir, store, old, linked) = {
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
        )
    };
    if let Some(old) = old {
        tauri::async_runtime::spawn(async move { old.stop().await });
    }
    if !linked {
        // Chaves de uma tentativa anterior que não terminou.
        remove_keys(&dir);
    }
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
                    s.stop().await;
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
                if last_flush.elapsed() > Duration::from_secs(2) {
                    flush(store);
                    last_flush = Instant::now();
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                flush(store);
                last_flush = Instant::now();
                if !current(app, id, generation) {
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    flush(store);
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
            l.qr = qr::svg(&code);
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
    }
}

/// Encerra a sessão desta geração sem pedir nada ao WhatsApp. `wipe`:
/// apaga também as chaves e as conversas (desvinculada pelo celular).
fn stop_quiet(app: &AppHandle, id: &str, generation: u64, wipe: bool) {
    let Some(w) = registry(app) else {
        return;
    };
    let (session, dir, store) = {
        let mut accounts = lock_accounts(&w);
        let Some(acc) = accounts.get_mut(id).filter(|a| a.generation == generation) else {
            return;
        };
        acc.open_chat = None;
        (acc.session.take(), acc.dir.clone(), acc.store.clone())
    };
    if wipe {
        let _ = std::fs::remove_file(dir.join(LINKED));
        *lock_store(&store) = Store::empty(&dir);
    }
    tauri::async_runtime::spawn(async move {
        if let Some(s) = session {
            s.stop().await;
        }
        if wipe {
            wipe_dir(&dir);
        } else if !is_linked(&dir) {
            remove_keys(&dir);
        }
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
    if seen {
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
    let (session, dir, link) = {
        let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
        let mut accounts = lock_accounts(&w);
        let acc = accounts.get_mut(id).ok_or(tr("Conta não encontrada."))?;
        acc.generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        acc.open_chat = None;
        let _ = std::fs::remove_file(acc.dir.join(LINKED));
        *lock_store(&acc.store) = Store::empty(&acc.dir);
        acc.link = LinkState::default();
        (acc.session.take(), acc.dir.clone(), acc.link.clone())
    };
    emit_link(app, id, &link);
    set_live(app, id, Some(MailStatus::NoPassword), Some(0));
    emit_chats(app, id);
    if let Some(s) = session {
        let _ = tokio::time::timeout(Duration::from_secs(15), s.logout()).await;
    }
    let wipe = dir.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || wipe_dir(&wipe)).await;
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

/// Envia texto para uma conversa conhecida; devolve a mensagem como ficou.
pub async fn send(app: &AppHandle, id: &str, chat: &str, text: &str) -> Result<Msg, String> {
    ensure_reader(app, id)?;
    let text = clean_text(text)?;
    let store = store_of(app, id)?;
    if !lock_store(&store).has_chat(chat) {
        return Err(tr("Conversa não encontrada.").into());
    }
    papeo_whatsapp::chat_jid(chat).map_err(|_| tr("Conversa não encontrada."))?;
    let session = session_of(app, id)?;
    let sent = tokio::time::timeout(SEND_TIMEOUT, session.send_text(chat, &text))
        .await
        .map_err(|_| {
            tr("O WhatsApp não confirmou o envio a tempo; confira antes de mandar de novo.")
        })?
        .map_err(|e| trf("Não deu para enviar: {erro}", &[("erro", &e)]))?;
    let msg = Msg {
        id: sent,
        from_me: true,
        ts: now(),
        text,
        ..Msg::default()
    };
    lock_store(&store).push_sent(chat, msg.clone());
    set_live(app, id, None, Some(unread_now(&store)));
    emit_chats(app, id);
    Ok(msg.for_ui())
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
    let session = session_of(app, id).map_err(|_| QuickFail::Down)?;
    let sent = match tokio::time::timeout(SEND_TIMEOUT, session.send_text(chat, text)).await {
        Err(_) => return Err(QuickFail::Unsure),
        Ok(Err(_)) => return Err(QuickFail::Unsure),
        Ok(Ok(id)) => id,
    };
    let ids = {
        let mut s = lock_store(&store);
        s.push_sent(
            chat,
            Msg {
                id: sent,
                from_me: true,
                ts: now(),
                text: text.to_owned(),
                ..Msg::default()
            },
        );
        s.mark_read(chat)
    };
    set_live(app, id, None, Some(unread_now(&store)));
    emit_chats(app, id);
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
