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
use papeo_whatsapp::store::{
    link::{Binding, Resume},
    Found, Mention, Msg,
};
use papeo_whatsapp::{
    qr, Activity, Change, ChatOp, ChatSetting, ChatView, GroupPreview, GroupSettings, Incoming,
    Kind, LabelError, LabelView, MemberOp, MsgKey, Options, Parsed, Poll, Quote, Session, Store,
    WaEvent, LABEL_AUDIO_MAX,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

mod calls;
mod social;
pub use calls::*;
pub use social::*;

/// Situação da vinculação e da conexão (`{ id, link }`).
pub const STATE_EVENT: &str = "papeo://wa-state";
/// A lista de conversas mudou (`{ id }`; a tela pede `wa_chats`).
pub const CHATS_EVENT: &str = "papeo://wa-chats";
/// Mensagem nova ou alterada (`{ id, chat, msg }`), só desbloqueado.
pub const MESSAGE_EVENT: &str = "papeo://wa-message";
/// Mensagens antigas pedidas ao celular chegaram (`{ id, chat, added,
/// received, noMore }`, spec 54): `received` conta o lote todo, `added` só
/// as novas. Só desbloqueado e nunca de conversa trancada com "Trancadas"
/// fechada.
pub const OLDER_EVENT: &str = "papeo://wa-older";
/// Quantas mensagens antigas pedir ao celular por vez (spec 54, R1).
const OLDER_PAGE: i32 = 50;
/// Clique num aviso: abre a conversa no leitor (`{ id, chat }`).
pub const REVEAL_EVENT: &str = "papeo://wa-reveal";
/// Mensagem apagada só aqui (`{ id, chat, msg }`, R33).
pub const REMOVED_EVENT: &str = "papeo://wa-removed";
/// As etiquetas da conta mudaram (spec 57): a tela pede a lista de novo.
pub const LABELS_EVENT: &str = "papeo://wa-labels";
/// Conversa limpa (`{ id, chat }`, R31): a tela recarrega as mensagens.
pub const CLEARED_EVENT: &str = "papeo://wa-cleared";
/// Digitando, gravando, online e visto por último (R42).
pub const PRESENCE_EVENT: &str = "papeo://wa-presence";
/// Grupo mudou (R59): a tela recarrega os dados abertos.
pub const GROUP_EVENT: &str = "papeo://wa-group";
/// Prefixo do `open` dos avisos (vira o JID da conversa).
pub const OPEN_PREFIX: &str = "wa:";
/// Pasta do leitor dentro da pasta da sessão da conta.
const DIR: &str = "papeo-whatsapp";
/// Marca de conta vinculada (as chaves em `wa.db` valem).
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
/// "Trancadas" aberta por no máximo 10 min (R28).
const LOCKED_OPEN: Duration = Duration::from_secs(10 * 60);
/// Fixadas no máximo (R27), como no WhatsApp.
const PINS_MAX: usize = 3;
/// Editar até 15 min e apagar para todos até 2 dias depois (R32, R33).
const EDIT_WINDOW: i64 = 15 * 60;
const REVOKE_WINDOW: i64 = 2 * 24 * 60 * 60;
/// Encaminhar para até 5 conversas de uma vez (R34), como no WhatsApp.
const FORWARD_MAX: usize = 5;
/// "Lembrar depois" até um ano à frente (R37).
const REMIND_MAX: i64 = 366 * 24 * 60 * 60;
/// Menções numa mensagem (R43).
const MENTIONS_MAX: usize = 64;
/// Resultados da busca (R46).
const SEARCH_MAX: usize = 50;
/// Enquete criada daqui (R51).
const POLL_QUESTION_MAX: usize = 255;
const POLL_OPTION_MAX: usize = 100;
const POLL_OPTIONS_MAX: usize = 12;
/// Perfil (R53) e grupo (R54, R55), como no WhatsApp.
const PUSH_NAME_MAX: usize = 25;
const ABOUT_MAX: usize = 139;
const SUBJECT_MAX: usize = 100;
const DESCRIPTION_MAX: usize = 2048;
/// Participantes por pedido (R54, R56).
const MEMBERS_MAX: usize = 256;
/// Foto de perfil ou de grupo (JPEG já recortado na tela).
const PHOTO_MAX: usize = 1024 * 1024;
/// Espera de digitando, presença e dados da conversa.
const LIGHT_TIMEOUT: Duration = Duration::from_secs(15);
/// Tipo da mensagem de voz enviada (R48).
const VOICE_MIME: &str = "audio/ogg; codecs=opus";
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
    /// A execução anterior não encerrou normalmente. O histórico não foi aberto.
    Interrupted,
    /// Não é seguro abrir ou substituir o histórico. Só ações de recuperação.
    Unavailable,
    /// A pessoa pediu a confirmação do vínculo existente com o WhatsApp.
    Verifying,
    Connecting,
    Connected,
    /// Sem conexão; a biblioteca tenta de novo sozinha.
    Offline,
}

impl Phase {
    fn readable(self) -> bool {
        matches!(self, Self::Connecting | Self::Connected | Self::Offline)
    }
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
    /// Houve erro ao gravar. Os dados pendentes ficam em memória.
    pub storage_error: bool,
    /// Falha ao abrir a sessão.
    pub error: Option<String>,
}

struct Account {
    session_key: String,
    binding: Binding,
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
    /// "Trancadas" aberta até (R28); fecha ao bloquear o app.
    locked_open: Option<Instant>,
    /// Conversas novas pelo número (R38) ainda sem mensagem.
    fresh: std::collections::HashSet<String>,
    /// Anunciada como disponível (conversa aberta e à vista, R2 e R42).
    active: bool,
    /// Sobe a cada mudança de `active`: a falha de um anúncio antigo não
    /// desfaz um pedido mais novo.
    active_seq: u64,
    /// Grupos cujo tamanho já foi pedido nesta sessão (R52); `true` com a
    /// consulta em voo.
    sized: HashMap<String, bool>,
    /// Canal aberto na tela (R63) e a vez da escuta ao vivo.
    watch: Option<String>,
    watch_seq: u64,
    /// Opções das enquetes vistas nos canais, por canal e `server_id` (R63).
    channel_polls: HashMap<(String, u64), Vec<String>>,
    /// Endereço da foto de cada canal (R63).
    channel_pics: HashMap<String, String>,
    /// A agenda já foi pedida ao celular nesta sessão (R61).
    contacts_asked: bool,
}

