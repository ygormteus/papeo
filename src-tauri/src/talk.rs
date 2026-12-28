//! Leitor do Nextcloud Talk pela API (spec 29): login pelo Login Flow v2
//! (senha de app no cofre), comandos de conversa e mensagem e um vigia por
//! conta que mantém o contador e avisa mensagens novas sem a página aberta.
//! A leitura das respostas fica em `papeo_core::talk`.
//!
//! Locks: o do estado só por um instante (ler a conta, gravar a situação),
//! nunca durante a rede; o registro dos vigias e os caches têm `Mutex`
//! próprio e nunca são pegos junto com o do estado.

use crate::secrets::{self, Saved};
use crate::state::{publish, AppState, MailLive, MailStatus};
use papeo_core::communication::Scope;
use papeo_core::i18n::{tr, trf};
use papeo_core::talk::recent::{Fetch, Outcome, RecentRooms};
use papeo_core::talk::{self as core, Mention, Message, Room, TalkAccount};
use papeo_core::ServiceKind;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// Resultado do login (`{ id, ok, error }`).
pub const LOGIN_EVENT: &str = "papeo://talk-login";
/// Clique num aviso: abre a conversa no leitor (`{ id, token }`).
pub const REVEAL_EVENT: &str = "papeo://talk-reveal";
/// Prefixo do `open` dos avisos do Talk (vira o token da conversa).
pub const OPEN_PREFIX: &str = "talk:";
/// Lista de conversas a cada consulta do vigia (`{ id, rooms }`): a tela
/// usa esta em vez de pedir de novo.
pub const ROOMS_EVENT: &str = "papeo://talk-rooms";

const LOGIN_WAIT: Duration = Duration::from_secs(20 * 60);
const POLL_ACTIVE: Duration = Duration::from_secs(30);
const POLL_IDLE: Duration = Duration::from_secs(60);
const RETRY_MAX: Duration = Duration::from_secs(5 * 60);
const FILE_MAX: usize = 200 * 1024 * 1024;
const UPLOAD_MAX: u64 = 100 * 1024 * 1024;
const IMAGE_MAX: usize = 2 * 1024 * 1024;
const CACHE_MAX: usize = 200;
/// Teto do cache de imagens em bytes (`data:` já em base64).
const CACHE_BYTES: usize = 20 * 1024 * 1024;

static GENERATION: AtomicU64 = AtomicU64::new(0);