#[derive(Default)]
pub struct Whatsapps {
    accounts: Mutex<HashMap<String, Account>>,
    /// Uma operação por vez na pasta de cada conta: parar, apagar e começar
    /// uma sessão nova esperam a anterior (desvincular e vincular de novo
    /// logo em seguida não apaga a vinculação nova).
    dirs: Mutex<HashMap<PathBuf, Arc<DirGate>>>,
    /// A chamada em curso (spec 53; uma por vez no app).
    call: CallSlot,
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

/// Para a sessão sem esperar para sempre (a pasta fica presa enquanto isso);
/// a chamada em curso desliga antes.
async fn stop_session(s: &Session) {
    let _ = tokio::time::timeout(Duration::from_secs(5), s.call_end()).await;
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

/// Avisa a tela se as etiquetas mudaram (spec 57). Só o id da conta vai no
/// aviso: a lista é pedida de novo e passa pelo filtro das trancadas.
fn emit_labels(app: &AppHandle, id: &str, store: &Mutex<Store>) {
    if lock_store(store).take_labels_changed() {
        emit_ui(app, id, LABELS_EVENT, &serde_json::json!({ "id": id }));
    }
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
        .filter(|a| a.link.phase.readable())
        .map(|a| a.store.clone())
        .ok_or_else(|| tr("Conta não encontrada.").into())
}

// Mesmo com Trancadas abertas no leitor, a central nunca exibe essas conversas.
pub fn public_chat(app: &AppHandle, id: &str, chat: &str) -> bool {
    store_of(app, id).is_ok_and(|store| {
        let s = lock_store(&store);
        let key = s.resolve(chat);
        s.has_chat(&key) && !s.is_locked(&key)
    })
}

/// Pasta do leitor da conta.
fn dir_of(app: &AppHandle, id: &str) -> Result<PathBuf, String> {
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    let accounts = lock_accounts(&w);
    accounts
        .get(id)
        .filter(|a| a.link.phase.readable())
        .map(|a| a.binding.dir().to_path_buf())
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
    let mut gone = Vec::new();
    let mut start = Vec::new();
    let mut statuses = Vec::new();
    {
        let mut accounts = lock_accounts(&w);
        accounts.retain(|id, acc| {
            let keep = wanted.get(id).is_some_and(|s| *s == acc.session_key);
            if !keep {
                gone.push(id.clone());
                if let Some(s) = acc.session.take() {
                    stopped.push((s, Cleanup::new(dir_gate(&w, acc.binding.dir()))));
                }
                finish_session(acc);
            }
            keep
        });
        for (id, session) in &wanted {
            if accounts.contains_key(id) {
                continue;
            }
            let dir = data_dir(app, session);
            let control = state
                .store_path
                .with_file_name("whatsapp-links")
                .join(session);
            let binding = Binding::new(dir.clone(), control);
            let (phase, store, error) = match binding.open() {
                Ok(Resume::Ready(store)) => (Phase::Connecting, *store, None),
                Ok(Resume::Interrupted) => (Phase::Interrupted, Store::empty(&dir), None),
                Ok(Resume::Fresh) => (Phase::Unlinked, Store::empty(&dir), None),
                Ok(Resume::CleanupRequired) => (
                    Phase::Unavailable,
                    Store::empty(&dir),
                    Some(cleanup_error()),
                ),
                // Não abra o histórico nem aceite um QR sobre uma pasta
                // incerta. O registro vazio permite repetir Desvincular.
                Err(_) => (Phase::Unavailable, Store::empty(&dir), Some(index_error())),
            };
            let linked = phase.readable();
            let unread = store.unread_total(now());
            accounts.insert(
                id.clone(),
                Account {
                    session_key: session.clone(),
                    binding,
                    store: Arc::new(Mutex::new(store)),
                    session: None,
                    generation: 0,
                    link: LinkState {
                        phase,
                        error: error.clone(),
                        ..LinkState::default()
                    },
                    open_chat: None,
                    groups_at: None,
                    avatars: HashMap::new(),
                    avatar_bytes: 0,
                    locked_open: None,
                    fresh: Default::default(),
                    active: false,
                    active_seq: 0,
                    sized: Default::default(),
                    watch: None,
                    watch_seq: 0,
                    channel_polls: HashMap::new(),
                    channel_pics: HashMap::new(),
                    contacts_asked: false,
                },
            );
            statuses.push((
                id.clone(),
                if linked {
                    MailStatus::Connecting
                } else if let Some(detail) = error {
                    MailStatus::Offline { detail }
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
    // A chamada da conta que saiu acaba (os eventos dela não chegam mais).
    for id in &gone {
        calls::drop_call_of(app, &w, id);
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
        let _ = start_session(app, &id, None, Phase::Connecting);
    }
    publish(app);
}

/// Sob o lock do registro. A geração sai de circulação antes que outra
/// possa receber eventos ou assumir o mesmo diretório.
fn finish_session(account: &Account) {
    let mut store = lock_store(&account.store);
    if account.link.phase.readable() && store.flush().is_ok() {
        let _ = account.binding.finish();
    }
    store.retire();
}

/// Encerra todas as sessões e esquece as contas da memória (`sync`
/// recomeça). `logout`: desvincula também no WhatsApp (esquecer o PIN: os
/// dados das contas vão ser apagados).
pub fn stop_all(app: &AppHandle, logout: bool) {
    let Some(w) = registry(app) else {
        return;
    };
    let (ids, sessions): (Vec<String>, Vec<Arc<Session>>) = {
        let mut accounts = lock_accounts(&w);
        let ids = accounts.keys().cloned().collect();
        let sessions = accounts
            .drain()
            .filter_map(|(_, mut a)| {
                if logout {
                    let _ = a.binding.revoke();
                    lock_store(&a.store).retire();
                } else {
                    finish_session(&a);
                }
                a.session.take()
            })
            .collect();
        (ids, sessions)
    };
    for id in &ids {
        calls::drop_call_of(app, &w, id);
    }
    for s in sessions {
        tauri::async_runtime::spawn(async move {
            if logout {
                let _ = tokio::time::timeout(Duration::from_secs(5), s.call_end()).await;
                let _ = tokio::time::timeout(Duration::from_secs(15), s.logout()).await;
            } else {
                stop_session(&s).await;
            }
        });
    }
}

/// Grava as conversas de todas as contas (o app vai fechar).
pub fn flush_all(app: &AppHandle) {
    let Some(w) = registry(app) else {
        return;
    };
    for (_, account) in lock_accounts(&w).drain() {
        finish_session(&account);
    }
}

/// Começa (ou recomeça) a sessão: conecta com as chaves que existem ou, sem
/// elas, vincula (QR, ou o código para `phone`).
fn start_session(
    app: &AppHandle,
    id: &str,
    phone: Option<String>,
    request: Phase,
) -> Result<(), String> {
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let (binding, store, old, lock) = {
        let mut accounts = lock_accounts(&w);
        let acc = accounts.get_mut(id).ok_or(tr("Conta não encontrada."))?;
        match (request, acc.link.phase) {
            (Phase::Connecting, Phase::Connecting) if acc.generation == 0 => {}
            (Phase::Verifying, Phase::Interrupted) if phone.is_none() => {}
            (Phase::Linking, Phase::Unlinked | Phase::Linking) => {}
            (Phase::Linking, phase) if phase.readable() => {
                return Err(tr("Esta conta já está vinculada.").into());
            }
            _ => return Err(tr("Conta inválida.").into()),
        }
        acc.generation = generation;
        acc.link = LinkState {
            phase: request,
            ..LinkState::default()
        };
        emit_link(app, id, &acc.link);
        (
            acc.binding.clone(),
            acc.store.clone(),
            acc.session.take(),
            dir_gate(&w, acc.binding.dir()),
        )
    };
    let linked = request != Phase::Linking;
    // A sessão velha para (com a chamada dela): os eventos dela não chegam.
    if old.is_some() {
        calls::drop_call_of(app, &w, id);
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
        let dir = binding.dir().to_path_buf();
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
        if !linked {
            // A limpeza anterior pode ter sido interrompida. Só uma nova
            // vinculação explícita chega aqui com a conta sem vínculo.
            let clean = prepare_link(&app, &id, &binding).await;
            if !current(&app, &id, generation) {
                return;
            }
            if let Err(error) = clean {
                set_link(&app, &id, generation, |l| {
                    l.phase = Phase::Unlinked;
                    l.error = Some(error);
                });
                return;
            }
        } else if !matches!(binding.linked(), Ok(true)) {
            stop_quiet(&app, &id, generation, Stop::Failed);
            return;
        }
        let sink: papeo_whatsapp::Sink = Arc::new(move |e| {
            let _ = tx.send(e);
        });
        let opts = Options {
            dir: binding.dir().to_path_buf(),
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
                    if linked && matches!(binding.revoked(), Ok(true)) {
                        let _ = tokio::time::timeout(Duration::from_secs(15), s.logout()).await;
                    } else {
                        stop_session(&s).await;
                    }
                }
            }
            Err(err) => {
                // Sem vínculo, a tela volta ao "vincular" mostrando o erro.
                set_link(&app, &id, generation, |l| {
                    l.phase = if request == Phase::Verifying {
                        Phase::Interrupted
                    } else if linked {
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
    Ok(())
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

fn current_phase(app: &AppHandle, id: &str, generation: u64) -> Option<Phase> {
    let w = registry(app)?;
    let accounts = lock_accounts(&w);
    accounts
        .get(id)
        .filter(|a| a.generation == generation)
        .map(|a| a.link.phase)
}

/// Uma sessão em verificação usa somente as chaves que já existiam. Um
/// QR novo não pode associar o histórico antigo a outro número.
fn confirm_link(app: &AppHandle, id: &str, generation: u64, connected: bool) -> bool {
    let Some(w) = registry(app) else { return false };
    let link = {
        let mut accounts = lock_accounts(&w);
        let Some(acc) = accounts.get_mut(id).filter(|a| a.generation == generation) else {
            return false;
        };
        let result = match acc.link.phase {
            Phase::Verifying if connected => acc.binding.verified_store().map(|saved| {
                *lock_store(&acc.store) = saved;
            }),
            Phase::Linking => acc.binding.confirm(),
            Phase::Connected | Phase::Connecting | Phase::Offline
                if matches!(acc.binding.linked(), Ok(true)) =>
            {
                acc.binding.confirm()
            }
            _ => Err(std::io::ErrorKind::PermissionDenied.into()),
        };
        if result.is_err() {
            drop(accounts);
            stop_quiet(app, id, generation, Stop::Failed);
            return false;
        }
        let storage_error = acc.link.storage_error;
        acc.link = LinkState {
            phase: if connected {
                Phase::Connected
            } else {
                Phase::Connecting
            },
            storage_error,
            ..LinkState::default()
        };
        acc.link.clone()
    };
    emit_link(app, id, &link);
    true
}

/// Trata os eventos da sessão em ordem. Depois de uma falha, passa de 2 s
/// para até 60 s entre tentativas, mesmo com mensagens chegando sem parar.
fn run_events(
    app: &AppHandle,
    id: &str,
    generation: u64,
    store: &Mutex<Store>,
    dir: &Path,
    rx: Receiver<WaEvent>,
) {
    let mut last_flush = Instant::now();
    let mut interval = 2;
    let mut flush = |force: bool| {
        if !force && last_flush.elapsed() < Duration::from_secs(interval) {
            return;
        }
        last_flush = Instant::now();
        let failed = {
            // Mesma ordem de sync/unlink. A retirada da conta invalida o
            // guarda antes de apagar a pasta. Nenhum lock durante emit_link.
            let Some(w) = registry(app) else { return };
            let accounts = lock_accounts(&w);
            if !accounts.get(id).is_some_and(|a| {
                a.generation == generation
                    && a.link.phase.readable()
                    && std::ptr::eq(a.store.as_ref(), store)
            }) {
                return;
            }
            let mut s = lock_store(store);
            drop(accounts);
            s.is_dirty() && s.flush().is_err()
        };
        interval = if failed { (interval * 2).min(60) } else { 2 };
        set_link(app, id, generation, |link| link.storage_error = failed);
    };
    loop {
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(event) => {
                let Some(phase) = current_phase(app, id, generation) else {
                    return;
                };
                match &event {
                    WaEvent::Qr(_) | WaEvent::PairCode(_) | WaEvent::PairTimeout
                        if phase != Phase::Linking =>
                    {
                        stop_quiet(app, id, generation, Stop::Failed);
                        return;
                    }
                    WaEvent::Connected
                    | WaEvent::Paired { .. }
                    | WaEvent::LoggedOut
                    | WaEvent::PairTimeout
                    | WaEvent::Qr(_)
                    | WaEvent::PairCode(_) => {}
                    // Sem vínculo confirmado, nenhum dado de conta entra na
                    // memória, no disco, nas notificações ou na busca.
                    _ if !phase.readable() => continue,
                    _ => {}
                }
                handle(app, id, generation, store, dir, event);
                let Some(phase) = current_phase(app, id, generation) else {
                    return;
                };
                if phase.readable() {
                    emit_labels(app, id, store);
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                let Some(phase) = current_phase(app, id, generation) else {
                    return;
                };
                if !phase.readable() {
                    continue;
                }
                remind_due(app, id, store);
                expire_locked(app, id);
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
        flush(false);
    }
    flush(true);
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
        WaEvent::PairTimeout => stop_quiet(app, id, generation, Stop::Timeout),
        WaEvent::Paired { .. } => {
            if confirm_link(app, id, generation, false) {
                set_live(app, id, Some(MailStatus::Connecting), None);
            }
        }
        WaEvent::Connected => {
            if confirm_link(app, id, generation, true) {
                set_live(app, id, Some(MailStatus::Ok), Some(unread_now(store)));
                emit_chats(app, id);
                refresh_groups(app, id, true);
                reannounce(app, id);
            }
        }
        WaEvent::Disconnected => {
            lock_store(store).abort_contacts_sync();
            set_link(app, id, generation, |l| {
                if l.phase == Phase::Connected {
                    l.phase = Phase::Offline;
                }
            });
            if current(app, id, generation) {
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
        WaEvent::LoggedOut => stop_quiet(app, id, generation, Stop::Logout),
        WaEvent::Message(inc) => on_message(app, id, store, &inc),
        WaEvent::History(h) if h.on_demand => on_older(app, id, store, &h),
        WaEvent::History(h) => {
            lock_store(store).apply_history(&h);
            set_live(app, id, None, Some(unread_now(store)));
            emit_chats(app, id);
        }
        WaEvent::ReadElsewhere { chat } => {
            let changed = {
                let mut s = lock_store(store);
                let key = s.resolve(&chat);
                let before = s.chat(&key).map(|c| (c.unread, c.marked_unread));
                s.mark_read_local(&key);
                before.is_some_and(|(n, marked)| n > 0 || marked)
            };
            if changed {
                set_live(app, id, None, Some(unread_now(store)));
                emit_chats(app, id);
            }
        }
        WaEvent::MarkedRead { chat, read } => {
            let changed = {
                let mut s = lock_store(store);
                let key = s.resolve(&chat);
                s.set_marked_unread(&key, !read)
            };
            if changed {
                set_live(app, id, None, Some(unread_now(store)));
                emit_chats(app, id);
            }
        }
        WaEvent::Archived { chat, archived } => {
            let mut s = lock_store(store);
            let key = s.resolve(&chat);
            if s.set_archived(&key, archived) {
                drop(s);
                emit_chats(app, id);
            }
        }
        WaEvent::Pinned { chat, at } => {
            let mut s = lock_store(store);
            let key = s.resolve(&chat);
            if s.set_pinned(&key, at) {
                drop(s);
                emit_chats(app, id);
            }
        }
        WaEvent::Locked { chat, locked } => {
            let mut s = lock_store(store);
            let key = s.resolve(&chat);
            if s.set_locked(&key, locked) {
                drop(s);
                crate::communication::changed(app, id);
                emit_chats(app, id);
            }
        }
        WaEvent::ChatDeleted { chat } => {
            let removed = {
                let mut s = lock_store(store);
                let key = s.resolve(&chat);
                let ids = media_ids(&mut s, &key);
                s.delete_chat(&key).then_some((key, ids))
            };
            if let Some((key, ids)) = removed {
                drop_cached(dir, &key, &ids);
                crate::communication::changed(app, id);
                set_live(app, id, None, Some(unread_now(store)));
                emit_chats(app, id);
            }
        }
        WaEvent::ChatCleared { chat } => {
            let removed = {
                let mut s = lock_store(store);
                let key = s.resolve(&chat);
                let before = media_ids(&mut s, &key);
                s.clear_chat(&key).then(|| {
                    let left = media_ids(&mut s, &key);
                    let gone: Vec<String> =
                        before.into_iter().filter(|i| !left.contains(i)).collect();
                    (key, gone)
                })
            };
            if let Some((key, ids)) = removed {
                drop_cached(dir, &key, &ids);
                set_live(app, id, None, Some(unread_now(store)));
                emit_chats(app, id);
                emit_ui(
                    app,
                    id,
                    CLEARED_EVENT,
                    &serde_json::json!({ "id": id, "chat": key }),
                );
            }
        }
        WaEvent::DeletedForMe { chat, id: msg } => {
            let key = {
                let mut s = lock_store(store);
                let key = s.resolve(&chat);
                s.delete_message(&key, &msg).then_some(key)
            };
            if let Some(key) = key {
                drop_cached(dir, &key, std::slice::from_ref(&msg));
                emit_chats(app, id);
                emit_ui(
                    app,
                    id,
                    REMOVED_EVENT,
                    &serde_json::json!({ "id": id, "chat": key, "msg": msg }),
                );
            }
        }
        WaEvent::Starred {
            chat,
            id: msg,
            starred,
        } => {
            let changed = {
                let mut s = lock_store(store);
                let key = s.resolve(&chat);
                s.set_starred(&key, &msg, starred)
                    .map(|m| (key, m.for_ui()))
            };
            if let Some((key, m)) = changed {
                emit_message(app, id, store, &key, &m);
            }
        }
        WaEvent::KeepArchived(keep) => lock_store(store).set_keep_archived(keep),
        WaEvent::Receipt {
            chat,
            chat_alt,
            from,
            ids,
            status,
        } => {
            let key = lock_store(store).canonical(&chat, chat_alt.as_deref());
            let (changed, needs) = {
                let mut s = lock_store(store);
                let changed = s.set_status(&key, from.as_deref(), &ids, status);
                (changed, from.is_some() && s.needs_size(&key))
            };
            for m in changed {
                emit_message(app, id, store, &key, &m.for_ui());
            }
            if needs {
                fetch_size(app, id, &key);
            }
        }
        WaEvent::Group {
            chat,
            name,
            ephemeral,
            members,
        } => {
            let (known, listed) = {
                let mut s = lock_store(store);
                if s.has_chat(&chat) {
                    let named = name.as_deref().is_some_and(|n| s.set_chat_name(&chat, n));
                    let timed = ephemeral.is_some_and(|e| s.set_ephemeral(&chat, e));
                    if members {
                        s.forget_size(&chat);
                    }
                    (true, named || timed)
                } else {
                    (false, false)
                }
            };
            if known {
                // O próximo recibo pede o tamanho novo, uma vez (uma rajada
                // de entradas e saídas não vira uma rajada de consultas).
                if members {
                    release_size(app, id, &chat);
                }
                if listed {
                    emit_chats(app, id);
                }
                emit_group(app, id, store, &chat);
            }
        }
        WaEvent::Typing {
            chat,
            sender,
            state,
        } => {
            let (key, name) = {
                let mut s = lock_store(store);
                let key = s.canonical(&chat, None);
                let name = s.name_of(&sender);
                (key, name)
            };
            emit_presence(
                app,
                id,
                store,
                &key,
                serde_json::json!({ "typing": state, "sender": sender, "senderName": name }),
            );
        }
        WaEvent::Presence {
            jid,
            online,
            last_seen,
        } => {
            let key = lock_store(store).canonical(&jid, None);
            emit_presence(
                app,
                id,
                store,
                &key,
                serde_json::json!({ "online": online, "lastSeen": last_seen }),
            );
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
        WaEvent::Status(inc) => social::on_status(app, id, store, &inc),
        WaEvent::StatusViewed { ids, who, at } => {
            social::on_status_viewed(app, id, store, &ids, &who, at);
        }
        WaEvent::Contact { jid, contact, full } => {
            let mut s = lock_store(store);
            match contact {
                Some(c) => s.set_contact(&jid, c, full, now()),
                None => s.remove_contact(&jid),
            }
        }
        WaEvent::ChannelPost { channel, post } => {
            social::on_channel_post(app, id, &channel, *post);
        }
        WaEvent::ChannelCounts { channel, updates } => {
            social::on_channel_counts(app, id, &channel, updates);
        }
        WaEvent::CallRing(offer) => calls::on_ring(app, id, store, offer),
        WaEvent::CallGone { offer, outcome } => calls::on_gone(app, id, store, offer, outcome),
        WaEvent::CallState { id: call, state } => calls::on_state(app, id, store, &call, state),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    Cancel,
    Timeout,
    Failed,
    Logout,
}

/// Invalida a geração antes de parar a conexão. Uma falha de confirmação
/// preserva a pasta. Só a desvinculação autoriza apagar histórico.
fn stop_quiet(app: &AppHandle, id: &str, generation: u64, reason: Stop) {
    let Some(w) = registry(app) else { return };
    let wipe = reason == Stop::Logout;
    let (session, binding, cleanup, next, link) = {
        let mut accounts = lock_accounts(&w);
        let Some(acc) = accounts.get_mut(id).filter(|a| a.generation == generation) else {
            return;
        };
        if matches!(reason, Stop::Cancel | Stop::Timeout)
            && !matches!(acc.link.phase, Phase::Linking | Phase::Verifying)
        {
            return;
        }
        let interrupted = !wipe
            && (acc.link.phase != Phase::Linking || !matches!(acc.binding.linked(), Ok(false)));
        let cleanup = Cleanup::new(dir_gate(&w, acc.binding.dir()));
        let revoke_failed = wipe && acc.binding.revoke().is_err();
        acc.generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        acc.open_chat = None;
        acc.fresh.clear();
        acc.sized.clear();
        acc.watch = None;
        acc.watch_seq = acc.watch_seq.wrapping_add(1);
        acc.channel_polls.clear();
        acc.contacts_asked = false;
        acc.locked_open = None;
        acc.link = LinkState {
            logged_out: wipe,
            phase: if interrupted {
                Phase::Interrupted
            } else if wipe {
                Phase::Unavailable
            } else {
                Phase::Unlinked
            },
            expired: reason == Stop::Timeout,
            error: if revoke_failed {
                Some(cleanup_error())
            } else if reason == Stop::Failed {
                Some(binding_error())
            } else {
                None
            },
            ..LinkState::default()
        };
        {
            let mut store = lock_store(&acc.store);
            if !wipe && store.is_dirty() {
                let _ = store.flush();
            }
            store.retire();
        }
        acc.store = Arc::new(Mutex::new(Store::empty(acc.binding.dir())));
        acc.channel_pics.clear();
        acc.avatars.clear();
        acc.avatar_bytes = 0;
        acc.groups_at = None;
        (
            acc.session.take(),
            acc.binding.clone(),
            cleanup,
            acc.generation,
            acc.link.clone(),
        )
    };
    let cleared = !wipe || crate::communication::forget(app, id).is_ok();
    if current(app, id, next) {
        emit_link(app, id, &link);
        set_live(
            app,
            id,
            Some(if wipe {
                MailStatus::Auth
            } else {
                MailStatus::NoPassword
            }),
            Some(0),
        );
        emit_chats(app, id);
    }
    calls::drop_call_of(app, &w, id);
    let app = app.clone();
    let id = id.to_owned();
    tauri::async_runtime::spawn(async move {
        let held = cleanup.hold().await;
        if let Some(s) = session {
            stop_session(&s).await;
        }
        if wipe {
            let result = clean_history(&binding, cleared, CleanupReason::Logout).await;
            report_cleanup(&app, &id, next, &result);
        } else if matches!(reason, Stop::Cancel | Stop::Timeout)
            && matches!(binding.linked(), Ok(false))
            && matches!(binding.revoked(), Ok(false))
        {
            remove_keys(binding.dir());
        }
        drop(cleanup);
        drop(held);
    });
}

fn binding_error() -> String {
    tr("Não foi possível confirmar o vínculo do WhatsApp. Verifique a conexão e o armazenamento. O histórico foi preservado.").into()
}

fn cleanup_error() -> String {
    tr("A desvinculação não terminou. O vínculo pode continuar ativo. Verifique o disco, tente desvincular novamente e confira Aparelhos conectados no celular.").into()
}

fn report_cleanup(app: &AppHandle, id: &str, generation: u64, result: &Result<(), String>) {
    set_link(app, id, generation, |link| {
        link.phase = if result.is_ok() {
            Phase::Unlinked
        } else {
            Phase::Unavailable
        };
        link.error = result.as_ref().err().cloned();
    });
}

enum CleanupReason {
    Logout,
    BeforePairing,
}

/// O SQLite pode demorar a liberar o arquivo no Windows. Enquanto a limpeza
/// não terminar, a revogação impede acesso mesmo depois de reiniciar o app.
async fn clean_history(
    binding: &Binding,
    cleared: bool,
    reason: CleanupReason,
) -> Result<(), String> {
    let binding = binding.clone();
    tauri::async_runtime::spawn_blocking(move || {
        for attempt in 0..5 {
            let result = match reason {
                CleanupReason::Logout => binding.erase_after_logout(cleared),
                CleanupReason::BeforePairing => binding.clear_unlinked(cleared),
            };
            if result.is_ok() {
                return if cleared {
                    Ok(())
                } else {
                    Err(cleanup_error())
                };
            }
            if attempt < 4 {
                std::thread::sleep(Duration::from_millis(400 * (attempt + 1)));
            }
        }
        Err(cleanup_error())
    })
    .await
    .map_err(|_| cleanup_error())?
}

async fn prepare_link(app: &AppHandle, id: &str, binding: &Binding) -> Result<(), String> {
    let pending = binding.revoked().map_err(|_| cleanup_error())?;
    let cleared = !pending || crate::communication::forget(app, id).is_ok();
    clean_history(binding, cleared, CleanupReason::BeforePairing).await?;
    binding.begin_pairing().map_err(|_| binding_error())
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
    if let Parsed::PollVote {
        target,
        enc_payload,
        enc_iv,
    } = &inc.parsed
    {
        on_poll_vote(app, id, store, inc, target, enc_payload, enc_iv);
        return;
    }
    let Some(w) = registry(app) else {
        return;
    };
    // Conversa e quem está olhando para ela: o registro, depois o estado,
    // depois o guarda (nunca dois ao mesmo tempo).
    let open_chat = lock_accounts(&w).get(id).and_then(|a| a.open_chat.clone());
    let key = lock_store(store).canonical(&inc.chat, inc.chat_alt.as_deref());
    // Trancada com "Trancadas" fechada: nunca vista (sem "lido").
    let is_locked = lock_store(store).is_locked(&key);
    let hidden = is_locked && !locked_open(app, id);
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
    let seen = !inc.from_me
        && !locked
        && !hidden
        && focused
        && visible
        && open_chat.as_deref() == Some(key.as_str());
    let change = lock_store(store).apply(inc, !inc.from_me && !seen);
    let Some(change) = change else {
        return;
    };
    let (chat, msg, new) = match change {
        Change::New { chat, msg } => (chat, msg, true),
        Change::Updated { chat, msg } => (chat, msg, false),
        Change::Chat { .. } => {
            emit_chats(app, id);
            return;
        }
    };
    if inc.is_group && lock_store(store).is_unnamed(&chat) {
        refresh_groups(app, id, false);
    }
    if !locked {
        emit_message(app, id, store, &chat, &msg.for_ui());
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
    let (title, muted, sender, hidden) = {
        let s = lock_store(store);
        let view = s.chat(&chat);
        let muted = s.is_muted(&chat, now());
        let hidden = s.is_locked(&chat);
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
        (title, muted, sender, hidden)
    };
    if muted {
        return;
    }
    let open = format!("{OPEN_PREFIX}{chat}");
    if hidden {
        // Trancada (R28): o aviso não mostra nome nem texto.
        let _ = crate::notify::deliver(
            app,
            id,
            "WhatsApp",
            tr("Mensagem nova numa conversa trancada"),
            Some(&open),
            false,
        );
        return;
    }
    let text = summary(msg.kind, &msg.shown_text(), msg.file_name.as_deref());
    let body = match sender.filter(|s| !s.is_empty()) {
        Some(who) => format!("{who}: {text}"),
        None => text,
    };
    let _ = crate::notify::deliver(app, id, &title, &body, Some(&open), false);
}

/// Voto numa enquete guardada (R44): a sessão abre o voto e a enquete
/// mostra quem marcou o quê.
fn on_poll_vote(
    app: &AppHandle,
    id: &str,
    store: &Mutex<Store>,
    inc: &Incoming,
    target: &str,
    payload: &[u8],
    iv: &[u8],
) {
    let key = lock_store(store).canonical(&inc.chat, inc.chat_alt.as_deref());
    let Some(poll_msg) = lock_store(store).find(&key, target) else {
        return;
    };
    let (Some(poll), Some(secret)) = (
        poll_msg.poll,
        poll_msg.secret.as_deref().and_then(|s| B64.decode(s).ok()),
    ) else {
        return;
    };
    let Ok(session) = session_of(app, id) else {
        return;
    };
    // Na enquete, quem votou fica como a conversa guarda (a própria conta
    // vazia); para abrir, como veio.
    let voter = if inc.from_me {
        String::new()
    } else if inc.is_group {
        inc.sender.clone()
    } else {
        key.clone()
    };
    let alt = inc
        .sender_alt
        .clone()
        .filter(|_| inc.is_group && !inc.from_me);
    let wire_voter = inc.sender.clone();
    let wire_chat = inc.chat.clone();
    let before = epoch(app, id);
    let (app, id, target) = (app.clone(), id.to_owned(), target.to_owned());
    let (payload, iv) = (payload.to_vec(), iv.to_vec());
    tauri::async_runtime::spawn(async move {
        let opened = tokio::time::timeout(
            LIGHT_TIMEOUT,
            session.open_vote(
                &wire_chat,
                &target,
                &poll.creator,
                &secret,
                &wire_voter,
                &payload,
                &iv,
            ),
        )
        .await;
        let Ok(Ok(hashes)) = opened else {
            return;
        };
        if epoch(&app, &id) != before {
            return;
        }
        let names = papeo_whatsapp::store::option_names(&poll.options, &hashes);
        let Ok(store) = store_of(&app, &id) else {
            return;
        };
        let change = lock_store(&store).set_vote(&key, &target, &voter, alt.as_deref(), names);
        if let Some(Change::Updated { chat, msg }) = change {
            emit_message(&app, &id, &store, &chat, &msg.for_ui());
        }
    });
}

/// Presença numa conversa (R42), fora das trancadas fechadas.
fn emit_presence(
    app: &AppHandle,
    id: &str,
    store: &Mutex<Store>,
    chat: &str,
    mut payload: serde_json::Value,
) {
    // Só de conversa guardada: presença de JID que não casa com nenhuma
    // (trancada guardada com a outra forma do número) não chega à tela.
    let (known, locked) = {
        let s = lock_store(store);
        (s.has_chat(chat), s.is_locked(chat))
    };
    if !known || (locked && !locked_open(app, id)) {
        return;
    }
    payload["id"] = id.into();
    payload["chat"] = chat.into();
    emit_ui(app, id, PRESENCE_EVENT, &payload);
}

/// Avisa a tela que o grupo mudou (R59); de conversa trancada, só com
/// "Trancadas" aberta.
fn emit_group(app: &AppHandle, id: &str, store: &Mutex<Store>, chat: &str) {
    let locked = lock_store(store).is_locked(chat);
    if locked && !locked_open(app, id) {
        return;
    }
    emit_ui(
        app,
        id,
        GROUP_EVENT,
        &serde_json::json!({ "id": id, "chat": chat }),
    );
}

/// Pede o tamanho do grupo (R52), uma vez por sessão ou até entrar ou sair
/// gente; as minhas mensagens que alcançaram todos mudam na tela.
fn fetch_size(app: &AppHandle, id: &str, chat: &str) {
    if !claim_size(app, id, chat, false) {
        return;
    }
    let (Ok(session), Ok(store)) = (session_of(app, id), store_of(app, id)) else {
        settle_size(app, id, chat, false);
        return;
    };
    let before = epoch(app, id);
    // Entrou ou saiu gente enquanto pedia: a resposta é velha.
    let sized = lock_store(&store).size_gen();
    let (app, id, chat) = (app.clone(), id.to_owned(), chat.to_owned());
    tauri::async_runtime::spawn(async move {
        let got = tokio::time::timeout(LIGHT_TIMEOUT, session.group_size(&chat)).await;
        let Ok(Ok(size)) = got else {
            settle_size(&app, &id, &chat, false);
            return;
        };
        if epoch(&app, &id) != before {
            settle_size(&app, &id, &chat, false);
            return;
        }
        let changed = lock_store(&store).set_group_size(&chat, size, sized);
        settle_size(&app, &id, &chat, changed.is_some());
        for m in changed.unwrap_or_default() {
            emit_message(&app, &id, &store, &chat, &m.for_ui());
        }
    });
}

/// Marca uma consulta do tamanho do grupo (R52) em voo; `false` se já há
/// uma (a biblioteca juntaria as duas, e a segunda levaria a resposta da
/// primeira, que pode ser de antes de entrar gente). Sem `again`, só pede o
/// que ainda não pediu nesta sessão.
fn claim_size(app: &AppHandle, id: &str, chat: &str, again: bool) -> bool {
    let Some(w) = registry(app) else {
        return false;
    };
    let mut accounts = lock_accounts(&w);
    let Some(acc) = accounts.get_mut(id) else {
        return false;
    };
    let free = match acc.sized.get(chat) {
        Some(flying) => again && !flying,
        None => acc.sized.len() < 4096,
    };
    if free {
        acc.sized.insert(chat.to_owned(), true);
    }
    free
}

/// A consulta do tamanho terminou: guardado (`kept`) ou não, e então pode
/// pedir de novo.
fn settle_size(app: &AppHandle, id: &str, chat: &str, kept: bool) {
    if let Some(w) = registry(app) {
        if let Some(acc) = lock_accounts(&w).get_mut(id) {
            if kept {
                acc.sized.insert(chat.to_owned(), false);
            } else {
                acc.sized.remove(chat);
            }
        };
    }
}

/// Entrou ou saiu gente: o próximo recibo pede o tamanho de novo. A
/// consulta em voo fica marcada; a resposta dela, velha, libera ao chegar.
fn release_size(app: &AppHandle, id: &str, chat: &str) {
    if let Some(w) = registry(app) {
        if let Some(acc) = lock_accounts(&w).get_mut(id) {
            if acc.sized.get(chat) == Some(&false) {
                acc.sized.remove(chat);
            }
        };
    }
}

/// Manda à tela uma mensagem nova ou alterada; de conversa trancada, só
/// com "Trancadas" aberta (R28).
fn emit_message(app: &AppHandle, id: &str, store: &Mutex<Store>, chat: &str, msg: &Msg) {
    // O guarda sai antes de olhar o registro (ordem registro → guarda).
    let locked = lock_store(store).is_locked(chat);
    if locked && !locked_open(app, id) {
        return;
    }
    emit_ui(
        app,
        id,
        MESSAGE_EVENT,
        &serde_json::json!({ "id": id, "chat": chat, "msg": msg }),
    );
}

/// Ids das mensagens com mídia guardada da conversa.
fn media_ids(s: &mut Store, chat: &str) -> Vec<String> {
    s.messages(chat, None, papeo_whatsapp::store::MSGS_MAX)
        .into_iter()
        .filter(|m| m.has_media)
        .map(|m| m.id)
        .collect()
}

/// Tira do cache a mídia de mensagens que saíram.
fn drop_cached(dir: &Path, chat: &str, ids: &[String]) {
    for msg in ids {
        papeo_whatsapp::cache::remove(dir, chat, msg);
    }
}

/// "Lembrar depois" que chegou (R37): a conversa volta como não lida e
/// avisa (trancada: sem nome).
fn remind_due(app: &AppHandle, id: &str, store: &Mutex<Store>) {
    let due = lock_store(store).due_reminders(now());
    if due.is_empty() {
        return;
    }
    set_live(app, id, None, Some(unread_now(store)));
    emit_chats(app, id);
    for chat in due {
        let title = {
            let s = lock_store(store);
            if s.is_locked(&chat) {
                None
            } else {
                Some(
                    s.chat(&chat)
                        .and_then(|v| v.name.or(v.phone))
                        .unwrap_or_else(|| "WhatsApp".to_owned()),
                )
            }
        };
        let body = match &title {
            Some(name) => trf("Lembrete: {nome}", &[("nome", name)]),
            None => tr("Lembrete de uma conversa trancada").to_owned(),
        };
        let open = format!("{OPEN_PREFIX}{chat}");
        let _ = crate::notify::deliver(app, id, "WhatsApp", &body, Some(&open), false);
    }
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

fn index_error() -> String {
    tr("Não foi possível ler o índice protegido do WhatsApp. Verifique o disco e reabra o Papeo.")
        .into()
}

pub fn link_state(app: &AppHandle, id: &str) -> Result<LinkState, String> {
    ensure_reader(app, id)?;
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    let accounts = lock_accounts(&w);
    Ok(accounts
        .get(id)
        .map(|a| a.link.clone())
        .unwrap_or_else(|| LinkState {
            phase: Phase::Unavailable,
            error: Some(index_error()),
            ..LinkState::default()
        }))
}

/// Começa a vincular (R9): QR na tela ou, com `phone`, o código para
/// digitar no celular.
pub fn link(app: &AppHandle, id: &str, phone: Option<String>, verify: bool) -> Result<(), String> {
    ensure_reader(app, id)?;
    let phone = match phone.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(raw) => Some(papeo_whatsapp::phone_digits(raw).ok_or(tr(
            "Número inválido: use o código do país e o DDD (ex.: +55 11 98765-4321).",
        ))?),
        None => None,
    };
    let request = if verify {
        Phase::Verifying
    } else {
        Phase::Linking
    };
    start_session(app, id, phone, request)
}

/// Desistir de uma verificação não desfaz o vínculo nem apaga as chaves.
pub fn link_cancel(app: &AppHandle, id: &str) -> Result<(), String> {
    ensure_reader(app, id)?;
    let Some(w) = registry(app) else {
        return Ok(());
    };
    let generation = lock_accounts(&w).get(id).map(|a| a.generation);
    if let Some(generation) = generation {
        stop_quiet(app, id, generation, Stop::Cancel);
    }
    Ok(())
}

/// Desvincula no WhatsApp (melhor esforço) e apaga chaves e conversas
/// deste computador (R17).
pub async fn unlink(app: &AppHandle, id: &str) -> Result<(), String> {
    ensure_reader(app, id)?;
    let (session, binding, link, cleanup, next) = {
        let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
        let mut accounts = lock_accounts(&w);
        let acc = accounts.get_mut(id).ok_or(tr("Conta não encontrada."))?;
        // Antes de a tela poder pedir "vincular" de novo.
        let cleanup = Cleanup::new(dir_gate(&w, acc.binding.dir()));
        acc.generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
        acc.open_chat = None;
        acc.fresh.clear();
        acc.avatars.clear();
        acc.avatar_bytes = 0;
        acc.groups_at = None;
        acc.watch = None;
        acc.channel_polls.clear();
        acc.channel_pics.clear();
        acc.contacts_asked = false;
        let invalid = acc.binding.revoke().is_err();
        acc.locked_open = None;
        lock_store(&acc.store).retire();
        acc.store = Arc::new(Mutex::new(Store::empty(acc.binding.dir())));
        acc.link = LinkState {
            phase: Phase::Unavailable,
            error: invalid.then(cleanup_error),
            ..LinkState::default()
        };
        (
            acc.session.take(),
            acc.binding.clone(),
            acc.link.clone(),
            cleanup,
            acc.generation,
        )
    };
    // A chamada da conta acaba (os eventos da geração velha não chegam).
    if let Some(w) = registry(app) {
        calls::drop_call_of(app, &w, id);
    }
    emit_link(app, id, &link);
    set_live(app, id, Some(MailStatus::NoPassword), Some(0));
    emit_chats(app, id);
    let held = cleanup.hold().await;
    if let Some(s) = session {
        let _ = tokio::time::timeout(Duration::from_secs(5), s.call_end()).await;
        let _ = tokio::time::timeout(Duration::from_secs(15), s.logout()).await;
    }
    let cleared = crate::communication::forget(app, id).is_ok();
    let result = clean_history(&binding, cleared, CleanupReason::Logout).await;
    report_cleanup(app, id, next, &result);
    drop(cleanup);
    drop(held);
    result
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
            lock_store(&acc.store).retire();
            let _ = acc.binding.revoke();
            acc.session.take()
        })
    };
    app.state::<AppState>().lock().wa.remove(id);
    calls::drop_call_of(app, &w, id);
    if let Some(s) = session {
        tauri::async_runtime::spawn(async move {
            let _ = tokio::time::timeout(Duration::from_secs(5), s.call_end()).await;
            let _ = tokio::time::timeout(Duration::from_secs(15), s.logout()).await;
        });
    }
}

pub fn chats(app: &AppHandle, id: &str) -> Result<Vec<ChatView>, String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    let open = locked_open(app, id);
    let mut list = lock_store(&store).chats(now());
    list.retain(|c| open || !c.locked);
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
    ensure_unlocked(app, id, &store, chat)?;
    let list = lock_store(&store).messages(chat, before, PAGE);
    Ok(list)
}

/// Pede ao celular as mensagens anteriores às guardadas (spec 54, R1, R6):
/// a resposta chega depois como histórico sob demanda (`on_older`).
pub async fn older(app: &AppHandle, id: &str, chat: &str) -> Result<(), String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    ensure_unlocked(app, id, &store, chat)?;
    let anchor = lock_store(&store).oldest(chat);
    let Some((msg_id, from_me, ts)) = anchor else {
        return Err(tr("Ainda não há mensagens nesta conversa para buscar as anteriores.").into());
    };
    let session = session_of(app, id)?;
    let key = MsgKey {
        chat,
        id: &msg_id,
        sender: "",
        from_me,
        ts,
    };
    session.fetch_older(&key, OLDER_PAGE).await
}

/// Mensagens antigas que o celular mandou (spec 54, R5, R6): entram sem
/// mexer nas conversas; a tela da conversa à vista recebe quantas vieram.
fn on_older(app: &AppHandle, id: &str, store: &Mutex<Store>, h: &papeo_whatsapp::History) {
    let got: Vec<(String, usize, usize, bool, bool)> = {
        let mut s = lock_store(store);
        h.chats
            .iter()
            .filter_map(|hc| {
                let (chat, added) = s.apply_older(hc)?;
                let locked = s.is_locked(&chat);
                Some((chat, added, hc.messages.len(), hc.no_more, locked))
            })
            .collect()
    };
    if app.state::<AppState>().lock().locked {
        return;
    }
    let open = locked_open(app, id);
    for (chat, added, received, no_more, locked) in got {
        if locked && !open {
            continue;
        }
        emit_ui(
            app,
            id,
            OLDER_EVENT,
            &serde_json::json!({
                "id": id,
                "chat": chat,
                "added": added,
                "received": received,
                "noMore": no_more,
            }),
        );
    }
}

/// "Guardar até 10.000 mensagens" na conversa (spec 54, R7, R8).
pub fn keep_more(app: &AppHandle, id: &str, chat: &str, on: bool) -> Result<(), String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    if !lock_store(&store).has_chat(chat) {
        return Err(tr("Conversa não encontrada.").into());
    }
    ensure_unlocked(app, id, &store, chat)?;
    if lock_store(&store).set_keep_more(chat, on) {
        emit_chats(app, id);
    }
    Ok(())
}

/// Conversa aberta no leitor (ou nenhuma).
pub fn set_open(app: &AppHandle, id: &str, chat: Option<String>) -> Result<(), String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    let unlocked = locked_open(app, id);
    // Trancada com "Trancadas" fechada não conta como aberta (não fica
    // "lida" sem a pessoa ver). O painel do contato (R36) segue a conversa
    // aberta pelo nome dela (o mesmo que o site informa); trancada não dá
    // nome ao painel.
    let (chat, title) = {
        let s = lock_store(&store);
        match chat.filter(|c| c.len() <= 128) {
            Some(c) if s.is_locked(&c) => (unlocked.then_some(c), None),
            Some(c) => {
                let title = s.chat(&c).and_then(|v| v.name.or(v.phone));
                (Some(c), title)
            }
            None => (None, None),
        }
    };
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    let (left, changed) = {
        let mut accounts = lock_accounts(&w);
        let acc = accounts.get_mut(id).ok_or(tr("Conta não encontrada."))?;
        let before = std::mem::replace(&mut acc.open_chat, chat.clone());
        let changed = before != chat;
        // Conversa nova pelo número (R38) deixada sem mensagem: sai.
        let left = before
            .filter(|b| chat.as_deref() != Some(b.as_str()))
            .filter(|b| acc.fresh.remove(b));
        (left, changed)
    };
    // Online e visto por último do contato aberto (R42).
    if let (true, Some(open), Ok(session)) = (changed, chat.clone(), session_of(app, id)) {
        tauri::async_runtime::spawn(async move {
            let _ = tokio::time::timeout(LIGHT_TIMEOUT, session.watch_presence(&open)).await;
        });
    }
    if let Some(left) = left {
        let dropped = lock_store(&store).drop_if_empty(&left);
        if dropped {
            emit_chats(app, id);
        }
    }
    {
        let state = app.state::<AppState>();
        let mut inner = state.lock();
        match title {
            Some(t) => {
                inner.current_chat.insert(id.to_owned(), t);
            }
            None => {
                inner.current_chat.remove(id);
            }
        }
    }
    publish(app);
    Ok(())
}

/// Zera as não lidas da conversa e manda o "lido" ao WhatsApp (R14).
pub async fn read(app: &AppHandle, id: &str, chat: &str) -> Result<(), String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    ensure_unlocked(app, id, &store, chat)?;
    let (ids, marked) = {
        let mut s = lock_store(&store);
        (s.mark_read(chat), s.take_marked_unread(chat))
    };
    set_live(app, id, None, Some(unread_now(&store)));
    emit_chats(app, id);
    if let Ok(s) = session_of(app, id) {
        if !ids.is_empty() {
            let _ = tokio::time::timeout(Duration::from_secs(15), s.mark_read(chat, &ids)).await;
        }
        if marked {
            // Tira a marca de não lida também no celular (R29).
            let _ = tokio::time::timeout(
                Duration::from_secs(15),
                s.chat_op(chat, ChatOp::Read(true), None),
            )
            .await;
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
    mentions: &[String],
) -> Result<Msg, String> {
    ensure_reader(app, id)?;
    let text = clean_text(text)?;
    let store = store_of(app, id)?;
    if !lock_store(&store).has_chat(chat) {
        return Err(tr("Conversa não encontrada.").into());
    }
    ensure_unlocked(app, id, &store, chat)?;
    papeo_whatsapp::chat_jid(chat).map_err(|_| tr("Conversa não encontrada."))?;
    // Menção só de pessoa (número ou LID), citada no texto como "@número".
    if mentions.len() > MENTIONS_MAX {
        return Err(tr("Menção inválida.").into());
    }
    let mut cited: Vec<String> = Vec::new();
    for m in mentions {
        let jid = papeo_whatsapp::chat_jid(m)
            .map_err(|_| tr("Menção inválida."))?
            .to_string();
        let user = jid.split('@').next().unwrap_or_default();
        let person = (5..=20).contains(&user.len()) && user.bytes().all(|b| b.is_ascii_digit());
        if jid.ends_with("@g.us") || !person || !text.contains(&format!("@{user}")) {
            return Err(tr("Menção inválida.").into());
        }
        if !cited.contains(&jid) {
            cited.push(jid);
        }
    }
    let quoted = quote_of(&store, chat, quote)?;
    let ephemeral = lock_store(&store).ephemeral(chat);
    let session = session_of(app, id)?;
    let before = epoch(app, id);
    let sent = tokio::time::timeout(
        SEND_TIMEOUT,
        session.send_text_quoted(
            chat,
            &text,
            quoted.as_ref().map(|q| &q.0),
            &cited,
            ephemeral,
        ),
    )
    .await
    .map_err(|_| tr("O WhatsApp não confirmou o envio a tempo; confira antes de mandar de novo."))?
    .map_err(|e| trf("Não deu para enviar: {erro}", &[("erro", &e)]))?;
    let mentions = {
        let s = lock_store(&store);
        cited
            .into_iter()
            .map(|jid| Mention {
                name: s.name_of(&jid),
                jid,
            })
            .collect()
    };
    let msg = Msg {
        id: sent,
        from_me: true,
        ts: now(),
        text,
        quote: quoted.map(|q| q.1),
        mentions,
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
    /// Compatibilidade com o visualizador de fotos.
    Data,
    /// Bytes para os elementos de mídia do leitor, sem passar por Base64.
    Binary,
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
) -> Result<tauri::ipc::Response, String> {
    ensure_reader(app, id)?;
    let json = |s: String| {
        serde_json::to_string(&s)
            .map(tauri::ipc::Response::new)
            .map_err(|e| e.to_string())
    };
    let before = epoch(app, id);
    let store = store_of(app, id)?;
    ensure_unlocked(app, id, &store, chat)?;
    let m = lock_store(&store)
        .find(chat, msg_id)
        .ok_or(tr("Mensagem não encontrada."))?;
    if m.media.is_none() {
        return Err(tr("Esta mensagem não tem arquivo para baixar.").into());
    }
    let max = if matches!(mode, MediaMode::Data | MediaMode::Binary) {
        if !matches!(
            m.kind,
            Kind::Voice | Kind::Audio | Kind::Sticker | Kind::Image | Kind::Video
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
    let mut bytes = media_bytes(app, id, chat, &m, &store, max).await?;
    // Bloqueou, esqueceu o PIN ou a conta saiu do leitor durante o download.
    if epoch(app, id) != before || ensure_reader(app, id).is_err() {
        return Err(tr("A conta mudou durante o download. Tente de novo.").into());
    }
    ensure_unlocked(app, id, &store, chat)?;
    // Áudio de mensagem etiquetada ainda sem cópia (spec 57, R5): aproveita,
    // se a conta ainda é a mesma (o guarda antigo não grava mais nada).
    if matches!(m.kind, Kind::Voice | Kind::Audio) && epoch(app, id) == before {
        keep_label_audio(app, id, chat, msg_id, &store, &bytes).await;
    }
    if epoch(app, id) != before || ensure_reader(app, id).is_err() {
        return Err(tr("A conta mudou durante o download. Tente de novo.").into());
    }
    ensure_unlocked(app, id, &store, chat)?;
    if mode == MediaMode::Binary {
        // Sufixo curto [MIME ASCII][comprimento u8]. O MIME vem apenas
        // da lista de tipos de mídia permitidos, nunca da extensão.
        let mime = safe_mime(m.kind, m.mime.as_deref());
        bytes.extend_from_slice(mime.as_bytes());
        bytes.push(mime.len() as u8);
        return Ok(tauri::ipc::Response::new(bytes));
    }
    if mode == MediaMode::Data {
        let mime = safe_mime(m.kind, m.mime.as_deref());
        return json(format!("data:{mime};base64,{}", B64.encode(&bytes)));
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
    .and_then(json)
}

/// Os bytes da mídia de uma mensagem guardada, até `max`: do cache (R39)
/// ou baixados agora (e postos no cache). Quem chama já conferiu o leitor,
/// as trancadas e o tamanho, e confere de novo a conta depois da espera.
async fn media_bytes(
    app: &AppHandle,
    id: &str,
    chat: &str,
    m: &Msg,
    store: &Arc<Mutex<Store>>,
    max: u64,
) -> Result<Vec<u8>, String> {
    let msg_id = m.id.as_str();
    let raw = m
        .media
        .as_deref()
        .and_then(|b| B64.decode(b).ok())
        .ok_or(tr("Esta mensagem não tem arquivo para baixar."))?;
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
                    lock_store(store).set_media(chat, msg_id, updated);
                }
                if got.bytes.len() as u64 <= CACHE_FILE_MAX {
                    let (folder, chat_id, msg, bytes) = (
                        dir.clone(),
                        chat.to_owned(),
                        msg_id.to_owned(),
                        got.bytes.clone(),
                    );
                    let _ = tauri::async_runtime::spawn_blocking(move || {
                        papeo_whatsapp::cache::put(&folder, &chat_id, &msg, &bytes, CACHE_MAX)
                    })
                    .await;
                    // Apagada (para todos ou para mim) durante o download:
                    // quem apagou já limpou o cache; o que entrou agora sai.
                    let gone = lock_store(store)
                        .find(chat, msg_id)
                        .is_none_or(|m| m.revoked);
                    if gone {
                        papeo_whatsapp::cache::remove(&dir, chat, msg_id);
                    }
                }
            }
            got.bytes
        }
    };
    Ok(bytes)
}

// ---------------------------------------------------------------------------
// Etiquetas em mensagens (spec 57)

fn label_error(e: LabelError) -> String {
    match e {
        LabelError::NotFound => tr("Mensagem não encontrada."),
        LabelError::NotAllowed => tr("Esta mensagem não pode receber etiqueta."),
        LabelError::Full => tr("Limite de 500 etiquetas nesta conta. Tire alguma para pôr outra."),
        LabelError::NoName => tr("Dê um nome à etiqueta."),
        LabelError::Newer => {
            tr("As etiquetas desta conta foram gravadas por um Papeo mais novo. Atualize o Papeo.")
        }
        LabelError::Unreadable => {
            tr("Não deu para ler as etiquetas desta conta. Feche o Papeo e abra de novo.")
        }
    }
    .into()
}

/// Etiquetas da conta, das postas por último para as primeiras (R3); as
/// de conversa trancada só com "Trancadas" aberta (R9).
pub fn labels(app: &AppHandle, id: &str) -> Result<Vec<LabelView>, String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    let open = locked_open(app, id);
    let list = lock_store(&store).labels();
    Ok(list.into_iter().filter(|l| open || !l.locked).collect())
}

/// Põe ou muda a etiqueta de uma mensagem (R1, R2). Em voz e áudio, a
/// cópia do arquivo é feita depois, sem segurar a resposta (R5).
pub async fn label_set(
    app: &AppHandle,
    id: &str,
    chat: &str,
    msg_id: &str,
    name: &str,
    note: &str,
) -> Result<LabelView, String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    ensure_unlocked(app, id, &store, chat)?;
    let (view, wants_audio) = {
        let mut s = lock_store(&store);
        let view = s
            .set_label(chat, msg_id, name, note, now())
            .map_err(label_error)?;
        // Falha ao gravar: fica na memória e o laço da conta tenta de novo.
        let _ = s.flush();
        (view, s.label_wants_audio(chat, msg_id))
    };
    emit_labels(app, id, &store);
    if wants_audio {
        let (app, id, chat, msg_id) = (
            app.clone(),
            id.to_owned(),
            chat.to_owned(),
            msg_id.to_owned(),
        );
        tauri::async_runtime::spawn(async move {
            copy_label_audio(&app, &id, &chat, &msg_id).await;
        });
    }
    Ok(view)
}

/// Tira a etiqueta de uma mensagem (R2).
pub fn label_remove(app: &AppHandle, id: &str, chat: &str, msg_id: &str) -> Result<(), String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    ensure_unlocked(app, id, &store, chat)?;
    {
        let mut s = lock_store(&store);
        if s.remove_label(chat, msg_id) {
            let _ = s.flush();
        }
    }
    emit_labels(app, id, &store);
    Ok(())
}

/// A cópia do áudio de uma mensagem etiquetada, em `data:` para tocar
/// (R4, R5): não depende da mensagem ainda estar na conversa.
pub async fn label_audio(
    app: &AppHandle,
    id: &str,
    chat: &str,
    msg_id: &str,
) -> Result<String, String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    ensure_unlocked(app, id, &store, chat)?;
    let (path, kind, mime) = lock_store(&store)
        .label_audio(chat, msg_id)
        .ok_or(tr("Esta etiqueta não guardou o áudio."))?;
    // A leitura (até 16 MB) fica fora do lock do guarda.
    let read = tauri::async_runtime::spawn_blocking(move || std::fs::read(path))
        .await
        .map_err(|e| e.to_string())?;
    let Ok(bytes) = read else {
        // A cópia sumiu do disco: a etiqueta volta a pedi-la.
        lock_store(&store).label_audio_lost(chat, msg_id);
        emit_labels(app, id, &store);
        return Err(tr("Esta etiqueta não guardou o áudio.").into());
    };
    // Bloqueou, a conta foi apagada ou a mensagem foi apagada para todos
    // enquanto lia: nada vai para a tela.
    ensure_reader(app, id)?;
    if lock_store(&store).label_audio(chat, msg_id).is_none() {
        return Err(tr("Esta etiqueta não guardou o áudio.").into());
    }
    let mime = safe_mime(kind, mime.as_deref());
    Ok(format!("data:{mime};base64,{}", B64.encode(&bytes)))
}

/// A mensagem etiquetada ainda está guardada na conversa (R4): a tela
/// decide entre abrir a conversa nela e mostrar a cópia.
pub fn label_stored(app: &AppHandle, id: &str, chat: &str, msg_id: &str) -> Result<bool, String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    ensure_unlocked(app, id, &store, chat)?;
    let stored = lock_store(&store).find(chat, msg_id).is_some();
    Ok(stored)
}

/// Guarda a cópia do áudio na etiqueta, se ela ainda a pede; avisa a tela.
async fn keep_label_audio(
    app: &AppHandle,
    id: &str,
    chat: &str,
    msg_id: &str,
    store: &Arc<Mutex<Store>>,
    bytes: &[u8],
) {
    if bytes.len() as u64 > LABEL_AUDIO_MAX || !lock_store(store).label_wants_audio(chat, msg_id) {
        return;
    }
    let (store, chat, msg_id, bytes) = (
        store.clone(),
        chat.to_owned(),
        msg_id.to_owned(),
        bytes.to_vec(),
    );
    let task = store.clone();
    // Sob o lock do guarda: conta desvinculada ou apagada já está vazia
    // ali, e então nada é gravado na pasta.
    let _ = tauri::async_runtime::spawn_blocking(move || {
        let mut s = lock_store(&task);
        if s.put_label_audio(&chat, &msg_id, &bytes) {
            let _ = s.flush();
        }
    })
    .await;
    emit_labels(app, id, &store);
}

/// Baixa o áudio da mensagem recém-etiquetada e guarda a cópia (R5). Sem
/// conexão ou sem o arquivo, a etiqueta fica sem a cópia (a lista diz).
async fn copy_label_audio(app: &AppHandle, id: &str, chat: &str, msg_id: &str) {
    let wipes = crate::lock::wipes();
    let Ok(store) = store_of(app, id) else {
        return;
    };
    let Some(m) = lock_store(&store).find(chat, msg_id) else {
        return;
    };
    if m.size.is_some_and(|n| n > LABEL_AUDIO_MAX) {
        return;
    }
    let before = epoch(app, id);
    let Ok(bytes) = media_bytes(app, id, chat, &m, &store, LABEL_AUDIO_MAX).await else {
        return;
    };
    if crate::lock::wipes() != wipes || epoch(app, id) != before || ensure_reader(app, id).is_err()
    {
        return;
    }
    keep_label_audio(app, id, chat, msg_id, &store, &bytes).await;
}

// ---------------------------------------------------------------------------
// Transcrição local de áudio (spec 58)

/// Andamento de uma transcrição: conta, conversa, mensagem, trechos feitos
/// e total (zeros enquanto o áudio é buscado). O fim vem como
/// `{ id, end: true }`, sem conversa nem mensagem.
pub const TRANSCRIBE_EVENT: &str = "papeo://wa-transcribe";

/// A vez de transcrever tomada por uma conta: ao sair, avisa a tela do fim
/// e só então devolve a vez (o fim de uma transcrição nunca chega depois do
/// começo da seguinte).
struct Hearing {
    app: AppHandle,
    id: String,
    turn: crate::speech::Turn,
}

impl Drop for Hearing {
    fn drop(&mut self) {
        emit_ui(
            &self.app,
            &self.id,
            TRANSCRIBE_EVENT,
            &serde_json::json!({ "id": self.id, "end": true }),
        );
    }
}

/// Transcreve neste computador o áudio de uma mensagem de voz ou áudio
/// (R4–R6): pela cópia da etiqueta, se houver, ou pelo arquivo da mensagem.
/// O texto fica guardado na mensagem (e na cópia da etiqueta) e é devolvido.
pub async fn transcribe(
    app: &AppHandle,
    id: &str,
    chat: &str,
    msg_id: &str,
) -> Result<String, String> {
    // O limite daqui é o do áudio do WhatsApp, menor que o do motor.
    const MAX: u64 = 16 * 1024 * 1024;
    ensure_reader(app, id)?;
    let wipes = crate::lock::wipes();
    let before = epoch(app, id);
    let store = store_of(app, id)?;
    ensure_unlocked(app, id, &store, chat)?;
    let (found, copy) = {
        let mut s = lock_store(&store);
        (s.find(chat, msg_id), s.label_audio(chat, msg_id))
    };
    let no_audio = || String::from(tr("Esta mensagem não tem áudio para transcrever."));
    match &found {
        Some(m) if m.revoked || !matches!(m.kind, Kind::Voice | Kind::Audio) => {
            return Err(no_audio());
        }
        Some(m) if copy.is_none() && m.media.is_none() => return Err(no_audio()),
        Some(m) if copy.is_none() && m.size.is_some_and(|n| n > MAX) => {
            return Err(tr("Áudio grande demais para transcrever (mais de 16 MB).").into());
        }
        None if copy.is_none() => return Err(tr("Mensagem não encontrada.").into()),
        _ => {}
    }
    // A vez vem antes de buscar o áudio: sem modelo ou com outra transcrição
    // em andamento, nada é baixado; e "Cancelar" já vale durante o download.
    let hearing = Hearing {
        turn: crate::speech::begin(app)?,
        app: app.clone(),
        id: id.to_owned(),
    };
    let turn = &hearing.turn;
    // De conversa trancada, o andamento só sai com "Trancadas" aberta (R10).
    let progress = {
        let (app, id, chat, msg, store) = (
            app.clone(),
            id.to_owned(),
            chat.to_owned(),
            msg_id.to_owned(),
            store.clone(),
        );
        move |done: usize, total: usize| {
            if ensure_unlocked(&app, &id, &store, &chat).is_err() {
                return;
            }
            emit_ui(
                &app,
                &id,
                TRANSCRIBE_EVENT,
                &serde_json::json!({
                    "id": id, "chat": chat, "msg": msg, "done": done, "total": total,
                }),
            );
        }
    };
    progress(0, 0);
    // A cópia da etiqueta está no disco: sem rede, e vale para o áudio que
    // já saiu da conversa (R6). A leitura fica fora do lock do guarda.
    let mut bytes = None;
    if let Some((path, _, _)) = copy {
        match tauri::async_runtime::spawn_blocking(move || std::fs::read(path)).await {
            Ok(Ok(read)) => bytes = Some(read),
            _ => {
                lock_store(&store).label_audio_lost(chat, msg_id);
                emit_labels(app, id, &store);
            }
        }
    }
    let bytes = match (bytes, &found) {
        (Some(bytes), _) => bytes,
        (None, Some(m)) if m.media.is_some() => media_bytes(app, id, chat, m, &store, MAX).await?,
        (None, Some(_)) => return Err(no_audio()),
        (None, None) => return Err(tr("Mensagem não encontrada.").into()),
    };
    if turn.cancelled() {
        return Err(crate::speech::cancelled_error());
    }
    // Bloqueou, esqueceu o PIN, a conta saiu do leitor ou a conversa foi
    // trancada (ou "Trancadas" fechou) durante a espera.
    let changed = {
        let (app, id, chat, store) = (app.clone(), id.to_owned(), chat.to_owned(), store.clone());
        move || {
            crate::lock::wipes() != wipes
                || epoch(&app, &id) != before
                || ensure_reader(&app, &id).is_err()
                || ensure_unlocked(&app, &id, &store, &chat).is_err()
        }
    };
    if changed() {
        return Err(tr("A conta mudou durante o download. Tente de novo.").into());
    }
    // Mensagem etiquetada ainda sem a cópia do áudio (spec 57, R5): aproveita.
    if found.is_some() {
        keep_label_audio(app, id, chat, msg_id, &store, &bytes).await;
    }
    // O mesmo teste encerra o trabalho no meio.
    let text = crate::speech::transcribe(turn, bytes, progress, changed.clone()).await?;
    if changed() {
        return Err(tr("A conta mudou durante a transcrição. Tente de novo.").into());
    }
    if text.is_empty() {
        return Err(tr("O Papeo não encontrou fala neste áudio.").into());
    }
    let (msg, kept) = {
        let mut s = lock_store(&store);
        let done = s.set_transcript(chat, msg_id, &text);
        if done.1 {
            // Falha ao gravar: fica na memória e o laço da conta tenta de novo.
            let _ = s.flush();
        }
        // À tela vai a forma de exibição, como nas outras mensagens: sem as
        // chaves da mídia.
        (done.0.map(|m| m.for_ui()), done.1)
    };
    // Apagada (para todos ou para mim) enquanto transcrevia.
    if !kept {
        return Err(tr("Mensagem não encontrada.").into());
    }
    if let Some(m) = &msg {
        emit_message(app, id, &store, chat, m);
    }
    emit_labels(app, id, &store);
    Ok(msg.and_then(|m| m.transcript).unwrap_or(text))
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
    ensure_unlocked(app, id, &store, chat)?;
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
    send_upload(
        app,
        id,
        chat,
        &store,
        Upload {
            name,
            bytes,
            caption,
            voice: None,
        },
        quote,
    )
    .await
}

/// Arquivo pronto para enviar (R20, R47, R48).
struct Upload {
    name: String,
    bytes: Vec<u8>,
    caption: String,
    /// Mensagem de voz (já em Ogg/Opus): a duração em segundos.
    voice: Option<u32>,
}

/// Envia o arquivo e guarda a mensagem como ficou.
async fn send_upload(
    app: &AppHandle,
    id: &str,
    chat: &str,
    store: &Mutex<Store>,
    up: Upload,
    quote: Option<&str>,
) -> Result<Msg, String> {
    let (mime, photo) = match up.voice {
        Some(_) => (VOICE_MIME, false),
        None => outgoing_kind(&up.name),
    };
    let kind = match (up.voice, photo) {
        (Some(_), _) => Kind::Voice,
        (None, true) => Kind::Image,
        (None, false) => Kind::Document,
    };
    let quoted = quote_of(store, chat, quote)?;
    let ephemeral = lock_store(store).ephemeral(chat);
    let session = session_of(app, id)?;
    let size = up.bytes.len() as u64;
    let before = epoch(app, id);
    let file = Outgoing {
        bytes: up.bytes,
        file_name: up.name.clone(),
        mime: mime.to_owned(),
        caption: up.caption.clone(),
        photo,
        voice: up.voice,
    };
    let sent = tokio::time::timeout(
        MEDIA_TIMEOUT,
        session.send_file(chat, file, quoted.as_ref().map(|q| &q.0), ephemeral),
    )
    .await
    .map_err(|_| tr("O WhatsApp não confirmou o envio a tempo; confira antes de mandar de novo."))?
    .map_err(|e| trf("Não deu para enviar: {erro}", &[("erro", &e)]))?;
    let msg = Msg {
        id: sent.id,
        from_me: true,
        ts: now(),
        kind,
        text: up.caption,
        file_name: (kind == Kind::Document).then_some(up.name),
        mime: Some(mime.to_owned()),
        size: Some(size),
        seconds: up.voice,
        quote: quoted.map(|q| q.1),
        media: Some(B64.encode(&sent.message)),
        ..Msg::default()
    };
    keep_sent(app, id, store, chat, &msg, before);
    Ok(msg.for_ui())
}

/// Cabeçalho de `wa_upload_bytes`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UploadHead {
    id: String,
    chat: String,
    name: String,
    caption: Option<String>,
    quote: Option<String>,
    #[serde(default)]
    voice: bool,
}

/// Teto do cabeçalho de `wa_upload_bytes`.
/// Cabe a maior legenda (`TEXT_MAX`) mesmo toda escapada no JSON
/// (um caractere de controle vira 6 bytes), com o resto do cabeçalho.
const UPLOAD_HEAD_MAX: usize = 6 * TEXT_MAX + 4096;

/// Separa o corpo de `wa_upload_bytes` (e de `talk_upload_bytes`): tamanho
/// do cabeçalho (4 bytes, LE), o cabeçalho em JSON e os bytes do arquivo.
pub(crate) fn split_upload<T: serde::de::DeserializeOwned>(body: &[u8]) -> Option<(T, &[u8])> {
    let len = u32::from_le_bytes(body.get(..4)?.try_into().ok()?) as usize;
    if len > UPLOAD_HEAD_MAX {
        return None;
    }
    let head = body.get(4..4 + len)?;
    let head: T = serde_json::from_slice(head).ok()?;
    Some((head, &body[4 + len..]))
}

/// Envia bytes arrastados, colados ou gravados (R47, R48): o `id` e a
/// conversa vêm no cabeçalho.
pub async fn upload_bytes(app: &AppHandle, body: &[u8]) -> Result<Msg, String> {
    let (head, data): (UploadHead, _) = split_upload(body).ok_or(tr("Arquivo não encontrado."))?;
    let id = head.id.as_str();
    let chat = head.chat.as_str();
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    if !lock_store(&store).has_chat(chat) {
        return Err(tr("Conversa não encontrada.").into());
    }
    ensure_unlocked(app, id, &store, chat)?;
    papeo_whatsapp::chat_jid(chat).map_err(|_| tr("Conversa não encontrada."))?;
    if data.is_empty() {
        return Err(tr("Arquivo não encontrado.").into());
    }
    if data.len() as u64 > MEDIA_MAX {
        return Err(tr("Arquivo grande demais (o limite é 100 MB).").into());
    }
    let up = if head.voice {
        let voice = papeo_whatsapp::ogg::webm_to_ogg(data)
            .map_err(|_| tr("Não deu para preparar a mensagem de voz."))?;
        Upload {
            name: "voz.ogg".to_owned(),
            bytes: voice.ogg,
            caption: String::new(),
            voice: Some(voice.seconds.max(1)),
        }
    } else {
        // Só o nome (sem pastas), com tamanho de nome de arquivo.
        let name: String = head
            .name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(200)
            .collect();
        let caption = match head
            .caption
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
        {
            Some(c) => clean_text(c)?,
            None => String::new(),
        };
        Upload {
            name: if name.is_empty() {
                "arquivo".to_owned()
            } else {
                name
            },
            bytes: data.to_vec(),
            caption,
            voice: None,
        }
    };
    send_upload(app, id, chat, &store, up, head.quote.as_deref()).await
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
    ensure_unlocked(app, id, &store, chat)?;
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
    emit_message(app, id, &store, chat, &msg);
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
        let sized = lock_store(&store).size_gen();
        let Ok(Ok(names)) =
            tokio::time::timeout(Duration::from_secs(30), session.group_names()).await
        else {
            return;
        };
        if !current(&app, &id, generation) {
            return;
        }
        let (changed, resized) = {
            let mut s = lock_store(&store);
            let mut changed = false;
            let mut resized = Vec::new();
            for g in &names {
                if let Some(name) = g.name.as_deref() {
                    changed |= s.set_chat_name(&g.chat, name);
                }
                if let Some(size) = g.size {
                    for m in s.set_group_size(&g.chat, size, sized).unwrap_or_default() {
                        resized.push((g.chat.clone(), m));
                    }
                }
            }
            (changed, resized)
        };
        if changed {
            emit_chats(&app, &id);
        }
        for (chat, m) in resized {
            emit_message(&app, &id, &store, &chat, &m.for_ui());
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
    let store = store_of(app, id)?;
    ensure_unlocked(app, id, &store, chat)?;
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
    // Trancada (R28): só respondendo no leitor, com "Trancadas" aberta.
    if ensure_unlocked(app, id, &store, chat).is_err() {
        return Err(QuickFail::Refused);
    }
    papeo_whatsapp::chat_jid(chat).map_err(|_| QuickFail::Refused)?;
    let session = session_of(app, id).map_err(|_| QuickFail::Down)?;
    let ephemeral = lock_store(&store).ephemeral(chat);
    let before = epoch(app, id);
    let sending = session.send_text_quoted(chat, text, None, &[], ephemeral);
    let sent = match tokio::time::timeout(SEND_TIMEOUT, sending).await {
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

// ---------------------------------------------------------------------------
// Etapa 4: organizar, minhas mensagens e do Papeo (R26–R38)

/// "Trancadas" está aberta agora (R28).
fn locked_open(app: &AppHandle, id: &str) -> bool {
    registry(app).is_some_and(|w| {
        lock_accounts(&w)
            .get(id)
            .and_then(|a| a.locked_open)
            .is_some_and(|until| Instant::now() < until)
    })
}

/// Recusa conversa trancada com "Trancadas" fechada (R28).
fn ensure_unlocked(
    app: &AppHandle,
    id: &str,
    store: &Mutex<Store>,
    chat: &str,
) -> Result<(), String> {
    let locked = lock_store(store).is_locked(chat);
    if locked && !locked_open(app, id) {
        return Err(tr("Conversa trancada. Abra \"Trancadas\" para ver.").into());
    }
    Ok(())
}

/// Bloqueios do app até agora (fecha "Trancadas", R28).
static LOCKS: AtomicU64 = AtomicU64::new(0);

/// Fecha "Trancadas" de todas as contas (o app bloqueou).
pub fn close_locked(app: &AppHandle) {
    LOCKS.fetch_add(1, Ordering::SeqCst);
    let Some(w) = registry(app) else {
        return;
    };
    let (closed, idle): (Vec<String>, Vec<Arc<Session>>) = {
        let mut accounts = lock_accounts(&w);
        let closed = accounts
            .iter_mut()
            .filter_map(|(id, a)| a.locked_open.take().map(|_| id.clone()))
            .collect();
        let idle = accounts
            .values_mut()
            .filter_map(|a| {
                let was = std::mem::take(&mut a.active);
                if was {
                    a.active_seq = a.active_seq.wrapping_add(1);
                }
                a.session.clone().filter(|_| was)
            })
            .collect();
        (closed, idle)
    };
    for id in closed {
        emit_chats(app, &id);
    }
    for session in idle {
        tauri::async_runtime::spawn(async move {
            let _ = tokio::time::timeout(LIGHT_TIMEOUT, session.set_active(false)).await;
        });
    }
}

/// Reconectou: volta a anunciar "disponível" se a tela estava ativa.
fn reannounce(app: &AppHandle, id: &str) {
    let Some(w) = registry(app) else {
        return;
    };
    let session = lock_accounts(&w)
        .get(id)
        .filter(|a| a.active)
        .and_then(|a| a.session.clone());
    if let Some(session) = session {
        tauri::async_runtime::spawn(async move {
            let _ = tokio::time::timeout(LIGHT_TIMEOUT, session.set_active(true)).await;
        });
    }
}

/// Conversa aberta e à vista no leitor (R2, R42): aparece disponível
/// (como o WhatsApp Web); fora disso, indisponível, e o celular continua
/// notificando.
pub async fn set_active(app: &AppHandle, id: &str, active: bool) -> Result<(), String> {
    let active = active && ensure_reader(app, id).is_ok();
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    // Guarda o que a tela quer mesmo sem conexão: ao reconectar,
    // `reannounce` só anuncia "disponível" se ela ainda quer.
    let seq = match lock_accounts(&w).get_mut(id) {
        Some(acc) if acc.active != active => {
            acc.active = active;
            acc.active_seq = acc.active_seq.wrapping_add(1);
            acc.active_seq
        }
        _ => return Ok(()),
    };
    let Ok(session) = session_of(app, id) else {
        return Ok(());
    };
    let done = tokio::time::timeout(LIGHT_TIMEOUT, session.set_active(active)).await;
    if active && !matches!(done, Ok(Ok(()))) {
        // Não deu para anunciar: fica indisponível (o celular segue
        // notificando) até a tela pedir de novo. Falha ao sair não volta
        // para "disponível".
        if let Some(acc) = lock_accounts(&w).get_mut(id) {
            if acc.active_seq == seq {
                acc.active = false;
            }
        }
    }
    Ok(())
}

/// Conversa conhecida, à vista e não trancada (ou com "Trancadas" aberta).
fn open_store(app: &AppHandle, id: &str, chat: &str) -> Result<Arc<Mutex<Store>>, String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    if !lock_store(&store).has_chat(chat) {
        return Err(tr("Conversa não encontrada.").into());
    }
    ensure_unlocked(app, id, &store, chat)?;
    Ok(store)
}

/// Avisa "digitando", "gravando áudio" ou que parou (R42).
pub async fn typing(app: &AppHandle, id: &str, chat: &str, state: &str) -> Result<(), String> {
    open_store(app, id, chat)?;
    let state = match state {
        "typing" => Activity::Typing,
        "recording" => Activity::Recording,
        _ => Activity::Idle,
    };
    let session = session_of(app, id)?;
    let _ = tokio::time::timeout(LIGHT_TIMEOUT, session.typing(chat, state)).await;
    Ok(())
}

/// Vota, troca ou tira o voto numa enquete (R44).
pub async fn poll_vote(
    app: &AppHandle,
    id: &str,
    chat: &str,
    msg_id: &str,
    options: &[String],
) -> Result<Msg, String> {
    let store = open_store(app, id, chat)?;
    let m = lock_store(&store)
        .find(chat, msg_id)
        .ok_or(tr("Mensagem não encontrada."))?;
    let refused = || tr("Esta enquete não dá para votar daqui.");
    let poll = m.poll.clone().filter(|_| !m.revoked).ok_or_else(refused)?;
    let secret = m
        .secret
        .as_deref()
        .and_then(|s| B64.decode(s).ok())
        .ok_or_else(refused)?;
    let mut chosen: Vec<String> = Vec::new();
    for o in options {
        if poll.options.contains(o) && !chosen.contains(o) {
            chosen.push(o.clone());
        }
    }
    if poll.selectable > 0 && chosen.len() > poll.selectable as usize {
        let n = poll.selectable.to_string();
        return Err(trf("Escolha no máximo {n} opções.", &[("n", &n)]));
    }
    let session = session_of(app, id)?;
    let before = epoch(app, id);
    tokio::time::timeout(
        SEND_TIMEOUT,
        session.poll_vote(&key_of(chat, &m), &poll.creator, &secret, &chosen),
    )
    .await
    .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
    .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    if epoch(app, id) != before {
        return Err(tr("A conta mudou durante o envio.").into());
    }
    let change = lock_store(&store).set_vote(chat, msg_id, "", None, chosen);
    let updated = match change {
        Some(Change::Updated { msg, .. }) => msg,
        _ => m,
    };
    Ok(updated.for_ui())
}

#[derive(Serialize)]
pub struct CentralPage {
    results: Vec<(ChatView, Vec<Found>)>,
    next: Option<usize>,
}

/// Um lote pequeno, somente sob pedido. Solta o guarda entre conversas para
/// dar passagem às mensagens e à tranca. Nunca abre ou marca como lida.
pub fn central_search(
    app: &AppHandle,
    scope: &papeo_core::communication::Scope,
    query: &str,
    skip: usize,
) -> Result<CentralPage, String> {
    let id = &scope.id;
    let verify = || -> Result<(), String> {
        if !crate::communication::service(app, scope)?.wa_reader() {
            return Err(tr("Conta inválida.").into());
        }
        ensure_reader(app, id)
    };
    verify()?;
    let before = epoch(app, id);
    let store = store_of(app, id)?;
    let query: String = query.trim().chars().take(160).collect();
    let list = lock_store(&store)
        .chats(now())
        .into_iter()
        .filter(|c| !c.locked)
        .collect::<Vec<_>>();
    const BATCH: usize = 12;
    let end = skip.saturating_add(BATCH);
    let next = (end < list.len()).then_some(end);
    let mut results = Vec::new();
    for chat in list.into_iter().skip(skip).take(BATCH) {
        let mut s = lock_store(&store);
        if !s.has_chat(&chat.id) || s.is_locked(&chat.id) {
            continue;
        }
        let matches = if query.chars().count() >= 2 {
            s.search(&chat.id, &query, 4)
        } else {
            vec![]
        };
        results.push((chat, matches));
    }
    verify()?;
    // A geração, a instância e as trancas são conferidas juntas. Uma
    // desvinculação remota pode substituir o guarda durante a busca.
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    let accounts = lock_accounts(&w);
    if !accounts.get(id).is_some_and(|a| {
        a.link.phase.readable()
            && before == (Some(a.generation), crate::lock::wipes())
            && Arc::ptr_eq(&a.store, &store)
    }) {
        return Err(tr("Conta inválida.").into());
    }
    let s = lock_store(&store);
    results.retain(|(c, _)| s.has_chat(&c.id) && !s.is_locked(&c.id));
    Ok(CentralPage { results, next })
}

/// Busca nas mensagens guardadas da conversa (R46).
pub fn search(app: &AppHandle, id: &str, chat: &str, query: &str) -> Result<Vec<Found>, String> {
    let store = open_store(app, id, chat)?;
    let query: String = query.chars().take(200).collect();
    let found = lock_store(&store).search(chat, &query, SEARCH_MAX);
    Ok(found)
}

/// Participante para a tela, com o nome conhecido.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticipantView {
    pub jid: String,
    pub phone: Option<String>,
    pub name: Option<String>,
    pub admin: bool,
    pub owner: bool,
    pub me: bool,
}

/// Dados da conversa (R49).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatInfoView {
    pub about: Option<String>,
    pub participants: Vec<ParticipantView>,
    pub blocked: Option<bool>,
    pub member: Option<bool>,
    pub media: Vec<Msg>,
    pub docs: Vec<Msg>,
    pub links: Vec<Found>,
    /// Configurações do grupo (R55).
    pub group: Option<GroupSettings>,
    /// Prazo das temporárias (R55).
    pub ephemeral: Option<u32>,
    /// Sem conexão: só o que está guardado.
    pub partial: bool,
}

/// Recado ou descrição, participantes, bloqueio e o que está guardado da
/// conversa (R49).
pub async fn chat_info(app: &AppHandle, id: &str, chat: &str) -> Result<ChatInfoView, String> {
    let store = open_store(app, id, chat)?;
    let (gallery, sized) = {
        let mut s = lock_store(&store);
        (s.gallery(chat), s.size_gen())
    };
    // Grupo: esta consulta traz o tamanho se nenhuma outra está em voo.
    let claimed = ensure_group(chat).is_ok() && claim_size(app, id, chat, true);
    let info = match session_of(app, id) {
        Ok(session) => tokio::time::timeout(LIGHT_TIMEOUT, session.chat_info(chat))
            .await
            .ok()
            .and_then(Result::ok),
        Err(_) => None,
    };
    // Bloqueou ou trancou enquanto esperava.
    if let Err(e) = open_store(app, id, chat) {
        if claimed {
            settle_size(app, id, chat, false);
        }
        return Err(e);
    }
    let partial = info.is_none();
    let info = info.unwrap_or_default();
    let mut participants: Vec<ParticipantView> = {
        let s = lock_store(&store);
        info.participants
            .into_iter()
            .map(|p| {
                let by_phone = p.phone.as_deref().and_then(|ph| {
                    s.name_of(&format!("{}@s.whatsapp.net", ph.trim_start_matches('+')))
                });
                ParticipantView {
                    name: s.name_of(&p.jid).or(by_phone),
                    jid: p.jid,
                    phone: p.phone,
                    admin: p.admin,
                    owner: p.owner,
                    me: p.me,
                }
            })
            .collect()
    };
    // A própria conta, administradores, depois pelo nome.
    participants.sort_by(|a, b| {
        b.me.cmp(&a.me).then(b.admin.cmp(&a.admin)).then_with(|| {
            let key = |p: &ParticipantView| {
                p.name
                    .clone()
                    .or_else(|| p.phone.clone())
                    .unwrap_or_default()
                    .to_lowercase()
            };
            key(a).cmp(&key(b))
        })
    });
    // O que veio do WhatsApp atualiza o guardado (tamanho e prazo).
    let (ephemeral, listed, resized) = {
        let mut s = lock_store(&store);
        let mut listed = false;
        let mut resized = None;
        if let Some(g) = &info.group {
            listed = s.set_ephemeral(chat, g.ephemeral);
            if claimed {
                resized = s.set_group_size(chat, g.size, sized);
            }
        }
        (s.ephemeral(chat), listed, resized)
    };
    if claimed {
        settle_size(app, id, chat, resized.is_some());
    }
    if listed {
        emit_chats(app, id);
    }
    for m in resized.unwrap_or_default() {
        emit_message(app, id, &store, chat, &m.for_ui());
    }
    Ok(ChatInfoView {
        about: info.about,
        participants,
        blocked: info.blocked,
        member: info.member,
        media: gallery.media,
        docs: gallery.docs,
        links: gallery.links,
        group: info.group,
        ephemeral,
        partial,
    })
}

/// Bloqueia ou desbloqueia o contato (R49).
pub async fn block(app: &AppHandle, id: &str, chat: &str, on: bool) -> Result<(), String> {
    open_store(app, id, chat)?;
    if chat.ends_with("@g.us") {
        return Err(tr("Conversa não encontrada.").into());
    }
    let session = session_of(app, id)?;
    tokio::time::timeout(SEND_TIMEOUT, session.block(chat, on))
        .await
        .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
        .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))
}

/// Sai do grupo (R49); a conversa fica, só para ler.
pub async fn leave_group(app: &AppHandle, id: &str, chat: &str) -> Result<(), String> {
    open_store(app, id, chat)?;
    if !chat.ends_with("@g.us") {
        return Err(tr("Conversa não encontrada.").into());
    }
    let session = session_of(app, id)?;
    tokio::time::timeout(SEND_TIMEOUT, session.leave_group(chat))
        .await
        .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
        .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))
}

/// Recusa conversa que não é grupo.
fn ensure_group(chat: &str) -> Result<(), String> {
    if chat.ends_with("@g.us") {
        Ok(())
    } else {
        Err(tr("Conversa não encontrada.").into())
    }
}

/// Erro da rede numa ação de grupo, perfil ou enquete.
fn refused(done: Result<Result<(), String>, tokio::time::error::Elapsed>) -> Result<(), String> {
    done.map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
        .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))
}

/// Cria uma enquete (R51); devolve a mensagem guardada.
pub async fn poll_create(
    app: &AppHandle,
    id: &str,
    chat: &str,
    question: &str,
    options: &[String],
    multi: bool,
) -> Result<Msg, String> {
    let store = open_store(app, id, chat)?;
    let question = question.trim();
    if question.is_empty() || question.chars().count() > POLL_QUESTION_MAX {
        return Err(tr("Escreva a pergunta (até 255 caracteres).").into());
    }
    let mut list: Vec<String> = Vec::new();
    for o in options.iter().take(POLL_OPTIONS_MAX + 1) {
        let o = o.trim();
        if o.is_empty() {
            continue;
        }
        if o.chars().count() > POLL_OPTION_MAX {
            return Err(tr("Cada opção pode ter até 100 caracteres.").into());
        }
        if list.iter().any(|x| x == o) {
            return Err(tr("As opções não podem se repetir.").into());
        }
        list.push(o.to_owned());
    }
    if !(2..=POLL_OPTIONS_MAX).contains(&list.len()) {
        return Err(tr("A enquete precisa de 2 a 12 opções.").into());
    }
    let session = session_of(app, id)?;
    let before = epoch(app, id);
    let created = tokio::time::timeout(
        SEND_TIMEOUT,
        session.create_poll(chat, question, &list, multi),
    )
    .await
    .map_err(|_| tr("O WhatsApp não confirmou o envio a tempo; confira antes de mandar de novo."))?
    .map_err(|e| trf("Não deu para enviar: {erro}", &[("erro", &e)]))?;
    let selectable = if multi { list.len() as u32 } else { 1 };
    let msg = Msg {
        id: created.id,
        from_me: true,
        ts: now(),
        kind: Kind::Poll,
        text: question.to_owned(),
        poll: Some(Poll {
            options: list,
            selectable,
            votes: Vec::new(),
            creator: created.creator,
        }),
        secret: Some(B64.encode(&created.secret)),
        ..Msg::default()
    };
    keep_sent(app, id, &store, chat, &msg, before);
    Ok(msg.for_ui())
}