struct Watcher {
    key: String,
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Talks {
    recent: Mutex<RecentRooms>,
    watchers: Mutex<HashMap<String, Watcher>>,
    /// Logins em andamento: o sinal de cancelar de cada conta.
    logins: Mutex<HashMap<String, Arc<AtomicBool>>>,
    /// Fotos das conversas e miniaturas (`data:`), só na memória.
    images: Mutex<HashMap<String, String>>,
}

pub fn init(app: &AppHandle) {
    app.manage(Talks::default());
    app.manage(crate::talk_labels::TalkLabels::default());
    sync(app);
}

// ---------------------------------------------------------------------------
// HTTP

pub(crate) fn http() -> Result<reqwest::Client, String> {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        // A espera longa do chat é de 30 s; o resto é bem mais curto.
        .timeout(Duration::from_secs(60))
        .user_agent(concat!("Papeo/", env!("CARGO_PKG_VERSION")))
        // Redirecionamento para http: nunca (a senha de app iria aberta);
        // para outro endereço também não (arquivos, spec 51 R27). Só os
        // testes contra um Nextcloud local (`real_nextcloud_*`) usam http.
        .https_only(!cfg!(test))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let same = attempt
                .previous()
                .first()
                .is_some_and(|first| first.origin() == attempt.url().origin());
            if same && attempt.previous().len() < 10 {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|e| e.to_string())?;
    Ok(CLIENT.get_or_init(|| client).clone())
}

/// Conta e senha de app de `id`.
#[derive(Clone)]
pub(crate) struct Creds {
    pub(crate) account: TalkAccount,
    pub(crate) password: String,
}

pub(crate) fn creds(app: &AppHandle, id: &str) -> Result<Creds, String> {
    let account = app
        .state::<AppState>()
        .lock()
        .service(id)?
        .talk
        .clone()
        .ok_or(tr("Conecte o Talk primeiro."))?;
    // Fora do lock: arquivo ou cofre do sistema.
    let saved = secrets::read(app, id)
        .filter(|s| matches(s, &account))
        .ok_or(tr("Conecte o Talk de novo neste computador."))?;
    Ok(Creds {
        account,
        password: saved.secret,
    })
}

fn matches(saved: &Saved, account: &TalkAccount) -> bool {
    saved.port == 0 && saved.host == account.server && saved.user == account.user
}

/// URL da API a partir do servidor e de pedaços de caminho (cada um
/// codificado: token e caminho de arquivo não escapam da pasta).
pub(crate) fn url(base: &str, fixed: &str, segments: &[&str]) -> Result<reqwest::Url, String> {
    let mut url = reqwest::Url::parse(&format!("{base}{fixed}")).map_err(|e| e.to_string())?;
    if !segments.is_empty() {
        url.path_segments_mut()
            .map_err(|_| tr("Endereço inválido.").to_string())?
            .pop_if_empty()
            .extend(segments);
    }
    Ok(url)
}

pub(crate) enum Fail {
    /// Senha de app recusada (revogada).
    Auth,
    Other(String),
}

impl From<Fail> for String {
    fn from(f: Fail) -> Self {
        match f {
            Fail::Auth => tr("O Nextcloud recusou o acesso. Conecte o Talk de novo.").into(),
            Fail::Other(e) => e,
        }
    }
}

pub(crate) fn net(e: reqwest::Error) -> Fail {
    Fail::Other(trf(
        "Sem conexão com o Nextcloud ({erro}).",
        // Sem a URL: ela tem o caminho do arquivo (spec 51, R33).
        &[("erro", &papeo_core::clip(&e.without_url().to_string(), 200))],
    ))
}

pub(crate) async fn send(
    c: &Creds,
    req: reqwest::RequestBuilder,
) -> Result<reqwest::Response, Fail> {
    let res = req
        .basic_auth(&c.account.user, Some(&c.password))
        .header("OCS-APIRequest", "true")
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(net)?;
    match res.status().as_u16() {
        401 => Err(Fail::Auth),
        _ => Ok(res),
    }
}

/// Pedido OCS que precisa dar certo; devolve o `data`.
pub(crate) async fn ocs(c: &Creds, req: reqwest::RequestBuilder) -> Result<Value, Fail> {
    let res = send(c, req).await?;
    let status = res.status();
    let body = res.bytes().await.map_err(net)?;
    if !status.is_success() {
        return Err(Fail::Other(trf(
            "O Nextcloud recusou o pedido ({codigo}).",
            &[("codigo", &status.as_u16().to_string())],
        )));
    }
    core::ocs_data(&body).ok_or_else(|| Fail::Other(tr("Resposta inesperada do Nextcloud.").into()))
}

pub(crate) fn check_token(token: &str) -> Result<(), String> {
    core::valid_token(token)
        .then_some(())
        .ok_or(tr("Conversa inválida.").into())
}

// ---------------------------------------------------------------------------
// Login Flow v2

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LoginResult {
    id: String,
    ok: bool,
    error: Option<String>,
}

/// Começa o login: abre a aprovação no navegador e espera a senha de app.
/// `site`: conecta só os arquivos e o Talk continua pelo site (spec 51,
/// P2); senão, a conta passa ao leitor do Talk.
pub async fn login(app: AppHandle, id: String, site: bool) -> Result<(), String> {
    let base = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        let service = inner.service(&id)?;
        if service.kind != ServiceKind::Nextcloud {
            return Err(tr("Esta conta não é do Nextcloud.").into());
        }
        core::talk_base(&service.url)
            .ok_or(tr("O endereço do Nextcloud precisa começar com https://."))?
    };
    // O sinal de cancelar vale desde já (cancelar durante o pedido inicial).
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let talks = app.state::<Talks>();
        let mut logins = talks.logins.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = logins.insert(id.clone(), cancel.clone()) {
            old.store(true, Ordering::SeqCst);
        }
    }
    let client = http()?;
    let res = client
        .post(format!("{base}/index.php/login/v2"))
        .send()
        .await
        .map_err(|e| String::from(net(e)))?;
    if !res.status().is_success() {
        return Err(tr("Este servidor não ofereceu o login do Nextcloud.").into());
    }
    let start: Value = res
        .json()
        .await
        .map_err(|_| tr("Resposta inesperada do Nextcloud."))?;
    let login = start["login"].as_str().unwrap_or_default().to_owned();
    let token = start["poll"]["token"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let endpoint = start["poll"]["endpoint"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    if token.is_empty()
        || !core::login_urls_ok(&base, &login, None)
        || !core::login_urls_ok(&base, &endpoint, None)
    {
        return Err(tr("O servidor mandou um login de outro endereço; nada foi aberto.").into());
    }
    if cancel.load(Ordering::SeqCst) {
        return Ok(());
    }
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(&login, None::<&str>)
        .map_err(|e| e.to_string())?;
    let app2 = app.clone();
    let wipes = crate::lock::wipes();
    tauri::async_runtime::spawn(async move {
        let result = wait_login(&app2, &id, &base, (&endpoint, &token), &cancel, wipes, site).await;
        {
            let talks = app2.state::<Talks>();
            let mut logins = talks.logins.lock().unwrap_or_else(|e| e.into_inner());
            if logins.get(&id).is_some_and(|c| Arc::ptr_eq(c, &cancel)) {
                logins.remove(&id);
            }
        }
        if cancel.load(Ordering::SeqCst) {
            return;
        }
        let (ok, error) = match result {
            Ok(()) => (true, None),
            Err(e) => (false, Some(e)),
        };
        let _ = app2.emit(LOGIN_EVENT, LoginResult { id, ok, error });
    });
    Ok(())
}

pub fn login_cancel(app: &AppHandle, id: &str) {
    let talks = app.state::<Talks>();
    let mut logins = talks.logins.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(cancel) = logins.remove(id) {
        cancel.store(true, Ordering::SeqCst);
    }
}

async fn wait_login(
    app: &AppHandle,
    id: &str,
    base: &str,
    // Endereço e token da espera do Login Flow v2.
    (endpoint, token): (&str, &str),
    cancel: &AtomicBool,
    wipes: u64,
    site: bool,
) -> Result<(), String> {
    let client = http()?;
    let body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("token", token)
        .finish();
    let until = Instant::now() + LOGIN_WAIT;
    let found = loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(String::new());
        }
        if Instant::now() >= until {
            return Err(tr("O login não foi aprovado a tempo. Tente de novo.").into());
        }
        let _ = tauri::async_runtime::spawn_blocking(|| std::thread::sleep(Duration::from_secs(2)))
            .await;
        let Ok(res) = client
            .post(endpoint)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(body.clone())
            .send()
            .await
        else {
            continue;
        };
        if res.status().as_u16() == 200 {
            let v: Value = res
                .json()
                .await
                .map_err(|_| tr("Resposta inesperada do Nextcloud."))?;
            break v;
        }
    };
    let server = found["server"].as_str().unwrap_or_default();
    let user = found["loginName"].as_str().unwrap_or_default().to_owned();
    let password = found["appPassword"].as_str().unwrap_or_default().to_owned();
    if !core::login_urls_ok(base, base, Some(server)) || user.is_empty() || password.is_empty() {
        return Err(tr("O servidor devolveu o login de outro endereço; nada foi salvo.").into());
    }
    // Id do usuário (WebDAV e autoria das mensagens).
    let mut creds = Creds {
        account: TalkAccount {
            server: base.to_owned(),
            user: user.clone(),
            uid: user.clone(),
            site,
        },
        password: password.clone(),
    };
    let me = ocs(
        &creds,
        client.get(url(base, "/ocs/v2.php/cloud/user", &[])?),
    )
    .await
    .map_err(String::from)?;
    if let Some(uid) = me["id"].as_str().filter(|u| !u.is_empty()) {
        creds.account.uid = uid.to_owned();
    }
    let account = creds
        .account
        .clone()
        .sanitized()
        .ok_or(tr("Resposta inesperada do Nextcloud."))?;
    let saved = Saved {
        host: account.server.clone(),
        port: 0,
        user: account.user.clone(),
        secret: password,
    };
    // Cancelado enquanto confirmava o usuário: a senha nova não fica valendo.
    if cancel.load(Ordering::SeqCst) {
        revoke(&creds).await;
        return Ok(());
    }
    // Conta antes da senha (como no e-mail): uma sincronização no meio não
    // apaga nada; sem a senha, só pede conectar de novo. Conferido sob o
    // lock, junto com a gravação: cancelado, app bloqueado, "Esqueci o PIN"
    // desde o começo do login ou conta removida, nada é gravado e a senha
    // de app criada no servidor é revogada.
    let state = app.state::<AppState>();
    let committed = state.update(|inner| {
        if cancel.load(Ordering::SeqCst) {
            return Ok(Err(String::new()));
        }
        if inner.locked || crate::lock::wipes() != wipes {
            return Ok(Err(tr(
                "O Papeo foi bloqueado durante o login. Desbloqueie e conecte de novo.",
            )
            .into()));
        }
        let service = inner.service_mut(id)?;
        if service.kind != ServiceKind::Nextcloud {
            return Ok(Err(tr("Esta conta não é do Nextcloud.").into()));
        }
        let previous = service.talk.replace(account.clone());
        // Só os arquivos: a conta fica onde estava (inclusive na tela de
        // conectar do leitor).
        if !site {
            inner.mail_setup.remove(id);
        }
        Ok(Ok(previous))
    });
    let previous = match committed {
        Ok(Ok(previous)) => previous,
        Ok(Err(why)) => {
            revoke(&creds).await;
            return if why.is_empty() { Ok(()) } else { Err(why) };
        }
        Err(err) => {
            revoke(&creds).await;
            return Err(err);
        }
    };
    // Reconectar (spec 51, R3): a senha de app anterior, se ainda existir no
    // servidor, é revogada depois que a nova estiver gravada.
    let old = previous.as_ref().and_then(|p| {
        secrets::read(app, id)
            .filter(|s| matches(s, p) && s.secret != saved.secret)
            .map(|s| Creds {
                account: p.clone(),
                password: s.secret,
            })
    });
    if let Err(err) = secrets::write(app, id, &saved) {
        let _ = state.update(|inner| {
            inner.service_mut(id)?.talk = previous;
            Ok(())
        });
        revoke(&creds).await;
        return Err(err);
    }
    // A senha é gravada fora do lock: uma limpeza ("Esqueci o PIN", conta
    // removida) que veio no meio já passou pelo cofre. Ela sai de novo.
    // (Outra conta do Talk gravada depois, por um login mais novo, fica.)
    let orphan =
        crate::lock::wipes() != wipes || !state.lock().service(id).is_ok_and(|s| s.talk.is_some());
    if orphan {
        let _ = secrets::delete(app, id);
        revoke(&creds).await;
        return Err(
            tr("O Papeo foi bloqueado durante o login. Desbloqueie e conecte de novo.").into(),
        );
    }
    if let Some(old) = old {
        tauri::async_runtime::spawn(async move { revoke(&old).await });
    }
    // Outra conta no lugar da anterior: as etiquetas dela saem (spec 60, R7).
    let owner = crate::talk_labels::owner_of;
    if let Some(p) = previous.as_ref().filter(|p| owner(p) != owner(&account)) {
        // Conta gravada antes de haver o id do usuário (valia o nome de
        // login): mesmo servidor e mesmo login, é a mesma pessoa.
        let same = p.uid == p.user && p.server == account.server && p.user == account.user;
        crate::talk_labels::account_changed(app, id, same.then(|| owner(p)));
    }
    // Site numa janela separada vira leitor: volta à principal (spec 32).
    // Só os arquivos (spec 51, P2): o site continua onde está.
    if !site {
        crate::detach::attach_quiet(app, id);
    }
    restart(app, id);
    Ok(())
}

/// Desconecta: revoga a senha de app (melhor esforço) e esquece a conta.
pub async fn logout(app: AppHandle, id: String) -> Result<(), String> {
    // Envios de arquivos desta conta param (spec 51, R12).
    crate::cloud::cancel_transfers(&app, Some(&id));
    crate::cloud_work::cancel_account(&app, Some(&id));
    // Leitor numa janela separada: volta à principal (spec 32). Conectada
    // só para os arquivos: o site continua onde está.
    let reader = app
        .state::<AppState>()
        .lock()
        .service(&id)
        .is_ok_and(|s| s.talk_reader());
    if reader {
        crate::detach::attach_quiet(&app, &id);
    }
    if let Ok(c) = creds(&app, &id) {
        revoke(&c).await;
    }
    app.state::<AppState>().update(|inner| {
        let was_reader = inner.service_mut(&id)?.talk.take().is_some_and(|t| !t.site);
        // Continua no leitor, na tela de conectar (não volta para o site).
        // Conectada só para os arquivos: o Talk segue pelo site.
        if was_reader {
            inner.mail_setup.insert(id.clone());
        }
        Ok(())
    })?;
    sync(&app);
    // As etiquetas da conta que saiu somem com ela (spec 60, R7).
    crate::talk_labels::forget(&app, &id);
    secrets::delete(&app, &id)
}

/// Conta removida: revoga a senha de app (em segundo plano).
pub fn forget_remote(app: &AppHandle, id: &str) {
    // Login em andamento da conta removida não grava nada ao terminar.
    login_cancel(app, id);
    if let Ok(c) = creds(app, id) {
        tauri::async_runtime::spawn(async move { revoke(&c).await });
    }
}