/// Meu perfil para a tela (R53).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileView {
    pub name: String,
    pub about: Option<String>,
    pub phone: Option<String>,
    /// `data:` da foto, ou nada.
    pub photo: Option<String>,
}

/// Nome, recado, número e foto da conta (R53).
pub async fn profile(app: &AppHandle, id: &str) -> Result<ProfileView, String> {
    ensure_reader(app, id)?;
    let session = session_of(app, id)?;
    let p = tokio::time::timeout(LIGHT_TIMEOUT, session.profile())
        .await
        .map_err(|_| tr("O WhatsApp não respondeu a tempo."))?;
    let photo = match p.jid.as_deref() {
        Some(jid) => tokio::time::timeout(LIGHT_TIMEOUT, session.picture(jid))
            .await
            .ok()
            .and_then(Result::ok)
            .flatten()
            .and_then(|bytes| {
                image_mime(&bytes).map(|mime| format!("data:{mime};base64,{}", B64.encode(&bytes)))
            }),
        None => None,
    };
    // Bloqueou enquanto esperava.
    ensure_reader(app, id)?;
    Ok(ProfileView {
        name: p.name,
        about: p.about,
        phone: p.phone,
        photo,
    })
}

/// Mudança no perfil pedida pela tela (R53).
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ProfileChange {
    Name { text: String },
    About { text: String },
    RemovePhoto,
}

/// Muda o nome, o recado ou tira a foto (R53). O nome sai numa presença:
/// sem a conversa à vista, o Papeo volta logo a "indisponível" (R2).
pub async fn profile_set(app: &AppHandle, id: &str, change: ProfileChange) -> Result<(), String> {
    ensure_reader(app, id)?;
    let session = session_of(app, id)?;
    match change {
        ProfileChange::Name { text } => {
            let name = text.trim();
            if name.is_empty() || name.chars().count() > PUSH_NAME_MAX {
                return Err(tr("O nome precisa ter de 1 a 25 caracteres.").into());
            }
            let done = tokio::time::timeout(SEND_TIMEOUT, session.set_push_name(name)).await;
            let wanted = || {
                registry(app)
                    .and_then(|w| lock_accounts(&w).get(id).map(|a| (a.active, a.active_seq)))
            };
            let (active, seq) = wanted().unwrap_or((false, 0));
            if !active {
                let _ = tokio::time::timeout(LIGHT_TIMEOUT, session.set_active(false)).await;
                // A tela pediu "disponível" no meio: o "indisponível" acima
                // pode ter chegado depois do dela.
                if matches!(wanted(), Some((true, now)) if now != seq) {
                    let _ = tokio::time::timeout(LIGHT_TIMEOUT, session.set_active(true)).await;
                }
            }
            refused(done)
        }
        ProfileChange::About { text } => {
            let about = text.trim();
            if about.chars().count() > ABOUT_MAX {
                return Err(tr("O recado pode ter até 139 caracteres.").into());
            }
            refused(tokio::time::timeout(SEND_TIMEOUT, session.set_about(about)).await)
        }
        ProfileChange::RemovePhoto => {
            refused(tokio::time::timeout(SEND_TIMEOUT, session.set_photo(None, None)).await)
        }
    }
}