/// Credenciais para revogar depois ("Esqueci o PIN"): lidas antes de o
/// cofre ser apagado; a revogação (rede) nunca segura a limpeza local.
pub(crate) struct Revoke(Creds);

pub(crate) fn revoke_later_of(app: &AppHandle, id: &str) -> Option<Revoke> {
    creds(app, id).ok().map(Revoke)
}

/// Revoga em segundo plano, melhor esforço (sem rede, a senha de app
/// continua válida no servidor, mas o Papeo já não a tem).
pub(crate) fn revoke_all(list: Vec<Revoke>) {
    if list.is_empty() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        for Revoke(c) in list {
            revoke(&c).await;
        }
    });
}

/// Esquece o que o Talk guarda só na memória (fotos e miniaturas) e
/// cancela logins em andamento.
pub(crate) fn forget_memory(app: &AppHandle) {
    clear_recent(app);
    crate::talk_labels::drop_all(app);
    let Some(talks) = app.try_state::<Talks>() else {
        return;
    };
    talks
        .images
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    for (_, cancel) in talks
        .logins
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .drain()
    {
        cancel.store(true, Ordering::SeqCst);
    }
}

async fn revoke(c: &Creds) {
    let Ok(client) = http() else { return };
    if let Ok(u) = url(&c.account.server, "/ocs/v2.php/core/apppassword", &[]) {
        let _ = send(c, client.delete(u)).await;
    }
}

// ---------------------------------------------------------------------------
// Conversas e mensagens

async fn rooms_of(c: &Creds) -> Result<Vec<Room>, Fail> {
    let client = http().map_err(Fail::Other)?;
    let u = url(
        &c.account.server,
        "/ocs/v2.php/apps/spreed/api/v4/room",
        &[],
    )
    .map_err(Fail::Other)?;
    let data = ocs(c, client.get(u)).await?;
    Ok(core::parse_rooms(&data, &c.account.uid))
}