/// Cabeçalho de `wa_photo_bytes`: a conta e o grupo (nada = meu perfil).
#[derive(Debug, Deserialize)]
struct PhotoHead {
    id: String,
    #[serde(default)]
    chat: Option<String>,
}

/// Troca a foto do perfil ou do grupo (R53, R55): JPEG já recortado.
pub async fn photo_bytes(app: &AppHandle, body: &[u8]) -> Result<(), String> {
    let (head, data): (PhotoHead, _) = split_upload(body).ok_or(tr("Arquivo não encontrado."))?;
    let id = head.id.as_str();
    let chat = head.chat.as_deref().filter(|c| !c.is_empty());
    match chat {
        Some(chat) => {
            open_store(app, id, chat)?;
            ensure_group(chat)?;
        }
        None => ensure_reader(app, id)?,
    }
    if data.is_empty() || data.len() > PHOTO_MAX || !data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Err(tr("Use uma foto JPEG de até 1 MB.").into());
    }
    let session = session_of(app, id)?;
    refused(
        tokio::time::timeout(SEND_TIMEOUT, session.set_photo(chat, Some(data.to_vec()))).await,
    )?;
    if let Some(chat) = chat {
        forget_avatar(app, id, chat);
    }
    Ok(())
}

/// A foto da conversa mudou: a próxima consulta busca de novo.
fn forget_avatar(app: &AppHandle, id: &str, chat: &str) {
    if let Some(w) = registry(app) {
        if let Some(acc) = lock_accounts(&w).get_mut(id) {
            acc.avatars.remove(chat);
        };
    }
}

/// Mudança nos dados da conversa pedida pela tela (R55).
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ChatChange {
    Subject {
        text: String,
    },
    Description {
        text: String,
    },
    Announce {
        on: bool,
    },
    Locked {
        on: bool,
    },
    Approval {
        on: bool,
    },
    /// Segundos: 0, 24 h, 7 dias ou 90 dias.
    Ephemeral {
        seconds: u32,
    },
    RemovePhoto,
}

/// Muda nome, descrição, configurações, foto ou temporárias (R55).
pub async fn chat_set(
    app: &AppHandle,
    id: &str,
    chat: &str,
    change: ChatChange,
) -> Result<(), String> {
    let store = open_store(app, id, chat)?;
    let setting = match change {
        ChatChange::Ephemeral { seconds } => {
            if !papeo_whatsapp::EPHEMERAL_CHOICES.contains(&seconds) {
                return Err(tr("Prazo inválido.").into());
            }
            ChatSetting::Ephemeral(seconds)
        }
        other => {
            ensure_group(chat)?;
            match other {
                ChatChange::Subject { text } => {
                    let name = text.trim();
                    if name.is_empty() || name.chars().count() > SUBJECT_MAX {
                        return Err(tr("O nome do grupo precisa ter de 1 a 100 caracteres.").into());
                    }
                    ChatSetting::Subject(name.to_owned())
                }
                ChatChange::Description { text } => {
                    let text = text.trim();
                    if text.chars().count() > DESCRIPTION_MAX {
                        return Err(tr("A descrição pode ter até 2048 caracteres.").into());
                    }
                    ChatSetting::Description(text.to_owned())
                }
                ChatChange::Announce { on } => ChatSetting::Announce(on),
                ChatChange::Locked { on } => ChatSetting::Locked(on),
                ChatChange::Approval { on } => ChatSetting::Approval(on),
                ChatChange::RemovePhoto => ChatSetting::RemovePhoto,
                ChatChange::Ephemeral { .. } => unreachable!("tratado acima"),
            }
        }
    };
    let session = session_of(app, id)?;
    let before = epoch(app, id);
    refused(tokio::time::timeout(SEND_TIMEOUT, session.chat_set(chat, setting.clone())).await)?;
    if epoch(app, id) != before {
        return Err(tr("A conta mudou durante o envio.").into());
    }
    let listed = {
        let mut s = lock_store(&store);
        match &setting {
            ChatSetting::Subject(name) => s.set_chat_name(chat, name),
            ChatSetting::Ephemeral(secs) => s.set_ephemeral(chat, *secs),
            _ => false,
        }
    };
    if setting == ChatSetting::RemovePhoto {
        forget_avatar(app, id, chat);
    }
    if listed {
        emit_chats(app, id);
    }
    Ok(())
}

/// Participantes conferidos (número ou LID; `+55...` vira o número), sem
/// repetir.
fn people(raw: &[String]) -> Result<Vec<String>, String> {
    if raw.is_empty() || raw.len() > MEMBERS_MAX {
        return Err(tr("Escolha de 1 a 256 participantes.").into());
    }
    let mut out: Vec<String> = Vec::new();
    for r in raw {
        let jid = if r.contains('@') {
            papeo_whatsapp::person_jid(r)
        } else {
            papeo_whatsapp::phone_digits(r)
                .and_then(|d| papeo_whatsapp::person_jid(&format!("{d}@s.whatsapp.net")))
        }
        .ok_or(tr("Participante inválido."))?
        .to_string();
        if !out.contains(&jid) {
            out.push(jid);
        }
    }
    Ok(out)
}

/// Quem não pôde entrar, sair ou mudar, com o nome conhecido.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberFailureView {
    pub jid: String,
    pub name: Option<String>,
    pub phone: Option<String>,
    pub code: String,
}

fn failure_views(
    store: &Mutex<Store>,
    list: Vec<papeo_whatsapp::MemberFailure>,
) -> Vec<MemberFailureView> {
    let s = lock_store(store);
    list.into_iter()
        .map(|f| MemberFailureView {
            name: s.name_of(&f.jid),
            phone: papeo_whatsapp::store::phone_of(&f.jid),
            jid: f.jid,
            code: f.code,
        })
        .collect()
}

/// Grupo criado (R54).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupCreatedView {
    pub chat: String,
    pub failed: Vec<MemberFailureView>,
}

/// Cria um grupo (R54) e já o põe na lista.
pub async fn group_create(
    app: &AppHandle,
    id: &str,
    name: &str,
    members: &[String],
) -> Result<GroupCreatedView, String> {
    ensure_reader(app, id)?;
    let name = name.trim();
    if name.is_empty() || name.chars().count() > SUBJECT_MAX {
        return Err(tr("O nome do grupo precisa ter de 1 a 100 caracteres.").into());
    }
    let members = people(members)?;
    let store = store_of(app, id)?;
    let session = session_of(app, id)?;
    let before = epoch(app, id);
    let sized = lock_store(&store).size_gen();
    let made = tokio::time::timeout(SEND_TIMEOUT, session.create_group(name, &members))
        .await
        .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
        .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    if epoch(app, id) != before {
        return Err(tr("A conta mudou durante o envio.").into());
    }
    ensure_reader(app, id)?;
    papeo_whatsapp::chat_jid(&made.chat).map_err(|_| tr("Conversa não encontrada."))?;
    {
        let mut s = lock_store(&store);
        s.open_chat(&made.chat, now());
        s.set_chat_name(&made.chat, name);
        if let Some(size) = made.size {
            s.set_group_size(&made.chat, size, sized);
        };
    }
    emit_chats(app, id);
    Ok(GroupCreatedView {
        chat: made.chat,
        failed: failure_views(&store, made.failed),
    })
}

/// Ação sobre participantes pedida pela tela (R56, R58).
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemberAction {
    Add,
    Remove,
    Promote,
    Demote,
    Approve,
    Reject,
}

/// Adiciona, remove, promove, rebaixa, aprova ou recusa (R56, R58);
/// devolve quem falhou.
pub async fn group_members(
    app: &AppHandle,
    id: &str,
    chat: &str,
    action: MemberAction,
    members: &[String],
) -> Result<Vec<MemberFailureView>, String> {
    let store = open_store(app, id, chat)?;
    ensure_group(chat)?;
    let members = people(members)?;
    let op = match action {
        MemberAction::Add => MemberOp::Add,
        MemberAction::Remove => MemberOp::Remove,
        MemberAction::Promote => MemberOp::Promote,
        MemberAction::Demote => MemberOp::Demote,
        MemberAction::Approve => MemberOp::Approve,
        MemberAction::Reject => MemberOp::Reject,
    };
    let session = session_of(app, id)?;
    let before = epoch(app, id);
    let failed = tokio::time::timeout(SEND_TIMEOUT, session.group_members(chat, op, &members))
        .await
        .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
        .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    if epoch(app, id) != before {
        return Err(tr("A conta mudou durante o envio.").into());
    }
    if matches!(op, MemberOp::Add | MemberOp::Remove | MemberOp::Approve) {
        lock_store(&store).forget_size(chat);
        release_size(app, id, chat);
    }
    // Bloqueou ou trancou enquanto esperava: nada de nomes para a tela.
    open_store(app, id, chat)?;
    Ok(failure_views(&store, failed))
}

/// Link de convite do grupo (R57); `reset` troca o código.
pub async fn group_invite(
    app: &AppHandle,
    id: &str,
    chat: &str,
    reset: bool,
) -> Result<String, String> {
    open_store(app, id, chat)?;
    ensure_group(chat)?;
    let session = session_of(app, id)?;
    let link = tokio::time::timeout(SEND_TIMEOUT, session.invite_link(chat, reset))
        .await
        .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
        .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    open_store(app, id, chat)?;
    Ok(link)
}

/// Pedido para entrar, com o nome conhecido (R58).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestView {
    pub jid: String,
    pub name: Option<String>,
    pub phone: Option<String>,
    pub at: Option<u64>,
}

/// Pedidos para entrar no grupo (R58).
pub async fn group_requests(
    app: &AppHandle,
    id: &str,
    chat: &str,
) -> Result<Vec<RequestView>, String> {
    let store = open_store(app, id, chat)?;
    ensure_group(chat)?;
    let session = session_of(app, id)?;
    let list = tokio::time::timeout(LIGHT_TIMEOUT, session.join_requests(chat))
        .await
        .map_err(|_| tr("O WhatsApp não respondeu a tempo."))?
        .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    open_store(app, id, chat)?;
    let s = lock_store(&store);
    Ok(list
        .into_iter()
        .map(|r| RequestView {
            name: s.name_of(&r.jid),
            phone: papeo_whatsapp::store::phone_of(&r.jid),
            jid: r.jid,
            at: r.at,
        })
        .collect())
}

/// Resposta de `wa_group_join` (R57): a prévia, ou o grupo em que entrou.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinView {
    pub preview: Option<GroupPreview>,
    pub chat: Option<String>,
    /// Entrou na fila de aprovação.
    pub pending: bool,
}