pub(crate) fn clear_recent(app: &AppHandle) {
    if let Some(talks) = app.try_state::<Talks>() {
        talks
            .recent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

fn begin_fetch(app: &AppHandle, generation: u64) -> Fetch {
    app.state::<Talks>()
        .recent
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .begin(generation, Instant::now())
}

/// Não pega o mutex das amostras junto com o estado nem atravessa o HTTP.
fn reader_scope(app: &AppHandle, id: &str) -> Option<(Scope, u64)> {
    let state = app.state::<AppState>();
    let inner = state.lock();
    let s = inner.service(id).ok()?;
    if inner.locked
        || !s.talk_reader()
        || !inner.reader(id)
        || !inner.current_mode().allows(s.context)
    {
        return None;
    }
    Some((Scope::of(s), inner.talk.get(id)?.generation))
}

fn deliver_rooms(app: &AppHandle, id: &str, generation: u64, fetch: Fetch, rooms: &[Room]) -> bool {
    let Some((scope, current)) = reader_scope(app, id) else {
        return false;
    };
    if current != generation {
        return false;
    }
    let result = app
        .state::<Talks>()
        .recent
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .accept(id, fetch, rooms, Instant::now());
    match result {
        Outcome::Obsolete => return false,
        Outcome::Unchanged => return true,
        Outcome::Publish => {}
    }
    let payload =
        serde_json::json!({ "id": id, "owner": &scope, "generation": generation, "rooms": rooms });
    if reader_scope(app, id) != Some((scope, generation)) {
        return false;
    }
    let _ = app.emit_to(crate::state::UI_WEBVIEW, ROOMS_EVENT, &payload);
    let _ = app.emit_to(
        format!("{}{id}", crate::detach::READER_PREFIX).as_str(),
        ROOMS_EVENT,
        &payload,
    );
    true
}

pub async fn rooms(
    app: AppHandle,
    scope: Scope,
    generation: u64,
    recent: bool,
) -> Result<Vec<Room>, String> {
    let invalid = || tr("Conta inválida.").to_owned();
    let id = &scope.id;
    let (owner, current_generation) = reader_scope(&app, id).ok_or_else(invalid)?;
    if owner != scope || generation != current_generation {
        return Err(invalid());
    }
    let fetch = begin_fetch(&app, generation);
    let latest = || {
        app.state::<Talks>()
            .recent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id, fetch, Instant::now())
            .map(<[Room]>::to_vec)
    };
    let current = || reader_scope(&app, id).is_some_and(|(s, g)| s == scope && g == generation);
    if recent {
        if let Some(rooms) = latest() {
            if !current() {
                return Err(invalid());
            }
            return Ok(rooms);
        }
    }
    let c = creds(&app, id)?;
    if !current() {
        return Err(invalid());
    }
    let result = rooms_of(&c).await;
    if !current() {
        return Err(invalid());
    }
    match result {
        Ok(rooms) if deliver_rooms(&app, id, generation, fetch, &rooms) => Ok(rooms),
        Ok(_) => latest().filter(|_| current()).ok_or_else(invalid),
        Err(Fail::Auth) => {
            mark_auth(&app, id);
            Err(Fail::Auth.into())
        }
        Err(e) => Err(e.into()),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chunk {
    pub messages: Vec<Message>,
    /// Maior id visto (escondidas inclusive), para a próxima espera.
    pub last: i64,
    /// Menor id visto, para pedir as anteriores.
    pub first: i64,
    /// Pode haver anteriores.
    pub more: bool,
}

const CHUNK: usize = 50;

fn chunk(data: &Value, uid: &str) -> Chunk {
    let ids: Vec<i64> = data
        .as_array()
        .map(|a| a.iter().filter_map(|m| m["id"].as_i64()).collect())
        .unwrap_or_default();
    Chunk {
        messages: core::parse_messages(data, uid),
        last: core::last_id(data),
        first: ids.iter().copied().min().unwrap_or(0),
        more: ids.len() >= CHUNK,
    }
}

/// As últimas mensagens, ou as anteriores a `before`.
pub async fn messages(
    app: AppHandle,
    scope: Scope,
    generation: u64,
    token: String,
    before: Option<i64>,
) -> Result<Chunk, String> {
    let id = &scope.id;
    let check = || -> Result<(), String> {
        reader_scope(&app, id)
            .filter(|(owner, current)| owner == &scope && *current == generation)
            .map(|_| ())
            .ok_or_else(|| tr("Conta inválida.").to_string())
    };
    check_token(&token)?;
    check()?;
    let c = creds(&app, id)?;
    check()?;
    let client = http()?;
    let mut u = url(
        &c.account.server,
        "/ocs/v2.php/apps/spreed/api/v1/chat",
        &[&token],
    )?;
    {
        let mut q = u.query_pairs_mut();
        q.append_pair("lookIntoFuture", "0")
            .append_pair("limit", &CHUNK.to_string())
            .append_pair("setReadMarker", "0");
        if let Some(before) = before.filter(|b| *b > 0) {
            q.append_pair("lastKnownMessageId", &before.to_string());
        }
    }
    let res = send(&c, client.get(u)).await.map_err(String::from)?;
    check()?;
    if res.status().as_u16() == 304 {
        return Ok(Chunk {
            messages: Vec::new(),
            last: 0,
            first: 0,
            more: false,
        });
    }
    let status = res.status();
    let body = res.bytes().await.map_err(|e| String::from(net(e)))?;
    if !status.is_success() {
        return Err(trf(
            "O Nextcloud recusou o pedido ({codigo}).",
            &[("codigo", &status.as_u16().to_string())],
        ));
    }
    let data = core::ocs_data(&body).ok_or(tr("Resposta inesperada do Nextcloud."))?;
    // Etiquetas (spec 60, R6): a apagada perde a cópia, a editada atualiza.
    check()?;
    crate::talk_labels::seen(&app, id, &token, &data, &c.account);
    let result = chunk(&data, &c.account.uid);
    check()?;
    Ok(result)
}

/// Espera (até 30 s) mensagens depois de `after`.
pub async fn wait(app: AppHandle, id: String, token: String, after: i64) -> Result<Chunk, String> {
    check_token(&token)?;
    let c = creds(&app, &id)?;
    let client = http()?;
    let mut u = url(
        &c.account.server,
        "/ocs/v2.php/apps/spreed/api/v1/chat",
        &[&token],
    )?;
    u.query_pairs_mut()
        .append_pair("lookIntoFuture", "1")
        .append_pair("timeout", "30")
        .append_pair("limit", "100")
        .append_pair("setReadMarker", "0")
        .append_pair("lastKnownMessageId", &after.max(0).to_string());
    let res = send(&c, client.get(u).timeout(Duration::from_secs(45)))
        .await
        .map_err(String::from)?;
    if res.status().as_u16() == 304 {
        return Ok(Chunk {
            messages: Vec::new(),
            last: after,
            first: after,
            more: false,
        });
    }
    let status = res.status();
    let body = res.bytes().await.map_err(|e| String::from(net(e)))?;
    if !status.is_success() {
        return Err(trf(
            "O Nextcloud recusou o pedido ({codigo}).",
            &[("codigo", &status.as_u16().to_string())],
        ));
    }
    let data = core::ocs_data(&body).ok_or(tr("Resposta inesperada do Nextcloud."))?;
    crate::talk_labels::seen(&app, &id, &token, &data, &c.account);
    let mut out = chunk(&data, &c.account.uid);
    out.last = out.last.max(after);
    Ok(out)
}

pub async fn send_message(
    app: AppHandle,
    id: String,
    token: String,
    text: String,
    reply_to: Option<i64>,
) -> Result<Option<Message>, String> {
    check_token(&token)?;
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if text.chars().count() > 32_000 {
        return Err(tr("Mensagem longa demais.").into());
    }
    let c = creds(&app, &id)?;
    let client = http()?;
    let req = chat_post(&client, &c, &token, text, reply_to)?;
    let data = ocs(&c, req).await.map_err(String::from)?;
    Ok(
        core::parse_messages(&Value::Array(vec![data]), &c.account.uid)
            .into_iter()
            .next(),
    )
}

/// Pedido de envio de mensagem para a sala `token` (leitor e resposta
/// rápida usam o mesmo).
fn chat_post(
    client: &reqwest::Client,
    c: &Creds,
    token: &str,
    text: &str,
    reply_to: Option<i64>,
) -> Result<reqwest::RequestBuilder, String> {
    let u = url(
        &c.account.server,
        "/ocs/v2.php/apps/spreed/api/v1/chat",
        &[token],
    )?;
    let mut body = serde_json::json!({ "message": text });
    if let Some(r) = reply_to.filter(|r| *r > 0) {
        body["replyTo"] = r.into();
    }
    Ok(client.post(u).json(&body))
}

/// Por que a resposta rápida pelo Talk não saiu (spec 43, R8–R9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickFail {
    /// Senha de app recusada ou ausente neste computador: reconectar.
    Auth,
    /// Servidor fora ou sem rede: nada foi enviado.
    Down,
    /// O servidor recusou a mensagem.
    Refused,
    /// Sem resposta no prazo: pode ter saído (não tentar de novo).
    Unsure,
}

/// Prazo da resposta rápida pelo Talk (spec 03, R5).
pub const QUICK_TIMEOUT: Duration = Duration::from_secs(40);

/// Envia a resposta rápida, sem citação, e marca a sala como lida até ela
/// (spec 43, R7). O texto só vai ao servidor da conta, em `https:`.
pub async fn quick_reply(
    app: &AppHandle,
    id: &str,
    token: &str,
    text: &str,
) -> Result<(), QuickFail> {
    check_token(token).map_err(|_| QuickFail::Refused)?;
    // Sem a conta, sem a senha ou com outra conta no cofre: reconectar.
    let c = creds(app, id).map_err(|_| QuickFail::Auth)?;
    let client = http().map_err(|_| QuickFail::Down)?;
    let posted = post_quick(&client, &c, token, text, QUICK_TIMEOUT).await?;
    if let Some(last) = posted {
        // Marcar como lida é um extra: a mensagem já saiu.
        if let Ok(u) = url(
            &c.account.server,
            "/ocs/v2.php/apps/spreed/api/v1/chat",
            &[token, "read"],
        ) {
            let _ = ocs(
                &c,
                client
                    .post(u)
                    .timeout(Duration::from_secs(15))
                    .json(&serde_json::json!({ "lastReadMessage": last })),
            )
            .await;
        }
    }
    Ok(())
}

/// O envio em si, com prazo: devolve o id da mensagem criada.
async fn post_quick(
    client: &reqwest::Client,
    c: &Creds,
    token: &str,
    text: &str,
    timeout: Duration,
) -> Result<Option<i64>, QuickFail> {
    let req = chat_post(client, c, token, text, None)
        .map_err(|_| QuickFail::Refused)?
        .timeout(timeout);
    let res = req
        .basic_auth(&c.account.user, Some(&c.password))
        .header("OCS-APIRequest", "true")
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| {
            // Só a falha ao conectar garante que nada saiu; o resto (prazo,
            // conexão derrubada depois do envio) pode ter valido.
            if e.is_connect() {
                QuickFail::Down
            } else {
                QuickFail::Unsure
            }
        })?;
    let status = res.status().as_u16();
    if status == 401 {
        return Err(QuickFail::Auth);
    }
    // A resposta começou a chegar e parou: o pedido pode ter valido.
    let body = res.bytes().await.map_err(|_| QuickFail::Unsure)?;
    // 5xx (proxy com 502/504 inclusive): o Nextcloud pode ter gravado.
    if status >= 500 {
        return Err(QuickFail::Unsure);
    }
    if !(200..300).contains(&status) {
        return Err(QuickFail::Refused);
    }
    Ok(core::ocs_data(&body).and_then(|d| d.get("id").and_then(Value::as_i64)))
}

pub async fn mark_read(app: AppHandle, id: String, token: String, last: i64) -> Result<(), String> {
    check_token(&token)?;
    let c = creds(&app, &id)?;
    let client = http()?;
    let u = url(
        &c.account.server,
        "/ocs/v2.php/apps/spreed/api/v1/chat",
        &[&token, "read"],
    )?;
    ocs(
        &c,
        client
            .post(u)
            .json(&serde_json::json!({ "lastReadMessage": last })),
    )
    .await
    .map_err(String::from)?;
    Ok(())
}

pub async fn react(
    app: AppHandle,
    id: String,
    token: String,
    message: i64,
    emoji: String,
    on: bool,
) -> Result<(), String> {
    check_token(&token)?;
    if emoji.is_empty() || emoji.chars().count() > 8 || emoji.chars().any(char::is_control) {
        return Err(tr("Reação inválida.").into());
    }
    let c = creds(&app, &id)?;
    let client = http()?;
    let u = url(
        &c.account.server,
        "/ocs/v2.php/apps/spreed/api/v1/reaction",
        &[&token, &message.to_string()],
    )?;
    let body = serde_json::json!({ "reaction": emoji });
    let req = if on {
        client.post(u).json(&body)
    } else {
        client.delete(u).json(&body)
    };
    ocs(&c, req).await.map_err(String::from)?;
    Ok(())
}

pub async fn mentions(
    app: AppHandle,
    id: String,
    token: String,
    search: String,
) -> Result<Vec<Mention>, String> {
    check_token(&token)?;
    let c = creds(&app, &id)?;
    let client = http()?;
    let mut u = url(
        &c.account.server,
        "/ocs/v2.php/apps/spreed/api/v1/chat",
        &[&token, "mentions"],
    )?;
    u.query_pairs_mut()
        .append_pair("search", &papeo_core::clip(search.trim(), 100))
        .append_pair("limit", "10");
    let data = ocs(&c, client.get(u)).await.map_err(String::from)?;
    Ok(core::parse_mentions(&data))
}

// ---------------------------------------------------------------------------
// Imagens e arquivos

fn remember_image(app: &AppHandle, key: String, data: String) {
    let talks = app.state::<Talks>();
    let mut images = talks.images.lock().unwrap_or_else(|e| e.into_inner());
    let used: usize = images.values().map(String::len).sum();
    if images.len() >= CACHE_MAX || used + data.len() > CACHE_BYTES {
        images.clear();
    }
    images.insert(key, data);
}

fn cached_image(app: &AppHandle, key: &str) -> Option<String> {
    let talks = app.state::<Talks>();
    let images = talks.images.lock().unwrap_or_else(|e| e.into_inner());
    images.get(key).cloned()
}

/// Corpo da resposta lido aos pedaços, parando no teto: sem tamanho
/// anunciado (ou mentindo), nunca carrega mais que `max` na memória.
/// `None` = maior que o teto.
async fn read_capped(mut res: reqwest::Response, max: usize) -> Result<Option<Vec<u8>>, String> {
    if res.content_length().is_some_and(|n| n > max as u64) {
        return Ok(None);
    }
    let mut out = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|e| String::from(net(e)))? {
        if out.len() + chunk.len() > max {
            return Ok(None);
        }
        out.extend_from_slice(&chunk);
    }
    Ok(Some(out))
}

/// Imagem pequena como `data:` (só tipos de imagem, com teto).
async fn image(c: &Creds, u: reqwest::Url) -> Result<Option<String>, String> {
    let client = http()?;
    let res = send(c, client.get(u)).await.map_err(String::from)?;
    if !res.status().is_success() {
        return Ok(None);
    }
    let mime = res
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(|v| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    if !matches!(
        mime.as_str(),
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/svg+xml"
    ) {
        return Ok(None);
    }
    let Some(bytes) = read_capped(res, IMAGE_MAX).await? else {
        return Ok(None);
    };
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(Some(format!("data:{mime};base64,{data}")))
}

/// Foto da conversa (`version` muda quando a foto muda).
pub async fn avatar(
    app: AppHandle,
    id: String,
    token: String,
    version: String,
) -> Result<Option<String>, String> {
    check_token(&token)?;
    let key = format!("a\u{0}{id}\u{0}{token}\u{0}{version}");
    if let Some(hit) = cached_image(&app, &key) {
        return Ok(Some(hit));
    }
    let wipes = crate::lock::wipes();
    let c = creds(&app, &id)?;
    let u = url(
        &c.account.server,
        "/ocs/v2.php/apps/spreed/api/v1/room",
        &[&token, "avatar"],
    )?;
    let found = image(&c, u).await?;
    if !still_valid(&app, &id, &c, wipes) {
        return Ok(None);
    }
    if let Some(data) = &found {
        remember_image(&app, key, data.clone());
    }
    Ok(found)
}

/// Miniatura de um arquivo compartilhado.
pub async fn preview(app: AppHandle, id: String, file: String) -> Result<Option<String>, String> {
    if file.is_empty() || file.len() > 20 || !file.bytes().all(|b| b.is_ascii_digit()) {
        return Err(tr("Arquivo inválido.").into());
    }
    let key = format!("p\u{0}{id}\u{0}{file}");
    if let Some(hit) = cached_image(&app, &key) {
        return Ok(Some(hit));
    }
    let wipes = crate::lock::wipes();
    let c = creds(&app, &id)?;
    let mut u = url(&c.account.server, "/index.php/core/preview", &[])?;
    u.query_pairs_mut()
        .append_pair("fileId", &file)
        .append_pair("x", "480")
        .append_pair("y", "480")
        .append_pair("a", "1");
    let found = image(&c, u).await?;
    if !still_valid(&app, &id, &c, wipes) {
        return Ok(None);
    }
    if let Some(data) = &found {
        remember_image(&app, key, data.clone());
    }
    Ok(found)
}

/// O pedido iniciado com `c` ainda vale: nenhuma recuperação do PIN desde
/// o começo, app desbloqueado e a mesma conta do Talk configurada (não
/// removida nem trocada). Senão, o resultado é descartado: miniatura não
/// volta à memória e arquivo não abre nem vai para Downloads.
pub(crate) fn still_valid(app: &AppHandle, id: &str, c: &Creds, wipes: u64) -> bool {
    if crate::lock::wipes() != wipes {
        return false;
    }
    let state = app.state::<AppState>();
    let inner = state.lock();
    !inner.locked
        && inner
            .service(id)
            .ok()
            .and_then(|s| s.talk.as_ref())
            .is_some_and(|t| {
                t.server == c.account.server && t.user == c.account.user && t.uid == c.account.uid
            })
}

pub(crate) fn dav_url(c: &Creds, path: &str) -> Result<reqwest::Url, String> {
    if !core::valid_path(path) {
        return Err(tr("Arquivo inválido.").into());
    }
    let mut segments: Vec<&str> = vec![&c.account.uid];
    segments.extend(path.split('/').filter(|p| !p.is_empty()));
    url(&c.account.server, "/remote.php/dav/files", &segments)
}

/// Baixa um arquivo da conversa e abre na visualização (`open`) ou salva
/// em Downloads. Devolve o caminho salvo, ou vazio se abriu.
pub async fn file(
    app: AppHandle,
    id: String,
    path: String,
    name: String,
    open: bool,
) -> Result<String, String> {
    let wipes = crate::lock::wipes();
    let c = creds(&app, &id)?;
    let client = http()?;
    let u = dav_url(&c, &path)?;
    let res = send(&c, client.get(u).timeout(Duration::from_secs(600)))
        .await
        .map_err(String::from)?;
    if !res.status().is_success() {
        return Err(trf(
            "O Nextcloud recusou o pedido ({codigo}).",
            &[("codigo", &res.status().as_u16().to_string())],
        ));
    }
    if res.content_length().is_some_and(|n| n > FILE_MAX as u64) {
        return Err(tr("Arquivo grande demais para abrir pelo Papeo.").into());
    }
    let name = if name.trim().is_empty() {
        path.rsplit('/').next().unwrap_or("arquivo").to_owned()
    } else {
        name
    };
    // Aos pedaços num arquivo temporário (nunca o arquivo inteiro na
    // memória); o destino só recebe o arquivo completo.
    let dir = crate::attachment::transfer_dir(&app).ok_or(tr("Não foi possível abrir o anexo."))?;
    let part = dir.join("download.part");
    let cleanup = |dir: &std::path::Path| {
        let _ = std::fs::remove_dir_all(dir);
    };
    if let Err(err) = stream_to(res, &part, FILE_MAX).await {
        cleanup(&dir);
        return Err(err);
    }
    let result = tauri::async_runtime::spawn_blocking(move || {
        let result = (|| {
            // Baixou depois de bloquear, de remover a conta ou de "Esqueci o
            // PIN": não abre nem salva (o temporário sai abaixo).
            if !still_valid(&app, &id, &c, wipes) {
                return Err(tr("A conta mudou durante o download. Tente de novo.").to_owned());
            }
            if open && crate::attachment::show_file(&app, &id, &name, &part)? {
                return Ok(String::new());
            }
            let downloads = crate::downloads::downloads_dir(&app);
            let fail =
                |e: std::io::Error| trf("Não deu para salvar o anexo ({erro}).", &[("erro", &e)]);
            std::fs::create_dir_all(&downloads).map_err(fail)?;
            let (target, file) = papeo_core::create_unique(
                &downloads,
                &papeo_core::safe_file_name(&name),
                &crate::downloads::reserved(&app),
            )
            .map_err(fail)?;
            drop(file);
            if let Err(e) = crate::attachment::move_file(&part, &target) {
                let _ = std::fs::remove_file(&target);
                return Err(fail(e));
            }
            crate::mailbox::mark_downloaded(&target);
            Ok(target.to_string_lossy().into_owned())
        })();
        cleanup(&dir);
        result
    })
    .await
    .map_err(|e| e.to_string())?;
    result
}

/// Grava a resposta em `path` aos pedaços, até `max` bytes (mais que isso:
/// erro, e o arquivo parcial fica para quem chamou apagar).
async fn stream_to(
    mut res: reqwest::Response,
    path: &std::path::Path,
    max: usize,
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    // Disco assíncrono: o executor não para enquanto grava (até 200 MB).
    let file = tokio::fs::File::create(path)
        .await
        .map_err(|e| e.to_string())?;
    let mut file = tokio::io::BufWriter::new(file);
    let mut size = 0usize;
    while let Some(chunk) = res.chunk().await.map_err(|e| String::from(net(e)))? {
        size += chunk.len();
        if size > max {
            return Err(tr("Arquivo grande demais para abrir pelo Papeo.").into());
        }
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
    }
    file.flush().await.map_err(|e| e.to_string())?;
    file.into_inner()
        .sync_all()
        .await
        .map_err(|e| e.to_string())
}

/// Transcreve neste computador um arquivo de áudio de uma mensagem (spec
/// 59, R1): baixa para a memória, até o limite do motor, e entrega ao
/// processo de transcrição. O texto volta só para quem pediu (`who`: a
/// janela e o número do pedido).
pub async fn transcribe(
    app: AppHandle,
    who: crate::speech::Ticket,
    id: String,
    path: String,
) -> Result<String, String> {
    const MAX: usize = papeo_speech::MAX_BYTES;
    let wipes = crate::lock::wipes();
    let c = creds(&app, &id)?;
    let fetch = {
        let c = c.clone();
        async move {
            let client = http()?;
            let u = dav_url(&c, &path)?;
            let mut res = send(&c, client.get(u).timeout(Duration::from_secs(600)))
                .await
                .map_err(String::from)?;
            if !res.status().is_success() {
                return Err(trf(
                    "O Nextcloud recusou o pedido ({codigo}).",
                    &[("codigo", &res.status().as_u16().to_string())],
                ));
            }
            if res.content_length().is_some_and(|n| n > MAX as u64) {
                return Err(crate::speech::too_big());
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = res.chunk().await.map_err(|e| String::from(net(e)))? {
                if bytes.len() + chunk.len() > MAX {
                    return Err(crate::speech::too_big());
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(bytes)
        }
    };
    // Bloqueou, a conta saiu ou mudou, ou "Esqueci o PIN": encerra (R8).
    // A conferência só precisa da conta: a senha sai da memória aqui (a
    // cópia que baixa o arquivo vai embora com o download).
    let stop = {
        let (app, id) = (app.clone(), id.clone());
        let Creds { account, password } = c;
        drop(password);
        let account = Creds {
            account,
            password: String::new(),
        };
        move || !still_valid(&app, &id, &account, wipes)
    };
    crate::speech::transcribe_for(&app, who, fetch, stop).await
}

/// Tamanho de cada pedaço lido do disco no envio de arquivo.
const UPLOAD_CHUNK: usize = 256 * 1024;

/// Pedaços de `file` com exatamente `size` bytes. Se o arquivo terminar antes
/// ou tiver mais que isso (mudou depois de medido), o fluxo termina com erro
/// e marca `changed`: nada é truncado em silêncio nem passa do limite medido.
/// O último pedaço só sai depois de conferir que o arquivo acaba nele: com
/// `Content-Length`, o servidor nunca recebe o corpo completo de um arquivo
/// que cresceu (não chega a gravar um arquivo de bytes misturados).
pub(crate) fn file_chunks(
    file: tokio::fs::File,
    size: u64,
    changed: Arc<AtomicBool>,
) -> impl futures_util::Stream<Item = std::io::Result<bytes::Bytes>> + Send + 'static {
    use tokio::io::AsyncReadExt;
    futures_util::stream::unfold(Some((file, 0u64)), move |state| {
        let changed = changed.clone();
        async move {
            let (mut file, sent) = state?;
            let fail = |changed: &AtomicBool| {
                changed.store(true, Ordering::Relaxed);
                Some((Err(std::io::Error::other("arquivo mudou")), None))
            };
            let left = size - sent;
            if left == 0 {
                // Arquivo vazio medido: confere que continua vazio.
                let mut one = [0u8; 1];
                return match file.read(&mut one).await {
                    Ok(0) => None,
                    Ok(_) => fail(&changed),
                    Err(e) => Some((Err(e), None)),
                };
            }
            let want = left.min(UPLOAD_CHUNK as u64) as usize;
            let last = want as u64 == left;
            // No último, um byte a mais: se vier, o arquivo cresceu.
            let mut buf = vec![0u8; want + usize::from(last)];
            let mut got = 0;
            while got < buf.len() {
                match file.read(&mut buf[got..]).await {
                    Ok(0) => break,
                    Ok(n) => got += n,
                    Err(e) => return Some((Err(e), None)),
                }
            }
            if got != want {
                return fail(&changed);
            }
            buf.truncate(want);
            let next = (!last).then_some((file, sent + want as u64));
            Some((Ok(bytes::Bytes::from(buf)), next))
        }
    })
}

/// Envia um arquivo do computador: grava na pasta de anexos do Talk da
/// pessoa e compartilha na conversa.
pub async fn upload(app: AppHandle, id: String, token: String, path: String) -> Result<(), String> {
    let local = std::path::PathBuf::from(&path);
    let name = local
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or(tr("Escolha um arquivo."))?;
    upload_file(app, id, token, local, &name).await
}

/// Cabeçalho de `talk_upload_bytes`.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BytesHead {
    id: String,
    token: String,
    name: String,
}

/// Envia bytes colados ou arrastados (spec 29, R18): vão para um temporário
/// do Papeo e seguem pelo mesmo envio de um arquivo do computador. O corpo
/// traz o cabeçalho (conta, conversa, nome) e o arquivo, como em
/// `wa_upload_bytes`.
pub async fn upload_bytes(app: AppHandle, body: &[u8]) -> Result<(), String> {
    let (head, data): (BytesHead, _) =
        crate::whatsapp::split_upload(body).ok_or(tr("Arquivo não encontrado."))?;
    check_token(&head.token)?;
    if data.is_empty() {
        return Err(tr("Arquivo não encontrado.").into());
    }
    if data.len() as u64 > UPLOAD_MAX {
        return Err(tr("Arquivo grande demais (até 100 MB).").into());
    }
    let dir =
        crate::attachment::transfer_dir(&app).ok_or(tr("Não foi possível enviar o arquivo."))?;
    let local = dir.join("envio.part");
    let result = match tokio::fs::write(&local, data).await {
        Ok(()) => upload_file(app, head.id, head.token, local, &head.name).await,
        Err(e) => Err(e.to_string()),
    };
    let _ = tokio::fs::remove_dir_all(&dir).await;
    result
}

/// Envia o arquivo `local` com o nome `name` (limpo aqui).
async fn upload_file(
    app: AppHandle,
    id: String,
    token: String,
    local: std::path::PathBuf,
    name: &str,
) -> Result<(), String> {
    check_token(&token)?;
    let meta = tokio::fs::metadata(&local)
        .await
        .map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err(tr("Escolha um arquivo.").into());
    }
    if meta.len() > UPLOAD_MAX {
        return Err(tr("Arquivo grande demais (até 100 MB).").into());
    }
    let name = papeo_core::safe_file_name(name);
    // O arquivo vai do disco aos pedaços (sem carregá-lo na memória); cada
    // tentativa de nome reabre o arquivo e manda exatamente `size` bytes.
    let size = meta.len();
    let c = creds(&app, &id)?;
    let client = http()?;
    // Pasta de anexos escolhida no Talk (padrão "/Talk").
    let caps = ocs(
        &c,
        client.get(url(
            &c.account.server,
            "/ocs/v2.php/cloud/capabilities",
            &[],
        )?),
    )
    .await
    .map_err(String::from)?;
    let folder = caps["capabilities"]["spreed"]["config"]["attachments"]["folder"]
        .as_str()
        .unwrap_or("/Talk")
        .trim_matches('/')
        .to_owned();
    let folder = if folder.is_empty() || !core::valid_path(&folder) {
        "Talk".to_owned()
    } else {
        folder
    };
    // Cria a pasta (já existir não é erro).
    let _ = send(
        &c,
        client.request(
            reqwest::Method::from_bytes(b"MKCOL").expect("método válido"),
            dav_url(&c, &folder)?,
        ),
    )
    .await;
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_owned(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    let mut stored = None;
    for n in 1..=20 {
        let candidate = if n == 1 {
            name.clone()
        } else {
            format!("{stem} ({n}){ext}")
        };
        let target = format!("{folder}/{candidate}");
        let file = tokio::fs::File::open(&local)
            .await
            .map_err(|e| e.to_string())?;
        let changed = Arc::new(AtomicBool::new(false));
        let body = reqwest::Body::wrap_stream(file_chunks(file, size, changed.clone()));
        // Nunca sobrescreve um arquivo da pessoa. Com `Content-Length`, um
        // envio interrompido (arquivo mudou no meio) não vira arquivo no
        // servidor.
        let res = send(
            &c,
            client
                .put(dav_url(&c, &target)?)
                .header("If-None-Match", "*")
                .header(reqwest::header::CONTENT_LENGTH, size)
                .timeout(Duration::from_secs(600))
                .body(body),
        )
        .await;
        if changed.load(Ordering::Relaxed) {
            return Err(tr("O arquivo mudou durante o envio; tente de novo.").into());
        }
        let res = res.map_err(String::from)?;
        match res.status().as_u16() {
            201 | 204 => {
                stored = Some(target);
                break;
            }
            412 => continue,
            code => {
                return Err(trf(
                    "O Nextcloud recusou o pedido ({codigo}).",
                    &[("codigo", &code.to_string())],
                ))
            }
        }
    }
    let stored = stored.ok_or(tr("Já há arquivos demais com esse nome na pasta do Talk."))?;
    let share = serde_json::json!({
        "shareType": 10,
        "shareWith": token,
        "path": format!("/{stored}"),
    });
    ocs(
        &c,
        client
            .post(url(
                &c.account.server,
                "/ocs/v2.php/apps/files_sharing/api/v1/shares",
                &[],
            )?)
            .json(&share),
    )
    .await
    .map_err(String::from)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Vigia: contador e avisos

fn set_live(
    app: &AppHandle,
    id: &str,
    generation: u64,
    status: Option<MailStatus>,
    unread: Option<u32>,
) {
    let changed = {
        let state = app.state::<AppState>();
        let mut inner = state.lock();
        match inner.talk.get_mut(id) {
            Some(live) if live.generation == generation => {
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
            _ => false,
        }
    };
    if changed {
        publish(app);
    }
}

/// Senha recusada fora do vigia (num comando): marca para conectar de novo.
fn mark_auth(app: &AppHandle, id: &str) {
    let generation = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        inner.talk.get(id).map(|l| l.generation)
    };
    if let Some(g) = generation {
        set_live(app, id, g, Some(MailStatus::Auth), None);
    }
}

/// Liga e desliga os vigias conforme as contas com Talk.
pub fn sync(app: &AppHandle) {
    sync_with(app, None);
}

/// Recomeça o vigia de `id` (login novo).
pub fn restart(app: &AppHandle, id: &str) {
    sync_with(app, Some(id));
}

fn sync_with(app: &AppHandle, fresh: Option<&str>) {
    let Some(talks) = app.try_state::<Talks>() else {
        return;
    };
    // Invalida também as respostas de leituras iniciadas antes da troca.
    clear_recent(app);
    // Etiquetas (spec 60): as das contas que saíram deixam a memória.
    crate::talk_labels::prune(app);
    let state = app.state::<AppState>();
    let mut started = Vec::new();
    {
        let mut watchers = talks.watchers.lock().unwrap_or_else(|e| e.into_inner());
        let accounts: Vec<(String, TalkAccount)> = state
            .lock()
            .config
            .services
            .iter()
            // Só os arquivos (spec 51, P2): o site avisa; sem vigia.
            .filter_map(|s| Some((s.id.clone(), s.talk.clone().filter(|t| !t.site)?)))
            .collect();
        let wanted: HashMap<String, (TalkAccount, Option<Saved>)> = accounts
            .into_iter()
            .map(|(id, account)| {
                let saved = secrets::read(app, &id).filter(|s| matches(s, &account));
                (id, (account, saved))
            })
            .collect();
        let key =
            |a: &TalkAccount, s: &Saved| format!("{}\u{0}{}\u{0}{}", a.server, a.user, s.secret);
        watchers.retain(|id, w| {
            let keep = fresh != Some(id.as_str())
                && wanted
                    .get(id)
                    .and_then(|(a, s)| s.as_ref().map(|s| key(a, s)))
                    .is_some_and(|k| k == w.key);
            if !keep {
                w.stop.store(true, Ordering::SeqCst);
            }
            keep
        });
        let mut statuses = Vec::new();
        for (id, (account, saved)) in &wanted {
            if watchers.contains_key(id) {
                continue;
            }
            let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
            let Some(saved) = saved.clone() else {
                statuses.push((id.clone(), MailStatus::NoPassword, generation));
                continue;
            };
            let stop = Arc::new(AtomicBool::new(false));
            watchers.insert(
                id.clone(),
                Watcher {
                    key: key(account, &saved),
                    stop: stop.clone(),
                },
            );
            statuses.push((id.clone(), MailStatus::Connecting, generation));
            started.push((
                id.clone(),
                Creds {
                    account: account.clone(),
                    password: saved.secret,
                },
                generation,
                stop,
            ));
        }
        let mut inner = state.lock();
        inner.talk.retain(|id, _| wanted.contains_key(id));
        for (id, status, generation) in statuses {
            let unread = inner.talk.get(&id).map_or(0, |b| b.unread);
            inner.talk.insert(
                id,
                MailLive {
                    status,
                    unread,
                    generation,
                },
            );
        }
    }
    for (id, creds, generation, stop) in started {
        let app = app.clone();
        std::thread::Builder::new()
            .name(format!("papeo-talk-{id}"))
            .spawn(move || watch(&app, &id, &creds, generation, &stop))
            .ok();
    }
    publish(app);
}

/// Espera `wait`, acordando a cada segundo para ver se deve parar.
fn nap(stop: &AtomicBool, wait: Duration) -> bool {
    let until = Instant::now() + wait;
    while Instant::now() < until {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        std::thread::sleep(Duration::from_secs(1).min(until - Instant::now()));
    }
    !stop.load(Ordering::SeqCst)
}

fn watch(app: &AppHandle, id: &str, c: &Creds, generation: u64, stop: &AtomicBool) {
    let mut seen: HashMap<String, i64> = HashMap::new();
    let mut first = true;
    let mut retry = Duration::from_secs(5);
    while !stop.load(Ordering::SeqCst) {
        let fetch = begin_fetch(app, generation);
        match tauri::async_runtime::block_on(rooms_of(c)) {
            Ok(rooms) => {
                retry = Duration::from_secs(5);
                set_live(
                    app,
                    id,
                    generation,
                    Some(MailStatus::Ok),
                    Some(core::unread_total(&rooms)),
                );
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                deliver_rooms(app, id, generation, fetch, &rooms);
                for f in core::fresh_messages(&mut seen, &rooms, first) {
                    if stop.load(Ordering::SeqCst) {
                        return;
                    }
                    let body = if f.author.is_empty() || f.author == f.room {
                        f.text
                    } else {
                        format!("{}: {}", f.author, f.text)
                    };
                    let open = format!("{OPEN_PREFIX}{}", f.token);
                    let _ = crate::notify::deliver(app, id, &f.room, &body, Some(&open), false);
                }
                first = false;
                // Conta aberta na tela: consulta mais vezes.
                let active = app.state::<AppState>().lock().on_screen(id);
                if !nap(stop, if active { POLL_ACTIVE } else { POLL_IDLE }) {
                    return;
                }
            }
            Err(Fail::Auth) => {
                // Senha de app revogada: para até conectar de novo.
                crate::diag::record(papeo_core::diagnostic::Area::Talk, "talk-auth");
                set_live(app, id, generation, Some(MailStatus::Auth), None);
                return;
            }
            Err(Fail::Other(detail)) => {
                crate::diag::record(papeo_core::diagnostic::Area::Talk, "talk-offline");
                set_live(
                    app,
                    id,
                    generation,
                    Some(MailStatus::Offline { detail }),
                    None,
                );
                if !nap(stop, retry) {
                    return;
                }
                retry = (retry * 2).min(RETRY_MAX);
            }
        }
    }
}

/// Consulta sob demanda. Revalida as permissões e a versão no servidor
/// imediatamente antes de editar/apagar. Nunca repete uma escrita ambígua.
pub async fn change(
    app: &AppHandle,
    scope: &papeo_core::communication::Scope,
    generation: u64,
    change: core::changes::Change,
) -> Result<core::changes::Allowed, String> {
    use papeo_core::talk::changes::{Action, Allowed};
    let denied =
        || tr("O Talk não permite alterar esta mensagem. Atualize a conversa.").to_string();
    let validate = || {
        if !reader_scope(app, &scope.id)
            .is_some_and(|(current, n)| current == *scope && n == generation)
        {
            return Err(denied());
        }
        crate::communication::service(app, scope)?
            .talk
            .filter(|a| !a.site)
            .ok_or_else(denied)
    };
    let account = validate()?;
    if !change.valid() {
        return Err(denied());
    }
    let c = creds(app, &scope.id)?;
    if account != c.account {
        return Err(denied());
    }
    let check = || -> Result<(), String> {
        if validate()? == account {
            Ok(())
        } else {
            Err(denied())
        }
    };
    let client = http()?;
    let caps = ocs(
        &c,
        client.get(url(&account.server, "/ocs/v2.php/cloud/capabilities", &[])?),
    )
    .await
    .map_err(String::from)?;
    check()?;
    let path = "/ocs/v2.php/apps/spreed/api/v1/chat";
    let mid = change.id.to_string();
    let allowed = if core::changes::can_inspect(&caps) {
        let context = ocs(
            &c,
            client
                .get(url(
                    &account.server,
                    path,
                    &[&change.room, &mid, "context"],
                )?)
                .query(&[("limit", "1")]),
        )
        .await
        .map_err(String::from)?;
        check()?;
        change.allowed(
            &caps,
            &context,
            &account.uid,
            crate::state::now_secs() as i64,
        )
    } else {
        Allowed::default()
    };
    let endpoint = url(&account.server, path, &[&change.room, &mid])?;
    let req = match &change.action {
        Action::Inspect => return Ok(allowed),
        Action::Edit { text } if allowed.edit => client
            .put(endpoint)
            .json(&serde_json::json!({"message":text})),
        Action::Delete if allowed.delete => client.delete(endpoint),
        _ => return Err(denied()),
    };
    let uncertain = || {
        tr("Não foi possível confirmar a alteração. Confira a conversa antes de tentar de novo.")
            .to_string()
    };
    check()?;
    let result = ocs(&c, req).await.map_err(|_| uncertain())?;
    check().map_err(|_| uncertain())?;
    let parent = &result["parent"];
    if parent["id"].as_i64() != Some(change.id) {
        return Err(uncertain());
    }
    match change.action {
        Action::Edit { .. } if parent["message"].is_string() => {}
        Action::Delete
            if parent["messageType"] == "comment_deleted" || parent["deleted"] == true => {}
        _ => return Err(uncertain()),
    }
    crate::talk_labels::seen(
        app,
        &scope.id,
        &change.room,
        &Value::Array(vec![result]),
        &account,
    );
    Ok(allowed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;

    /// Servidor de teste: lê um pedido e responde `reply` (ou nada, se
    /// `None`, para o prazo vencer). Devolve o cabeçalho e o corpo.
    fn one_request(
        reply: Option<&'static str>,
    ) -> (String, std::thread::JoinHandle<(Vec<String>, String)>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = Vec::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                head.push(line.trim_end().to_owned());
            }
            let len: usize = head
                .iter()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse().unwrap())
                })
                .unwrap_or(0);
            let mut body = vec![0u8; len];
            reader.read_exact(&mut body).unwrap();
            let mut stream = stream;
            match reply {
                Some(r) => stream.write_all(r.as_bytes()).unwrap(),
                // Segura a conexão até o cliente desistir.
                None => std::thread::sleep(Duration::from_millis(1500)),
            }
            (head, String::from_utf8(body).unwrap())
        });
        (format!("http://{addr}"), handle)
    }

    fn test_creds(server: &str) -> Creds {
        Creds {
            account: TalkAccount {
                server: server.to_owned(),
                user: "ana".into(),
                uid: "ana".into(),
                site: false,
            },
            password: "senha-de-app".into(),
        }
    }

    fn plain_client() -> reqwest::Client {
        reqwest::Client::builder().no_proxy().build().unwrap()
    }

    #[test]
    fn quick_reply_posts_to_the_room() {
        // Spec 43, R7/R5: só o texto, sem citação, para a sala do token, com
        // a senha de app no cabeçalho; devolve o id para marcar como lida.
        let ok = "HTTP/1.1 201 Created\r\ncontent-type: application/json\r\ncontent-length: 56\r\n\r\n{\"ocs\":{\"meta\":{\"status\":\"ok\"},\"data\":{\"id\":42,\"x\":1}}}\n";
        let (base, server) = one_request(Some(ok));
        let c = test_creds(&base);
        let got = tauri::async_runtime::block_on(post_quick(
            &plain_client(),
            &c,
            "abc123xy",
            "Já vou\nchegando",
            Duration::from_secs(5),
        ));
        let (head, body) = server.join().unwrap();
        assert_eq!(got, Ok(Some(42)));
        assert!(head[0].starts_with("POST /ocs/v2.php/apps/spreed/api/v1/chat/abc123xy "));
        let auth = head
            .iter()
            .find_map(|l| {
                l.strip_prefix("authorization: ")
                    .or(l.strip_prefix("Authorization: "))
            })
            .unwrap();
        use base64::Engine;
        assert_eq!(
            auth,
            format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode("ana:senha-de-app")
            )
        );
        assert!(head
            .iter()
            .any(|l| l.eq_ignore_ascii_case("ocs-apirequest: true")));
        let sent: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(sent, serde_json::json!({ "message": "Já vou\nchegando" }));
    }

    #[test]
    fn quick_reply_failures_are_told_apart() {
        let run = |reply: Option<&'static str>, timeout: Duration| {
            let (base, server) = one_request(reply);
            let got = tauri::async_runtime::block_on(post_quick(
                &plain_client(),
                &test_creds(&base),
                "abc123xy",
                "oi",
                timeout,
            ));
            let _ = server.join();
            got
        };
        // R8: senha recusada.
        let denied = "HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\n\r\n";
        assert_eq!(
            run(Some(denied), Duration::from_secs(5)),
            Err(QuickFail::Auth)
        );
        // Recusada pelo servidor: nada saiu.
        let refused = "HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n";
        assert_eq!(
            run(Some(refused), Duration::from_secs(5)),
            Err(QuickFail::Refused)
        );
        // Proxy com 504: pode ter saído.
        let gateway = "HTTP/1.1 504 Gateway Timeout