/// Mostra o grupo do link (`confirm = false`) ou entra nele (R57).
pub async fn group_join(
    app: &AppHandle,
    id: &str,
    link: &str,
    confirm: bool,
) -> Result<JoinView, String> {
    ensure_reader(app, id)?;
    let code = papeo_whatsapp::invite_code(link).ok_or(tr("Link de convite inválido."))?;
    let session = session_of(app, id)?;
    if !confirm {
        let preview = tokio::time::timeout(LIGHT_TIMEOUT, session.group_preview(&code))
            .await
            .map_err(|_| tr("O WhatsApp não respondeu a tempo."))?
            .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
        ensure_reader(app, id)?;
        return Ok(JoinView {
            preview: Some(preview),
            chat: None,
            pending: false,
        });
    }
    let store = store_of(app, id)?;
    let before = epoch(app, id);
    let (chat, pending) = tokio::time::timeout(SEND_TIMEOUT, session.join_group(&code))
        .await
        .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
        .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    if epoch(app, id) != before {
        return Err(tr("A conta mudou durante o envio.").into());
    }
    ensure_reader(app, id)?;
    if pending || papeo_whatsapp::chat_jid(&chat).is_err() {
        return Ok(JoinView {
            preview: None,
            chat: None,
            pending,
        });
    }
    lock_store(&store).open_chat(&chat, now());
    emit_chats(app, id);
    refresh_groups(app, id, true);
    // Grupo que já estava trancado: não diz qual é.
    let shown = ensure_unlocked(app, id, &store, &chat).is_ok();
    Ok(JoinView {
        preview: None,
        chat: shown.then_some(chat),
        pending: false,
    })
}

/// Situação de "Trancadas" (R28): quantas, quantas não lidas (sem dizer
/// quais) e se está aberta.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockedInfo {
    pub count: usize,
    pub unread: u32,
    pub open: bool,
    /// Segundos até "Trancadas" fechar sozinha (aberta).
    pub open_secs: Option<u64>,
    /// Como abrir (PIN do Papeo ou sistema); `none`: trancar pede um PIN.
    pub method: crate::state::LockMethod,
}

pub fn locked_info(app: &AppHandle, id: &str) -> Result<LockedInfo, String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    let open_secs = registry(app).and_then(|w| {
        lock_accounts(&w)
            .get(id)
            .and_then(|a| a.locked_open)
            .and_then(|until| until.checked_duration_since(Instant::now()))
            .map(|d| d.as_secs() + 1)
    });
    let open = open_secs.is_some();
    let (count, unread) = {
        let s = lock_store(&store);
        s.chats(now())
            .iter()
            .filter(|c| c.locked)
            .fold((0, 0u32), |(n, u), c| {
                (
                    n + 1,
                    u.saturating_add(c.unread.max(u32::from(c.marked_unread))),
                )
            })
    };
    let method = app.state::<AppState>().lock().lock_method();
    Ok(LockedInfo {
        count,
        unread,
        open,
        open_secs,
        method,
    })
}

/// Abre "Trancadas" pelo PIN do Papeo ou pela autenticação do sistema, por
/// 10 min (R28); `open = false` fecha.
pub async fn locked_open_set(
    app: &AppHandle,
    id: &str,
    open: bool,
    pin: Option<String>,
) -> Result<(), String> {
    ensure_reader(app, id)?;
    let locks = LOCKS.load(Ordering::SeqCst);
    if open {
        crate::lock::confirm(app, tr("abrir as conversas trancadas"), pin).await?;
        // Bloqueou enquanto confirmava: continua fechada.
        ensure_reader(app, id)?;
    }
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    {
        let mut accounts = lock_accounts(&w);
        // `close_locked` conta o bloqueio antes de pegar o registro: com o
        // registro pego, um bloqueio no meio aparece aqui.
        if open && LOCKS.load(Ordering::SeqCst) != locks {
            return Err(tr("Autenticação cancelada.").into());
        }
        if let Some(acc) = accounts.get_mut(id) {
            acc.locked_open = open.then(|| Instant::now() + LOCKED_OPEN);
        }
    }
    emit_chats(app, id);
    Ok(())
}

/// O prazo de "Trancadas" venceu: fecha e avisa a tela (R28).
fn expire_locked(app: &AppHandle, id: &str) {
    let Some(w) = registry(app) else {
        return;
    };
    let expired = {
        let mut accounts = lock_accounts(&w);
        match accounts.get_mut(id) {
            Some(acc) if acc.locked_open.is_some_and(|t| Instant::now() >= t) => {
                acc.locked_open = None;
                true
            }
            _ => false,
        }
    };
    if expired {
        emit_chats(app, id);
    }
}

/// Ação de organizar pedida pela tela (R26–R31, R37).
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ChatAction {
    Archive {
        on: bool,
    },
    Pin {
        on: bool,
    },
    Lock {
        on: bool,
    },
    /// `read = false`: marcar como não lida.
    Read {
        read: bool,
    },
    /// `hours = None`: para sempre.
    Mute {
        hours: Option<u32>,
    },
    Unmute,
    Delete,
    Clear,
    /// Lembrar depois (segundos Unix); `None` cancela. Só neste computador.
    Remind {
        at: Option<i64>,
    },
}

/// A mensagem para as ações sobre a conversa e as mensagens.
fn key_of<'a>(chat: &'a str, m: &'a Msg) -> MsgKey<'a> {
    MsgKey {
        chat,
        id: &m.id,
        sender: if m.from_me { "" } else { &m.sender },
        from_me: m.from_me,
        ts: m.ts,
    }
}

pub async fn chat_action(
    app: &AppHandle,
    id: &str,
    chat: &str,
    action: ChatAction,
) -> Result<(), String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    if !lock_store(&store).has_chat(chat) {
        return Err(tr("Conversa não encontrada.").into());
    }
    ensure_unlocked(app, id, &store, chat)?;
    let now = now();
    let op = match action {
        ChatAction::Remind { at } => {
            if at.is_some_and(|t| t <= now || t > now + REMIND_MAX) {
                return Err(tr("Escolha um horário no futuro.").into());
            }
            lock_store(&store).set_remind(chat, at);
            emit_chats(app, id);
            return Ok(());
        }
        ChatAction::Archive { on } => ChatOp::Archive(on),
        ChatAction::Pin { on } => {
            let full = {
                let s = lock_store(&store);
                let pinned = s.chat(chat).is_some_and(|c| c.pinned.is_some());
                on && !pinned && s.pinned_count() >= PINS_MAX
            };
            if full {
                return Err(tr("Dá para fixar até 3 conversas.").into());
            }
            ChatOp::Pin(on)
        }
        ChatAction::Lock { on } => {
            if on && app.state::<AppState>().lock().lock_method() == crate::state::LockMethod::None
            {
                return Err(tr(crate::lock::NO_METHOD).into());
            }
            ChatOp::Lock(on)
        }
        ChatAction::Read { read } => ChatOp::Read(read),
        ChatAction::Mute { hours } => {
            let until = match hours {
                None => i64::MAX,
                Some(h) if (1..=24 * 366).contains(&h) => now + i64::from(h) * 3600,
                Some(_) => return Err(tr("Escolha por quanto tempo.").into()),
            };
            ChatOp::Mute(Some(until))
        }
        ChatAction::Unmute => ChatOp::Mute(None),
        ChatAction::Delete => ChatOp::Delete,
        ChatAction::Clear => ChatOp::Clear,
    };
    let last = lock_store(&store).last_msg(chat);
    let session = session_of(app, id)?;
    let before = epoch(app, id);
    tokio::time::timeout(
        SEND_TIMEOUT,
        session.chat_op(chat, op, last.as_ref().map(|m| key_of(chat, m)).as_ref()),
    )
    .await
    .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
    .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    if epoch(app, id) != before {
        return Err(tr("A conta mudou durante o envio.").into());
    }
    let dir = dir_of(app, id)?;
    let mut read_ids = Vec::new();
    let mut gone = Vec::new();
    {
        let mut s = lock_store(&store);
        match op {
            ChatOp::Archive(on) => {
                s.set_archived(chat, on);
            }
            ChatOp::Pin(on) => {
                s.set_pinned(chat, on.then_some(now));
            }
            ChatOp::Lock(on) => {
                s.set_locked(chat, on);
            }
            ChatOp::Read(true) => {
                read_ids = s.mark_read(chat);
                s.set_marked_unread(chat, false);
            }
            ChatOp::Read(false) => {
                s.set_marked_unread(chat, true);
            }
            ChatOp::Mute(until) => {
                s.set_muted(chat, until);
            }
            ChatOp::Delete => {
                gone = media_ids(&mut s, chat);
                s.delete_chat(chat);
            }
            ChatOp::Clear => {
                let before = media_ids(&mut s, chat);
                s.clear_chat(chat);
                let left = media_ids(&mut s, chat);
                gone = before.into_iter().filter(|i| !left.contains(i)).collect();
            }
        }
    }
    if matches!(op, ChatOp::Lock(_) | ChatOp::Delete) {
        crate::communication::changed(app, id);
    }
    drop_cached(&dir, chat, &gone);
    set_live(app, id, None, Some(unread_now(&store)));
    emit_chats(app, id);
    emit_labels(app, id, &store);
    if !read_ids.is_empty() {
        let _ =
            tokio::time::timeout(Duration::from_secs(15), session.mark_read(chat, &read_ids)).await;
    }
    Ok(())
}

/// Ação sobre uma mensagem (R32, R33, R35).
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum MsgAction {
    Edit {
        text: String,
    },
    /// Apagar para todos (só a própria).
    Revoke,
    /// Apagar só para mim.
    Delete,
    Star {
        on: bool,
    },
}

/// Devolve a mensagem como ficou (`None` quando saiu: apagada para mim).
pub async fn msg_action(
    app: &AppHandle,
    id: &str,
    chat: &str,
    msg_id: &str,
    action: MsgAction,
) -> Result<Option<Msg>, String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    ensure_unlocked(app, id, &store, chat)?;
    let m = lock_store(&store)
        .find(chat, msg_id)
        .ok_or(tr("Mensagem não encontrada."))?;
    let age = now() - m.ts;
    let text = match &action {
        MsgAction::Edit { text } => {
            if !m.from_me || m.revoked || m.kind != Kind::Text {
                return Err(tr("Só dá para editar mensagens de texto suas.").into());
            }
            if age > EDIT_WINDOW {
                return Err(tr("Só dá para editar até 15 minutos depois do envio.").into());
            }
            clean_text(text)?
        }
        MsgAction::Revoke => {
            if !m.from_me || m.revoked {
                return Err(tr("Só dá para apagar para todos as suas mensagens.").into());
            }
            if age > REVOKE_WINDOW {
                return Err(tr("Só dá para apagar para todos até 2 dias depois do envio.").into());
            }
            String::new()
        }
        MsgAction::Delete | MsgAction::Star { .. } => String::new(),
    };
    let session = session_of(app, id)?;
    let before = epoch(app, id);
    let key = key_of(chat, &m);
    let done = tokio::time::timeout(SEND_TIMEOUT, async {
        match &action {
            MsgAction::Edit { .. } => session.edit_text(&key, &text).await,
            MsgAction::Revoke => session.revoke(&key).await,
            MsgAction::Delete => session.delete_for_me(&key).await,
            MsgAction::Star { on } => session.star(&key, *on).await,
        }
    })
    .await
    .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?;
    done.map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    if epoch(app, id) != before {
        return Err(tr("A conta mudou durante o envio.").into());
    }
    let updated = {
        let mut s = lock_store(&store);
        match action {
            MsgAction::Edit { .. } => s.edit_own(chat, msg_id, &text),
            MsgAction::Revoke => s.revoke_own(chat, msg_id),
            MsgAction::Star { on } => s.set_starred(chat, msg_id, on),
            MsgAction::Delete => {
                s.delete_message(chat, msg_id);
                None
            }
        }
    };
    emit_labels(app, id, &store);
    // Saiu ou foi apagada para todos: a mídia sai do cache.
    if (m.has_media || m.media.is_some()) && updated.as_ref().is_none_or(|u| u.revoked) {
        drop_cached(&dir_of(app, id)?, chat, std::slice::from_ref(&m.id));
    }
    emit_chats(app, id);
    ensure_reader(app, id)?;
    let updated = updated.map(|u| u.for_ui());
    match &updated {
        Some(u) => emit_message(app, id, &store, chat, u),
        None => emit_ui(
            app,
            id,
            REMOVED_EVENT,
            &serde_json::json!({ "id": id, "chat": chat, "msg": msg_id }),
        ),
    }
    Ok(updated)
}

/// Encaminha uma mensagem (R34) para até 5 conversas; devolve quantas
/// receberam.
pub async fn forward(
    app: &AppHandle,
    id: &str,
    chat: &str,
    msg_id: &str,
    to: &[String],
) -> Result<usize, String> {
    ensure_reader(app, id)?;
    if to.is_empty() || to.len() > FORWARD_MAX {
        return Err(tr("Escolha de 1 a 5 conversas.").into());
    }
    let store = store_of(app, id)?;
    ensure_unlocked(app, id, &store, chat)?;
    let m = lock_store(&store)
        .find(chat, msg_id)
        .filter(|m| !m.revoked)
        .ok_or(tr("Mensagem não encontrada."))?;
    let raw = m.media.as_deref().and_then(|b| B64.decode(b).ok());
    if raw.is_none() && m.kind != Kind::Text {
        return Err(tr("Esta mensagem não dá para encaminhar daqui.").into());
    }
    for target in to {
        if !lock_store(&store).has_chat(target) {
            return Err(tr("Conversa não encontrada.").into());
        }
        ensure_unlocked(app, id, &store, target)?;
    }
    let session = session_of(app, id)?;
    let before = epoch(app, id);
    let mut sent_to = 0;
    let mut last_error = None;
    for target in to {
        let ephemeral = lock_store(&store).ephemeral(target);
        let sent = tokio::time::timeout(
            SEND_TIMEOUT,
            session.forward(target, raw.as_deref(), &m.text, ephemeral),
        )
        .await;
        match sent {
            Ok(Ok(sent)) => {
                let copy = Msg {
                    id: sent.id,
                    from_me: true,
                    sender: String::new(),
                    sender_name: None,
                    ts: now(),
                    forwarded: true,
                    quote: None,
                    reactions: Vec::new(),
                    edited: false,
                    revoked: false,
                    starred: false,
                    media: raw.as_ref().map(|_| B64.encode(&sent.message)),
                    has_media: false,
                    ..m.clone()
                };
                if keep_sent(app, id, &store, target, &copy, before) {
                    sent_to += 1;
                    // Bloqueou enquanto enviava: nada de conteúdo (R18).
                    if ensure_reader(app, id).is_ok() {
                        emit_message(app, id, &store, target, &copy.for_ui());
                    }
                }
            }
            Ok(Err(e)) => last_error = Some(e),
            Err(_) => last_error = Some(tr("sem resposta a tempo").to_owned()),
        }
    }
    match (sent_to, last_error) {
        (0, Some(e)) => Err(trf("Não deu para encaminhar: {erro}", &[("erro", &e)])),
        (n, _) => Ok(n),
    }
}

/// Começa uma conversa pelo número (R38); devolve o endereço dela.
pub async fn new_chat(app: &AppHandle, id: &str, phone: &str) -> Result<String, String> {
    ensure_reader(app, id)?;
    let digits = papeo_whatsapp::phone_digits(phone).ok_or(tr(
        "Número inválido: use o código do país e o DDD (ex.: +55 11 98765-4321).",
    ))?;
    let store = store_of(app, id)?;
    let session = session_of(app, id)?;
    let before = epoch(app, id);
    let found = tokio::time::timeout(SEND_TIMEOUT, session.on_whatsapp(&digits))
        .await
        .map_err(|_| tr("O WhatsApp não respondeu a tempo."))?
        .map_err(|e| trf("Não deu para conferir o número: {erro}", &[("erro", &e)]))?
        .ok_or(tr("Este número não tem WhatsApp."))?;
    if epoch(app, id) != before {
        return Err(tr("A conta mudou durante o envio.").into());
    }
    ensure_reader(app, id)?;
    let (key, created) = {
        let mut s = lock_store(&store);
        let key = s.resolve(&found);
        let created = s.open_chat(&key, now());
        (key, created)
    };
    if created {
        let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
        if let Some(acc) = lock_accounts(&w).get_mut(id) {
            acc.fresh.insert(key.clone());
        };
    }
    ensure_unlocked(app, id, &store, &key)?;
    emit_chats(app, id);
    Ok(key)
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