content-length: 0

";
        assert_eq!(
            run(Some(gateway), Duration::from_secs(5)),
            Err(QuickFail::Unsure)
        );
        // R9: sem resposta no prazo: incerto (não tenta de novo).
        assert_eq!(
            run(None, Duration::from_millis(300)),
            Err(QuickFail::Unsure)
        );
        // Servidor fora: nada foi enviado.
        let closed = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = l.local_addr().unwrap();
            drop(l);
            format!("http://{addr}")
        };
        let got = tauri::async_runtime::block_on(post_quick(
            &plain_client(),
            &test_creds(&closed),
            "abc123xy",
            "oi",
            Duration::from_secs(5),
        ));
        assert_eq!(got, Err(QuickFail::Down));
    }

    fn collect(path: &std::path::Path, size: u64) -> (Vec<u8>, bool, bool) {
        tauri::async_runtime::block_on(async {
            let file = tokio::fs::File::open(path).await.unwrap();
            let changed = Arc::new(AtomicBool::new(false));
            let mut stream = Box::pin(file_chunks(file, size, changed.clone()));
            let mut out = Vec::new();
            let mut failed = false;
            while let Some(item) = stream.next().await {
                match item {
                    Ok(b) => out.extend_from_slice(&b),
                    Err(_) => failed = true,
                }
            }
            (out, failed, changed.load(Ordering::Relaxed))
        })
    }

    #[test]
    fn upload_sends_exactly_the_measured_bytes() {
        let dir = std::env::temp_dir().join(format!("papeo-upload-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.bin");
        let data: Vec<u8> = (0..(UPLOAD_CHUNK * 2 + 17))
            .map(|i| (i % 251) as u8)
            .collect();
        std::fs::write(&path, &data).unwrap();
        // Tamanho certo: tudo, sem erro.
        let (out, failed, changed) = collect(&path, data.len() as u64);
        assert_eq!(out, data);
        assert!(!failed && !changed);
        // Cresceu depois de medido: erro antes do último pedaço; o corpo
        // nunca chega ao tamanho medido (o servidor não o aceita inteiro).
        let (out, failed, changed) = collect(&path, data.len() as u64 - 5);
        assert!(failed && changed);
        assert!((out.len() as u64) < data.len() as u64 - 5);
        // Encolheu depois de medido: erro, não um envio truncado.
        let (_, failed, changed) = collect(&path, data.len() as u64 + 5);
        assert!(failed && changed);
        // Reabrir (nova tentativa) recomeça do início.
        let (out, failed, _) = collect(&path, data.len() as u64);
        assert_eq!(out, data);
        assert!(!failed);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Pedido real (servidor local de mentira): `Content-Length` medido, sem
    /// `chunked`, corpo idêntico ao arquivo.
    #[test]
    fn upload_body_goes_with_content_length() {
        use std::io::{BufRead, BufReader, Read, Write};
        let dir = std::env::temp_dir().join(format!("papeo-upload-net-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("b.bin");
        let data: Vec<u8> = (0..(UPLOAD_CHUNK + 333)).map(|i| (i % 7) as u8).collect();
        std::fs::write(&path, &data).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = Vec::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                head.push(line.to_ascii_lowercase());
            }
            let len: usize = head
                .iter()
                .find_map(|l| {
                    l.strip_prefix("content-length:")
                        .map(|v| v.trim().parse().unwrap())
                })
                .unwrap_or(0);
            let mut body = vec![0u8; len];
            reader.read_exact(&mut body).unwrap();
            let mut stream = stream;
            stream
                .write_all(b"HTTP/1.1 201 Created\r\ncontent-length: 0\r\n\r\n")
                .unwrap();
            (head, body)
        });
        let size = data.len() as u64;
        let status = tauri::async_runtime::block_on(async {
            let file = tokio::fs::File::open(&path).await.unwrap();
            let changed = Arc::new(AtomicBool::new(false));
            reqwest::Client::builder()
                .no_proxy()
                .build()
                .unwrap()
                .put(format!("http://{addr}/x"))
                .header(reqwest::header::CONTENT_LENGTH, size)
                .body(reqwest::Body::wrap_stream(file_chunks(file, size, changed)))
                .send()
                .await
                .unwrap()
                .status()
                .as_u16()
        });
        let (head, body) = server.join().unwrap();
        assert_eq!(status, 201);
        assert!(head
            .iter()
            .any(|l| l.trim() == format!("content-length: {size}")));
        assert!(!head.iter().any(|l| l.starts_with("transfer-encoding")));
        assert_eq!(body, data);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Arquivo que cresceu depois de medido, num pedido real: o servidor
    /// nunca recebe os `Content-Length` bytes inteiros (não há como gravar
    /// um arquivo completo de conteúdo misturado) e o envio falha.
    #[test]
    fn grown_file_never_reaches_the_full_content_length() {
        use std::io::{BufRead, BufReader, Read};
        let dir = std::env::temp_dir().join(format!("papeo-upload-grow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("c.bin");
        let data: Vec<u8> = (0..(UPLOAD_CHUNK + 333)).map(|i| (i % 5) as u8).collect();
        std::fs::write(&path, &data).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut reader = BufReader::new(stream);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
            }
            let mut body = Vec::new();
            let _ = reader.read_to_end(&mut body);
            body.len()
        });
        // Medido com 5 bytes a menos do que o arquivo tem agora.
        let size = data.len() as u64 - 5;
        let (sent, changed) = tauri::async_runtime::block_on(async {
            let file = tokio::fs::File::open(&path).await.unwrap();
            let changed = Arc::new(AtomicBool::new(false));
            let sent = reqwest::Client::builder()
                .no_proxy()
                .build()
                .unwrap()
                .put(format!("http://{addr}/x"))
                .header(reqwest::header::CONTENT_LENGTH, size)
                .body(reqwest::Body::wrap_stream(file_chunks(
                    file,
                    size,
                    changed.clone(),
                )))
                .send()
                .await;
            (sent, changed.load(Ordering::Relaxed))
        });
        let received = server.join().unwrap();
        assert!(sent.is_err());
        assert!(changed);
        assert!((received as u64) < size);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
