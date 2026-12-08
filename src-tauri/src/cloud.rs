//! Arquivos do Nextcloud (spec 51): listar, buscar, favoritos,
//! compartilhados comigo, miniaturas, abrir e baixar (etapa 1); enviar,
//! criar pasta, renomear, mover, copiar e excluir (etapa 2) pela WebDAV
//! com a senha de app do Login Flow v2 (a mesma do Talk, spec 29), e o
//! arquivo local quando o cliente oficial do Nextcloud já o sincroniza (só
//! lê a configuração dele). A leitura das respostas fica em
//! `papeo_core::cloud_files`.
//!
//! Locks: o do estado só por um instante (ler a conta); o registro das
//! transferências tem `Mutex` próprio, nunca junto do estado; nunca
//! durante rede ou disco. Nada de nome ou caminho de arquivo no log (R33).

use crate::state::AppState;
use crate::talk::{self, Creds, Fail};
use papeo_core::cloud_files::{self as core, Entry, SyncFolder};
use papeo_core::i18n::{tr, trf};
use papeo_core::ServiceKind;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// Progresso de um envio (`{ transfer, sent, total }`).
pub const TRANSFER_EVENT: &str = "papeo://cloud-transfer";

/// Envios em andamento: a conta e o sinal de cancelar de cada um (R12).
#[derive(Default)]
pub struct Transfers(Mutex<HashMap<String, (String, Arc<AtomicBool>)>>);

pub fn init(app: &AppHandle) {
    app.manage(Transfers::default());
}

type CmdResult<T> = Result<T, String>;

/// Teto de uma resposta da WebDAV (pasta enorme, busca).
const XML_MAX: usize = 16 * 1024 * 1024;
/// Teto do `nextcloud.cfg` lido.
const CFG_MAX: u64 = 1024 * 1024;

pub(crate) fn unlocked(app: &AppHandle) -> CmdResult<()> {
    if app.state::<AppState>().lock().locked {
        Err(tr("Desbloqueie o Papeo primeiro.").into())
    } else {
        Ok(())
    }
}

/// Conta e senha de app, com a mensagem dos arquivos.
pub(crate) fn creds(app: &AppHandle, id: &str) -> CmdResult<Creds> {
    talk::creds(app, id).map_err(|_| tr("Conecte o Nextcloud para ver os arquivos.").into())
}

pub(crate) fn refused(code: u16) -> String {
    match code {
        401 => tr("O Nextcloud recusou o acesso. Conecte de novo.").into(),
        // Senha de app sem acesso aos arquivos (R3).
        403 => tr("O Nextcloud não liberou os arquivos para esta conexão. Conecte de novo e permita o acesso aos arquivos.").into(),
        404 => tr("Este item não existe mais no Nextcloud.").into(),
        code => trf(
            "O Nextcloud recusou o pedido ({codigo}).",
            &[("codigo", &code.to_string())],
        ),
    }
}

/// Marca da recusa do servidor (401/403) nas listas do navegador: a tela
/// Arquivos só oferece "Conectar de novo" com ela (R3). `errorMessage`
/// (interface) tira a marca antes de mostrar.
const AUTH_MARK: &str = "papeo-auth:";

fn auth_mark(e: String) -> String {
    if e == refused(401) || e == refused(403) {
        format!("{AUTH_MARK}{e}")
    } else {
        e
    }
}

pub(crate) fn fail(f: Fail) -> String {
    match f {
        Fail::Auth => refused(401),
        Fail::Other(e) => e,
    }
}

fn method(name: &str) -> reqwest::Method {
    reqwest::Method::from_bytes(name.as_bytes()).expect("método válido")
}

/// URL da WebDAV de `path` (`""` = a pasta da pessoa), cada pedaço
/// codificado (R27).
pub(crate) fn files_url(c: &Creds, path: &str) -> CmdResult<reqwest::Url> {
    let path = core::clean_path(path).ok_or(tr("Caminho inválido."))?;
    let mut segments: Vec<&str> = vec![&c.account.uid];
    segments.extend(path.split('/').filter(|p| !p.is_empty()));
    talk::url(&c.account.server, "/remote.php/dav/files", &segments)
}

/// Pedido WebDAV com corpo XML que responde `207 Multi-Status`.
async fn dav(
    c: &Creds,
    verb: &str,
    url: reqwest::Url,
    depth: Option<&str>,
    body: String,
) -> CmdResult<Vec<Entry>> {
    dav_with(&talk::http()?, c, verb, url, depth, body).await
}

async fn dav_with(
    client: &reqwest::Client,
    c: &Creds,
    verb: &str,
    url: reqwest::Url,
    depth: Option<&str>,
    body: String,
) -> CmdResult<Vec<Entry>> {
    let mut req = client
        .request(method(verb), url)
        .header("Content-Type", "application/xml; charset=utf-8")
        .timeout(Duration::from_secs(60))
        .body(body);
    if let Some(depth) = depth {
        req = req.header("Depth", depth);
    }
    let res = talk::send(c, req).await.map_err(fail)?;
    let code = res.status().as_u16();
    if code != 207 {
        return Err(refused(code));
    }
    if res.content_length().is_some_and(|n| n > XML_MAX as u64) {
        return Err(tr("Pasta grande demais para listar.").into());
    }
    let mut res = res;
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|e| fail(talk::net(e)))? {
        if bytes.len() + chunk.len() > XML_MAX {
            return Err(tr("Pasta grande demais para listar.").into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let text = String::from_utf8_lossy(&bytes);
    Ok(core::parse_multistatus(&text, &c.account.uid))
}

/// Um item só (`Depth: 0`), com tamanho, data e ETag atuais.
pub(crate) async fn stat(c: &Creds, path: &str) -> CmdResult<Entry> {
    dav(
        c,
        "PROPFIND",
        files_url(c, path)?,
        Some("0"),
        core::propfind_body(),
    )
    .await?
    .into_iter()
    .next()
    .ok_or(tr("Resposta inesperada do Nextcloud.").into())
}

// ---------------------------------------------------------------------------
// Cliente oficial do Nextcloud (R9–R11)

/// Onde o cliente oficial guarda a configuração.
fn client_cfg() -> Option<PathBuf> {
    if cfg!(windows) {
        Some(
            PathBuf::from(std::env::var_os("APPDATA")?)
                .join("Nextcloud")
                .join("nextcloud.cfg"),
        )
    } else {
        Some(
            PathBuf::from(std::env::var_os("HOME")?)
                .join("Library")
                .join("Preferences")
                .join("Nextcloud")
                .join("nextcloud.cfg"),
        )
    }
}

/// Pastas que o cliente oficial sincroniza para esta conta (vazio se ele
/// não estiver instalado ou configurado para outra conta). Só leitura.
pub(crate) fn synced_folders(c: &Creds) -> Vec<SyncFolder> {
    let Some(path) = client_cfg() else {
        return Vec::new();
    };
    let Ok(meta) = std::fs::metadata(&path) else {
        return Vec::new();
    };
    if !meta.is_file() || meta.len() > CFG_MAX {
        return Vec::new();
    }
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let accounts = core::parse_client_cfg(&text);
    let mut folders = core::folders_for(&accounts, &c.account.server, &c.account.uid);
    if folders.is_empty() && c.account.user != c.account.uid {
        folders = core::folders_for(&accounts, &c.account.server, &c.account.user);
    }
    folders
}

/// Arquivo local do cliente oficial para `path`, se existir dentro da
/// pasta sincronizada (um atalho no meio não leva para fora).
pub(crate) fn local_file(
    folders: &[SyncFolder],
    path: &str,
) -> Option<(PathBuf, std::fs::Metadata)> {
    let local = core::local_path(folders, path)?;
    let folder = folders
        .iter()
        .filter(|f| local.starts_with(&f.local))
        .max_by_key(|f| f.local.as_os_str().len())?;
    // O caminho resolvido (o que foi conferido) é o que abre: um atalho
    // trocado depois da conferência não leva para fora da pasta.
    let real = core::inside(&folder.local, &local)?;
    let meta = std::fs::metadata(&real).ok()?;
    Some((real, meta))
}

pub(crate) fn mtime(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}

/// Tipos que o Papeo abre direto do arquivo local do cliente oficial. O
/// resto nunca vai ao app do sistema por um clique (um `.exe` ou `.lnk`
/// sincronizado rodaria): segue pela visualização, como do servidor.
pub(crate) fn opens_locally(path: &Path) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    matches!(ext.as_str(), "pdf" | "xlsx" | "csv" | "docx")
}

/// Abre um arquivo local no leitor ou editor do Papeo pelo tipo.
pub(crate) async fn open_local(app: &AppHandle, local: &Path) -> CmdResult<()> {
    let ext = local
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let path = Some(local.to_string_lossy().into_owned());
    match ext.as_str() {
        "pdf" => crate::pdf::pdf_open(app.clone(), path).await,
        "xlsx" | "csv" => crate::sheets::sheet_open(app.clone(), path).await,
        "docx" => crate::writer::writer_open(app.clone(), path).await,
        _ => Err(tr("Caminho inválido.").into()),
    }
}

// ---------------------------------------------------------------------------
// Comandos

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudAccount {
    id: String,
    name: String,
    connected: bool,
    /// Conectada só para os arquivos (o Talk segue pelo site).
    site: bool,
}

/// Contas Nextcloud (tela Arquivos, seletores e o cartão de Documentos).
#[tauri::command]
pub async fn cloud_accounts(app: AppHandle) -> CmdResult<Vec<CloudAccount>> {
    unlocked(&app)?;
    let mut list: Vec<CloudAccount> = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        inner
            .config
            .services
            .iter()
            .filter(|s| s.kind == ServiceKind::Nextcloud)
            .map(|s| CloudAccount {
                id: s.id.clone(),
                name: s.name.clone(),
                connected: s.talk.is_some(),
                site: s.talk.as_ref().is_some_and(|t| t.site),
            })
            .collect()
    };
    // Fora do lock (o cofre e `creds` pegam o do estado): sem a senha de
    // app neste computador (backup restaurado), a conta pede conectar.
    for a in list.iter_mut().filter(|a| a.connected) {
        a.connected = talk::creds(&app, &a.id).is_ok();
    }
    Ok(list)
}

/// Conecta os arquivos (P2): sem conexão, o Talk continua pelo site. Também
/// reconecta (senha ausente neste computador ou recusada pelo servidor, R3)
/// mantendo o modo que a conta já tinha.
#[tauri::command]
pub async fn cloud_login(app: AppHandle, id: String) -> CmdResult<()> {
    unlocked(&app)?;
    let site = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        let service = inner.service(&id)?;
        if service.kind != ServiceKind::Nextcloud {
            return Err(tr("Esta conta não é do Nextcloud.").into());
        }
        service.talk.as_ref().is_none_or(|t| t.site)
    };
    talk::login(app, id, site).await
}

#[tauri::command]
pub async fn cloud_login_cancel(app: AppHandle, id: String) -> CmdResult<()> {
    talk::login_cancel(&app, &id);
    Ok(())
}

/// Desconecta os arquivos de uma conta conectada só para eles. Com o Talk
/// no leitor, desconectar fica no próprio leitor (sairia dos dois).
#[tauri::command]
pub async fn cloud_logout(app: AppHandle, id: String) -> CmdResult<()> {
    unlocked(&app)?;
    let files_only = app
        .state::<AppState>()
        .lock()
        .service(&id)?
        .talk
        .as_ref()
        .is_some_and(|t| t.site);
    if !files_only {
        return Err(tr("Desconecte pelo leitor do Talk.").into());
    }
    talk::logout(app.clone(), id).await?;
    crate::state::publish(&app);
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    path: String,
    entries: Vec<Entry>,
    /// A pasta é sincronizada pelo cliente oficial (R11).
    synced: bool,
    /// A pasta tem mais itens do que o Papeo lista (o resto no site).
    truncated: bool,
}

fn listing(path: String, entries: Vec<Entry>, folders: &[SyncFolder], truncated: bool) -> Listing {
    let synced = local_file(folders, &path).is_some_and(|(_, m)| m.is_dir());
    Listing {
        path,
        entries,
        synced,
        truncated,
    }
}

/// Conteúdo de uma pasta (R4).
#[tauri::command]
pub async fn cloud_list(app: AppHandle, id: String, path: String) -> CmdResult<Listing> {
    unlocked(&app)?;
    let path = core::clean_path(&path).ok_or(tr("Caminho inválido."))?;
    let wipes = crate::lock::wipes();
    let c = creds(&app, &id)?;
    let mut entries = dav(
        &c,
        "PROPFIND",
        files_url(&c, &path)?,
        Some("1"),
        core::propfind_body(),
    )
    .await
    .map_err(auth_mark)?;
    if !talk::still_valid(&app, &id, &c, wipes) {
        return Err(tr("A conta mudou. Tente de novo.").into());
    }
    entries.retain(|e| e.path != path && core::parent_of(&e.path) == path);
    let truncated = entries.len() > core::MAX_ENTRIES;
    entries.truncate(core::MAX_ENTRIES);
    let folders = tauri::async_runtime::spawn_blocking(move || synced_folders(&c))
        .await
        .unwrap_or_default();
    Ok(listing(path, entries, &folders, truncated))
}

/// Favoritos da conta (R5).
#[tauri::command]
pub async fn cloud_favorites(app: AppHandle, id: String) -> CmdResult<Vec<Entry>> {
    unlocked(&app)?;
    let wipes = crate::lock::wipes();
    let c = creds(&app, &id)?;
    let entries = dav(
        &c,
        "REPORT",
        files_url(&c, "")?,
        None,
        core::favorites_body(),
    )
    .await
    .map_err(auth_mark)?;
    talk::still_valid(&app, &id, &c, wipes)
        .then_some(entries)
        .ok_or(tr("A conta mudou. Tente de novo.").into())
}

/// Compartilhados comigo (R5).
#[tauri::command]
pub async fn cloud_shared(app: AppHandle, id: String) -> CmdResult<Vec<Entry>> {
    unlocked(&app)?;
    let wipes = crate::lock::wipes();
    let c = creds(&app, &id)?;
    let client = talk::http()?;
    let mut u = talk::url(
        &c.account.server,
        "/ocs/v2.php/apps/files_sharing/api/v1/shares",
        &[],
    )?;
    u.query_pairs_mut().append_pair("shared_with_me", "true");
    let data = talk::ocs(&c, client.get(u))
        .await
        .map_err(|f| auth_mark(fail(f)))?;
    talk::still_valid(&app, &id, &c, wipes)
        .then(|| core::parse_shared(&data))
        .ok_or(tr("A conta mudou. Tente de novo.").into())
}

/// Busca pelo nome em todos os arquivos da conta (R6).
#[tauri::command]
pub async fn cloud_search(app: AppHandle, id: String, query: String) -> CmdResult<Vec<Entry>> {
    unlocked(&app)?;
    let wipes = crate::lock::wipes();
    let c = creds(&app, &id)?;
    let Some(body) = core::search_body(&c.account.uid, &query) else {
        return Ok(Vec::new());
    };
    let u = talk::url(&c.account.server, "/remote.php/dav/", &[])?;
    let entries = dav(&c, "SEARCH", u, None, body).await.map_err(auth_mark)?;
    talk::still_valid(&app, &id, &c, wipes)
        .then_some(entries)
        .ok_or(tr("A conta mudou. Tente de novo.").into())
}

/// Miniatura de uma imagem ou documento (`data:`), só na memória (R29).
#[tauri::command]
pub async fn cloud_thumb(app: AppHandle, id: String, file: String) -> CmdResult<Option<String>> {
    unlocked(&app)?;
    talk::preview(app, id, file).await
}

/// Como o arquivo abriu: no leitor ou editor a partir do arquivo local do
/// cliente oficial, na visualização (baixado) ou salvo em Downloads (tipo
/// que nenhum visualizador abre).
#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "how", content = "path")]
pub enum Opened {
    Local,
    Viewer,
    Saved(String),
}

/// Abre um arquivo (R7, R10).
#[tauri::command]
pub async fn cloud_open(app: AppHandle, id: String, path: String) -> CmdResult<Opened> {
    unlocked(&app)?;
    let path = core::clean_path(&path)
        .filter(|p| !p.is_empty())
        .ok_or(tr("Caminho inválido."))?;
    let wipes = crate::lock::wipes();
    let c = creds(&app, &id)?;
    let entry = stat(&c, &path).await?;
    if entry.dir {
        return Err(tr("Escolha um arquivo.").into());
    }
    if entry.encrypted {
        return Err(tr("Este arquivo tem criptografia de ponta a ponta e só abre no site ou no app do Nextcloud.").into());
    }
    if !talk::still_valid(&app, &id, &c, wipes) {
        return Err(tr("A conta mudou. Tente de novo.").into());
    }
    // O cliente oficial já tem a mesma versão: abre o local (ele baixa os
    // arquivos sob demanda e envia as alterações).
    if let Some(local) = synced_copy(c, &path, &entry).await {
        if open_local(&app, &local).await.is_ok() {
            return Ok(Opened::Local);
        }
    }
    let saved = talk::file(app, id, path, entry.name, true).await?;
    Ok(if saved.is_empty() {
        Opened::Viewer
    } else {
        Opened::Saved(saved)
    })
}

/// Baixa para Downloads (R8): sem teto de tamanho, desde que sobre a
/// margem livre no disco (P3). Devolve o caminho salvo.
#[tauri::command]
pub async fn cloud_download(app: AppHandle, id: String, path: String) -> CmdResult<String> {
    unlocked(&app)?;
    let path = core::clean_path(&path)
        .filter(|p| !p.is_empty())
        .ok_or(tr("Caminho inválido."))?;
    let wipes = crate::lock::wipes();
    let c = creds(&app, &id)?;
    // Pasta ou conteúdo cifrado de ponta a ponta não vêm (R30).
    let entry = stat(&c, &path).await?;
    if entry.dir {
        return Err(tr("Escolha um arquivo.").into());
    }
    if entry.encrypted {
        return Err(tr("Este arquivo tem criptografia de ponta a ponta e só abre no site ou no app do Nextcloud.").into());
    }
    let client = talk::http()?;
    let res = talk::send(
        &c,
        client
            .get(files_url(&c, &path)?)
            // Arquivo grande: sem limite de tempo total, só de conexão.
            .timeout(Duration::from_secs(24 * 3600)),
    )
    .await
    .map_err(fail)?;
    if !res.status().is_success() {
        return Err(refused(res.status().as_u16()));
    }
    let dir =
        crate::attachment::transfer_dir(&app).ok_or(tr("Não foi possível baixar o arquivo."))?;
    // O temporário e Downloads podem estar em discos diferentes: vale o
    // menor. Espaço desconhecido (disco que o sistema não informa): sem
    // checagem daquele disco.
    let downloads = crate::downloads::downloads_dir(&app);
    let free = [
        crate::mail_offline::free_space(&dir),
        crate::mail_offline::free_space(&downloads),
    ]
    .into_iter()
    .flatten()
    .min();
    if let (Some(free), Some(size)) = (free, res.content_length()) {
        if !core::fits(free, size) {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(tr(
                "Não há espaço no disco para baixar este arquivo (sobraria menos de 1 GB).",
            )
            .into());
        }
    }
    let part = dir.join("download.part");
    if let Err(err) = stream_to(res, &part, free).await {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(err);
    }
    let name = core::name_of(&path).to_owned();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let result = (|| {
            if !talk::still_valid(&app, &id, &c, wipes) {
                return Err(tr("A conta mudou durante o download. Tente de novo.").to_owned());
            }
            let downloads = crate::downloads::downloads_dir(&app);
            let fail =
                |e: std::io::Error| trf("Não deu para salvar o arquivo ({erro}).", &[("erro", &e)]);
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
        let _ = std::fs::remove_dir_all(&dir);
        result
    })
    .await
    .map_err(|e| e.to_string())?;
    result
}

/// Grava a resposta aos pedaços; para se o disco ficaria com menos que a
/// margem (`free` = livre no começo, quando o sistema informa).
pub(crate) async fn stream_to(
    mut res: reqwest::Response,
    path: &Path,
    free: Option<u64>,
) -> CmdResult<()> {
    use tokio::io::AsyncWriteExt;
    let file = tokio::fs::File::create(path)
        .await
        .map_err(|e| e.to_string())?;
    let mut file = tokio::io::BufWriter::new(file);
    let mut size = 0u64;
    while let Some(chunk) = res.chunk().await.map_err(|e| fail(talk::net(e)))? {
        size += chunk.len() as u64;
        if free.is_some_and(|free| !core::fits(free, size)) {
            return Err(tr(
                "Não há espaço no disco para baixar este arquivo (sobraria menos de 1 GB).",
            )
            .into());
        }
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
    }
    file.flush().await.map_err(|e| e.to_string())?;
    file.into_inner()
        .sync_all()
        .await
        .map_err(|e| e.to_string())
}

/// "Mostrar no Explorer/Finder" de um item sincronizado pelo cliente
/// oficial (R11).
#[tauri::command]
pub async fn cloud_reveal(app: AppHandle, id: String, path: String) -> CmdResult<()> {
    unlocked(&app)?;
    let path = core::clean_path(&path).ok_or(tr("Caminho inválido."))?;
    let c = creds(&app, &id)?;
    let local = tauri::async_runtime::spawn_blocking(move || {
        local_file(&synced_folders(&c), &path).map(|(p, _)| p)
    })
    .await
    .ok()
    .flatten()
    .ok_or(tr(
        "Este item não está numa pasta sincronizada pelo app do Nextcloud.",
    ))?;
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .reveal_item_in_dir(&local)
        .map_err(|e| e.to_string())
}

/// Arquivo do cliente oficial com a mesma versão de `entry`, se for de um
/// tipo que o Papeo abre (R10, R22).
pub(crate) async fn synced_copy(c: Creds, path: &str, entry: &Entry) -> Option<PathBuf> {
    let path = path.to_owned();
    let entry = entry.clone();
    let folders = tauri::async_runtime::spawn_blocking(move || synced_folders(&c))
        .await
        .unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        local_file(&folders, &path)
            .filter(|(local, meta)| {
                opens_locally(local)
                    && meta.is_file()
                    && core::same_version(meta.len(), mtime(meta), &entry)
            })
            .map(|(p, _)| p)
    })
    .await
    .ok()
    .flatten()
}

// ---------------------------------------------------------------------------
// Etapa 2: enviar e organizar (R12–R17)

/// O que fazer se já existir um item com o mesmo nome (R13).
#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Conflict {
    /// Não sobrescreve: devolve `Exists` para a pessoa escolher.
    Ask,
    /// Substitui só a versão que a pessoa viu (`If-Match` com o ETag).
    Replace,
    /// Envia com " (2)", " (3)"… no nome.
    Keep,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum Uploaded {
    Done { path: String },
    Exists { name: String, etag: String },
}

/// Id do envio vindo da tela (vira chave do cancelar e do evento).
fn check_transfer(transfer: &str) -> CmdResult<()> {
    let ok = (1..=64).contains(&transfer.len())
        && transfer
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    ok.then_some(()).ok_or(tr("Envio inválido.").into())
}

/// Registra o envio e devolve o sinal de cancelar; sai do registro ao cair.
struct Registered {
    app: AppHandle,
    transfer: String,
    cancel: Arc<AtomicBool>,
}

impl Registered {
    fn new(app: &AppHandle, id: &str, transfer: &str) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let transfers = app.state::<Transfers>();
        let mut map = transfers.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, old)) = map.insert(transfer.to_owned(), (id.to_owned(), cancel.clone())) {
            old.store(true, Ordering::SeqCst);
        }
        Self {
            app: app.clone(),
            transfer: transfer.to_owned(),
            cancel,
        }
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        let transfers = self.app.state::<Transfers>();
        let mut map = transfers.0.lock().unwrap_or_else(|e| e.into_inner());
        if map
            .get(&self.transfer)
            .is_some_and(|(_, c)| Arc::ptr_eq(c, &self.cancel))
        {
            map.remove(&self.transfer);
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    transfer: String,
    sent: u64,
    total: u64,
}

/// Bytes enviados até agora (para o progresso).
pub(crate) type Report = Arc<dyn Fn(u64) + Send + Sync>;

/// Avisa o progresso no máximo a cada 200 ms (e sempre no fim).
fn reporter(app: &AppHandle, transfer: &str, total: u64) -> Report {
    let app = app.clone();
    let transfer = transfer.to_owned();
    let last = Mutex::new(None::<Instant>);
    Arc::new(move |sent| {
        let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
        if sent >= total || last.is_none_or(|t| t.elapsed() >= Duration::from_millis(200)) {
            *last = Some(Instant::now());
            // Nunca para os sites dos serviços (`svc-*`).
            let _ = app.emit_filter(
                TRANSFER_EVENT,
                Progress {
                    transfer: transfer.clone(),
                    sent,
                    total,
                },
                |target| match target {
                    tauri::EventTarget::WebviewWindow { label }
                    | tauri::EventTarget::Webview { label } => !label.starts_with("svc-"),
                    _ => false,
                },
            );
        }
    })
}

fn cancelled_error() -> String {
    tr("Envio cancelado.").into()
}

fn changed_error() -> String {
    tr("O arquivo mudou durante o envio; tente de novo.").into()
}

/// O que o envio precisa, além do arquivo e do destino.
pub(crate) struct Sending<'a> {
    pub(crate) client: &'a reqwest::Client,
    pub(crate) c: &'a Creds,
    pub(crate) local: &'a Path,
    pub(crate) size: u64,
    pub(crate) cancel: &'a Arc<AtomicBool>,
    pub(crate) report: &'a Report,
    /// Até este tamanho, um pedido só (`SINGLE_PUT_MAX`; menor nos testes).
    pub(crate) single_max: u64,
}

impl Sending<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Um pedido só (até 100 MB): o arquivo vai do disco aos pedaços, com
    /// `Content-Length` medido (envio interrompido não vira arquivo).
    /// Devolve o status e o ETag novo (quando o servidor o manda).
    pub(crate) async fn put_single(
        &self,
        target: &str,
        condition: (&'static str, String),
    ) -> CmdResult<(u16, Option<String>)> {
        use futures_util::StreamExt;
        let file = tokio::fs::File::open(self.local)
            .await
            .map_err(|e| e.to_string())?;
        let changed = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone();
        let report = self.report.clone();
        let mut sent = 0u64;
        let stream = talk::file_chunks(file, self.size, changed.clone()).map(move |chunk| {
            if cancel.load(Ordering::SeqCst) {
                return Err(std::io::Error::other("cancelado"));
            }
            if let Ok(bytes) = &chunk {
                sent += bytes.len() as u64;
                report(sent);
            }
            chunk
        });
        let res = talk::send(
            self.c,
            self.client
                .put(files_url(self.c, target)?)
                .header(condition.0, condition.1)
                .header(reqwest::header::CONTENT_LENGTH, self.size)
                .timeout(Duration::from_secs(3600))
                .body(reqwest::Body::wrap_stream(stream)),
        )
        .await;
        if self.cancelled() {
            return Err(cancelled_error());
        }
        if changed.load(Ordering::Relaxed) {
            return Err(changed_error());
        }
        let res = res.map_err(fail)?;
        let etag = ["oc-etag", "etag"].iter().find_map(|h| {
            res.headers()
                .get(*h)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        });
        Ok((res.status().as_u16(), etag))
    }

    /// Envio em partes do Nextcloud (acima de 100 MB, R14): `MKCOL` da pasta
    /// de envio, uma parte de 10 MB por `PUT` e o `MOVE` de `.file` ao
    /// destino. Qualquer falha ou cancelamento apaga a pasta de envio (nada
    /// pela metade no destino). `overwrite` só com "substituir".
    /// Com `expected`, substitui só a versão com essa ETag: o `MOVE` final
    /// não aceita condição, então ela é conferida logo antes dele.
    async fn put_parts(&self, target: &str, expected: Option<&str>) -> CmdResult<u16> {
        let overwrite = expected.is_some();
        let (c, client, size) = (self.c, self.client, self.size);
        let upload = format!("papeo-{}", papeo_core::new_item_id());
        let dir = talk::url(
            &c.account.server,
            "/remote.php/dav/uploads",
            &[&c.account.uid, &upload],
        )?;
        let destination = files_url(c, target)?.to_string();
        let part_url = |name: &str| {
            talk::url(
                &c.account.server,
                "/remote.php/dav/uploads",
                &[&c.account.uid, &upload, name],
            )
        };
        let cleanup = || async {
            let _ = talk::send(c, client.delete(dir.clone())).await;
        };
        let res = talk::send(
            c,
            client
                .request(method("MKCOL"), dir.clone())
                .header("Destination", &destination),
        )
        .await
        .map_err(fail)?;
        if !res.status().is_success() {
            return Err(refused(res.status().as_u16()));
        }
        for n in 0..core::parts(size) {
            if self.cancelled() {
                cleanup().await;
                return Err(cancelled_error());
            }
            let offset = n * core::PART_SIZE;
            let len = core::PART_SIZE.min(size - offset);
            let data = match read_part(self.local, offset, len).await {
                Ok(d) => d,
                Err(e) => {
                    cleanup().await;
                    return Err(e);
                }
            };
            let res = talk::send(
                c,
                client
                    .put(part_url(&format!("{:05}", n + 1))?)
                    .header("Destination", &destination)
                    .header("OC-Total-Length", size)
                    .timeout(Duration::from_secs(600))
                    .body(data),
            )
            .await;
            match res {
                Ok(r) if r.status().is_success() => (self.report)(offset + len),
                Ok(r) => {
                    cleanup().await;
                    return Err(refused(r.status().as_u16()));
                }
                Err(e) => {
                    cleanup().await;
                    return Err(fail(e));
                }
            }
        }
        // O arquivo não pode ter mudado depois de medido.
        let now = tokio::fs::metadata(self.local).await.map(|m| m.len()).ok();
        if now != Some(size) || self.cancelled() {
            cleanup().await;
            return Err(if now != Some(size) {
                changed_error()
            } else {
                cancelled_error()
            });
        }
        // O destino pode ter mudado durante o envio das partes.
        let current = match self.etag_of(target).await {
            Ok(e) => e,
            Err(e) => {
                cleanup().await;
                return Err(e);
            }
        };
        let moved_on = match expected {
            Some(etag) => current.as_deref() != Some(etag),
            None => current.is_some(),
        };
        if moved_on {
            cleanup().await;
            return Ok(412);
        }
        let res = talk::send(
            c,
            client
                .request(method("MOVE"), part_url(".file")?)
                .header("Destination", &destination)
                .header("OC-Total-Length", size)
                .header("Overwrite", if overwrite { "T" } else { "F" })
                .timeout(Duration::from_secs(600)),
        )
        .await;
        let code = match res {
            Ok(r) => r.status().as_u16(),
            Err(e) => {
                cleanup().await;
                return Err(fail(e));
            }
        };
        if !(200..300).contains(&code) {
            cleanup().await;
        }
        Ok(code)
    }

    /// ETag atual de `path`, ou `None` se não existe.
    async fn etag_of(&self, path: &str) -> CmdResult<Option<String>> {
        let found = dav_with(
            self.client,
            self.c,
            "PROPFIND",
            files_url(self.c, path)?,
            Some("0"),
            core::propfind_body(),
        )
        .await;
        match found {
            Ok(list) => Ok(list.into_iter().next().map(|e| e.etag)),
            Err(e) if e == refused(404) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Envia para `folder/name` conforme `conflict` (R13): sem sobrescrever
    /// nada que a pessoa não escolheu substituir.
    async fn upload(
        &self,
        folder: &str,
        name: &str,
        conflict: Conflict,
        etag: Option<&str>,
    ) -> CmdResult<Uploaded> {
        let single = self.size <= self.single_max;
        let replace = conflict == Conflict::Replace;
        if replace && etag.is_none_or(str::is_empty) {
            return Err(tr("Resposta inesperada do Nextcloud.").into());
        }
        let mut n = 1;
        loop {
            let candidate = if n == 1 {
                name.to_owned()
            } else {
                core::numbered(name, n)
            };
            let target = core::join(folder, &candidate);
            let code = if single {
                let condition = match etag {
                    Some(etag) if replace => ("If-Match", etag.to_owned()),
                    _ => ("If-None-Match", "*".to_owned()),
                };
                self.put_single(&target, condition).await?.0
            } else {
                // O MOVE final não tem condição: confere antes de enviar.
                let current = self.etag_of(&target).await?;
                let blocked = if replace {
                    current.as_deref() != etag
                } else {
                    current.is_some()
                };
                if blocked {
                    412
                } else {
                    self.put_parts(&target, etag.filter(|_| replace)).await?
                }
            };
            match code {
                200..=299 => return Ok(Uploaded::Done { path: target }),
                412 if replace => {
                    return Err(tr(
                        "O arquivo mudou no Nextcloud desde que você o viu; nada foi substituído.",
                    )
                    .into())
                }
                412 if conflict == Conflict::Ask => {
                    let etag = self.etag_of(&target).await?.unwrap_or_default();
                    return Ok(Uploaded::Exists {
                        name: candidate,
                        etag,
                    });
                }
                412 if n < 99 => n += 1,
                412 => return Err(tr("Já há arquivos demais com esse nome nesta pasta.").into()),
                code => return Err(refused(code)),
            }
        }
    }
}

/// Lê exatamente `len` bytes a partir de `offset` (arquivo menor: mudou).
async fn read_part(local: &Path, offset: u64, len: u64) -> CmdResult<Vec<u8>> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let mut file = tokio::fs::File::open(local)
        .await
        .map_err(|e| e.to_string())?;
    file.seek(std::io::SeekFrom::Start(offset))
        .await
        .map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; len as usize];
    file.read_exact(&mut buf)
        .await
        .map_err(|_| changed_error())?;
    Ok(buf)
}

/// Arquivos internos do Papeo (dados, configuração e cópias de trabalho)
/// não saem por envio: o caminho vem da página.
fn private_path(app: &AppHandle, local: &Path) -> bool {
    let Ok(local) = std::fs::canonicalize(local) else {
        return false;
    };
    let paths = app.path();
    [
        paths.app_local_data_dir(),
        paths.app_data_dir(),
        paths.app_config_dir(),
    ]
    .into_iter()
    .flatten()
    .filter_map(|d| std::fs::canonicalize(d).ok())
    .any(|d| local.starts_with(d))
}

/// Envia um arquivo do computador para `folder` (R12–R14).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn cloud_upload(
    app: AppHandle,
    id: String,
    transfer: String,
    folder: String,
    path: String,
    conflict: Conflict,
    etag: Option<String>,
) -> CmdResult<Uploaded> {
    unlocked(&app)?;
    check_transfer(&transfer)?;
    let folder = core::clean_path(&folder).ok_or(tr("Caminho inválido."))?;
    let local = PathBuf::from(&path);
    if private_path(&app, &local) {
        return Err(tr("Este arquivo é do próprio Papeo e não pode ser enviado.").into());
    }
    let meta = tokio::fs::metadata(&local)
        .await
        .map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err(tr("Escolha um arquivo.").into());
    }
    let size = meta.len();
    if size > core::UPLOAD_MAX {
        return Err(tr("Arquivo grande demais (até 10 GB).").into());
    }
    let name = local
        .file_name()
        .map(|n| papeo_core::safe_file_name(&n.to_string_lossy()))
        .and_then(|n| core::clean_name(&n))
        .ok_or(tr("Escolha um arquivo."))?;
    let c = creds(&app, &id)?;
    let reg = Registered::new(&app, &id, &transfer);
    let client = talk::http()?;
    let report = reporter(&app, &transfer, size);
    Sending {
        client: &client,
        c: &c,
        local: &local,
        size,
        cancel: &reg.cancel,
        report: &report,
        single_max: core::SINGLE_PUT_MAX,
    }
    .upload(&folder, &name, conflict, etag.as_deref())
    .await
}

/// Cancela um envio em andamento.
#[tauri::command]
pub async fn cloud_transfer_cancel(app: AppHandle, transfer: String) -> CmdResult<()> {
    let transfers = app.state::<Transfers>();
    let map = transfers.0.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, cancel)) = map.get(&transfer) {
        cancel.store(true, Ordering::SeqCst);
    }
    Ok(())
}

/// Cancela os envios de uma conta (`None` = todas): ao desconectar e em
/// "Esqueci o PIN". O bloqueio não cancela: o envio termina (R28).
pub fn cancel_transfers(app: &AppHandle, id: Option<&str>) {
    if let Some(transfers) = app.try_state::<Transfers>() {
        let map = transfers.0.lock().unwrap_or_else(|e| e.into_inner());
        for (account, cancel) in map.values() {
            if id.is_none_or(|id| id == account) {
                cancel.store(true, Ordering::SeqCst);
            }
        }
    }
}

fn exists_error() -> String {
    tr("Já existe um item com esse nome nesta pasta.").into()
}

/// Cria uma pasta (R15).
#[tauri::command]
pub async fn cloud_mkdir(
    app: AppHandle,
    id: String,
    folder: String,
    name: String,
) -> CmdResult<String> {
    unlocked(&app)?;
    let folder = core::clean_path(&folder).ok_or(tr("Caminho inválido."))?;
    let name = core::clean_name(&name).ok_or(tr("Nome inválido."))?;
    let c = creds(&app, &id)?;
    mkcol(&talk::http()?, &c, core::join(&folder, &name)).await
}

async fn mkcol(client: &reqwest::Client, c: &Creds, target: String) -> CmdResult<String> {
    let res = talk::send(c, client.request(method("MKCOL"), files_url(c, &target)?))
        .await
        .map_err(fail)?;
    match res.status().as_u16() {
        201 => Ok(target),
        405 => Err(exists_error()),
        code => Err(refused(code)),
    }
}

/// Renomeia, move ou copia (`copy`) `path` para `folder/name`, sem nunca
/// sobrescrever (`Overwrite: F`, R15).
#[tauri::command]
pub async fn cloud_move(
    app: AppHandle,
    id: String,
    path: String,
    folder: String,
    name: String,
    copy: bool,
) -> CmdResult<String> {
    unlocked(&app)?;
    let path = core::clean_path(&path)
        .filter(|p| !p.is_empty())
        .ok_or(tr("Caminho inválido."))?;
    let folder = core::clean_path(&folder).ok_or(tr("Caminho inválido."))?;
    let name = core::clean_name(&name).ok_or(tr("Nome inválido."))?;
    if core::into_itself(&path, &folder) {
        return Err(tr("Uma pasta não pode ir para dentro dela mesma.").into());
    }
    let target = core::join(&folder, &name);
    if target == path {
        return Ok(target);
    }
    let c = creds(&app, &id)?;
    relocate(&talk::http()?, &c, &path, target, copy).await
}

/// `MOVE`/`COPY` sem nunca sobrescrever o destino (`Overwrite: F`).
async fn relocate(
    client: &reqwest::Client,
    c: &Creds,
    path: &str,
    target: String,
    copy: bool,
) -> CmdResult<String> {
    let res = talk::send(
        c,
        client
            .request(
                method(if copy { "COPY" } else { "MOVE" }),
                files_url(c, path)?,
            )
            .header("Destination", files_url(c, &target)?.to_string())
            .header("Overwrite", "F")
            .timeout(Duration::from_secs(600)),
    )
    .await
    .map_err(fail)?;
    match res.status().as_u16() {
        201 | 204 => Ok(target),
        412 => Err(exists_error()),
        code => Err(refused(code)),
    }
}

/// Exclui (vai para a lixeira do Nextcloud, R16).
#[tauri::command]
pub async fn cloud_delete(app: AppHandle, id: String, path: String) -> CmdResult<()> {
    unlocked(&app)?;
    let path = core::clean_path(&path)
        .filter(|p| !p.is_empty())
        .ok_or(tr("Caminho inválido."))?;
    let c = creds(&app, &id)?;
    let client = talk::http()?;
    let res = talk::send(&c, client.delete(files_url(&c, &path)?))
        .await
        .map_err(fail)?;
    match res.status().as_u16() {
        200..=299 => Ok(()),
        code => Err(refused(code)),
    }
}

/// Escolhe no computador os arquivos a enviar (diálogo do sistema aberto pelo
/// backend, como em Documentos: a camada `docs` não ganha o diálogo).
#[tauri::command]
pub async fn cloud_pick(app: AppHandle) -> CmdResult<Vec<String>> {
    use tauri_plugin_dialog::DialogExt;
    unlocked(&app)?;
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = app2.dialog().file();
        if let Some(w) = app2.get_webview_window("main") {
            dialog = dialog.set_parent(&w);
        }
        dialog
            .blocking_pick_files()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| p.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use papeo_core::talk::TalkAccount;
    use std::io::{BufRead, BufReader, Read, Write};

    #[test]
    fn cloud_auth_refusal_is_marked_only_for_401_and_403() {
        assert_eq!(
            auth_mark(refused(401)),
            format!("{AUTH_MARK}{}", refused(401))
        );
        assert_eq!(
            auth_mark(refused(403)),
            format!("{AUTH_MARK}{}", refused(403))
        );
        assert_eq!(auth_mark(refused(404)), refused(404));
        assert_eq!(auth_mark("sem rede".into()), "sem rede");
    }

    /// Pedido recebido pelo servidor de teste.
    #[derive(Debug)]
    struct Got {
        line: String,
        head: Vec<String>,
        body_len: usize,
    }

    impl Got {
        fn header(&self, name: &str) -> Option<&str> {
            let prefix = format!("{}:", name.to_ascii_lowercase());
            self.head.iter().find_map(|l| {
                l.to_ascii_lowercase()
                    .starts_with(&prefix)
                    .then(|| l[prefix.len()..].trim())
            })
        }
    }

    /// Servidor que responde, em ordem, um pedido por conexão com cada
    /// resposta de `replies` (status e corpo).
    fn server(replies: Vec<(u16, &'static str)>) -> (String, std::thread::JoinHandle<Vec<Got>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let mut got = Vec::new();
            for (code, body) in replies {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let mut head = Vec::new();
                loop {
                    let mut l = String::new();
                    if reader.read_line(&mut l).unwrap_or(0) == 0 || l == "\r\n" {
                        break;
                    }
                    head.push(l.trim_end().to_owned());
                }
                let mut req = Got {
                    line: line.trim_end().to_owned(),
                    head,
                    body_len: 0,
                };
                let len: usize = req
                    .header("content-length")
                    .map(|v| v.parse().unwrap())
                    .unwrap_or(0);
                let mut buf = vec![0u8; len];
                req.body_len = match reader.read_exact(&mut buf) {
                    Ok(()) => len,
                    Err(_) => usize::MAX,
                };
                let reply = format!(
                    "HTTP/1.1 {code} X\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                );
                let mut stream = stream;
                let _ = stream.write_all(reply.as_bytes());
                got.push(req);
            }
            got
        });
        (format!("http://{addr}"), handle)
    }

    fn creds(server: &str) -> Creds {
        Creds {
            account: TalkAccount {
                server: server.to_owned(),
                user: "ana".into(),
                uid: "ana".into(),
                site: true,
            },
            password: "senha-de-app".into(),
        }
    }

    const FOUND: &str = r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/remote.php/dav/files/ana/Docs/a.txt</d:href><d:propstat><d:prop><d:getetag>"e9"</d:getetag><d:resourcetype/></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;

    /// Envia `size` bytes de um arquivo temporário para `Docs/a.txt`.
    fn send(
        replies: Vec<(u16, &'static str)>,
        size: u64,
        single_max: u64,
        conflict: Conflict,
        etag: Option<&str>,
        cancel: bool,
    ) -> (CmdResult<Uploaded>, Vec<Got>, Vec<u64>) {
        let dir =
            std::env::temp_dir().join(format!("papeo-cloud-test-{}", papeo_core::new_item_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let local = dir.join("a.txt");
        std::fs::write(&local, vec![b'x'; size as usize]).unwrap();
        let (base, handle) = server(replies);
        let c = creds(&base);
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let flag = Arc::new(AtomicBool::new(cancel));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        let report: Report = Arc::new(move |n| seen2.lock().unwrap().push(n));
        let result = tauri::async_runtime::block_on(
            Sending {
                client: &client,
                c: &c,
                local: &local,
                size,
                cancel: &flag,
                report: &report,
                single_max,
            }
            .upload("Docs", "a.txt", conflict, etag),
        );
        let got = handle.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let seen = seen.lock().unwrap().clone();
        (result, got, seen)
    }

    fn done(r: &CmdResult<Uploaded>) -> Option<&str> {
        match r {
            Ok(Uploaded::Done { path }) => Some(path),
            _ => None,
        }
    }

    #[test]
    fn cloud_upload_never_overwrites_without_asking() {
        // R13: envio novo com `If-None-Match: *`, o arquivo inteiro.
        let (r, got, seen) = send(vec![(201, "")], 5, 100, Conflict::Ask, None, false);
        assert_eq!(done(&r), Some("Docs/a.txt"));
        assert!(got[0]
            .line
            .starts_with("PUT /remote.php/dav/files/ana/Docs/a.txt "));
        assert_eq!(got[0].header("if-none-match"), Some("*"));
        assert_eq!(got[0].body_len, 5);
        assert_eq!(seen.last(), Some(&5));

        // Já existe: pergunta, com o ETag atual.
        let (r, got, _) = send(
            vec![(412, ""), (207, FOUND)],
            5,
            100,
            Conflict::Ask,
            None,
            false,
        );
        match r {
            Ok(Uploaded::Exists { name, etag }) => {
                assert_eq!(name, "a.txt");
                assert_eq!(etag, "\"e9\"");
            }
            _ => panic!("esperava a pergunta"),
        }
        assert!(got[1].line.starts_with("PROPFIND "));
    }

    #[test]
    fn cloud_upload_keeps_both_or_replaces_the_seen_version() {
        // Manter os dois: " (2)" sem sobrescrever.
        let (r, got, _) = send(
            vec![(412, ""), (201, "")],
            3,
            100,
            Conflict::Keep,
            None,
            false,
        );
        assert_eq!(done(&r), Some("Docs/a (2).txt"));
        assert!(got[1]
            .line
            .starts_with("PUT /remote.php/dav/files/ana/Docs/a%20(2).txt "));
        assert_eq!(got[1].header("if-none-match"), Some("*"));

        // Substituir: só a versão vista (`If-Match`).
        let (r, got, _) = send(
            vec![(204, "")],
            3,
            100,
            Conflict::Replace,
            Some("\"e9\""),
            false,
        );
        assert_eq!(done(&r), Some("Docs/a.txt"));
        assert_eq!(got[0].header("if-match"), Some("\"e9\""));
        assert_eq!(got[0].header("if-none-match"), None);

        // Mudou no servidor: nada é substituído.
        let (r, _, _) = send(
            vec![(412, "")],
            3,
            100,
            Conflict::Replace,
            Some("\"e9\""),
            false,
        );
        assert!(r.is_err());
        // Substituir sem ETag é recusado sem pedido algum.
        let (r, got, _) = send(vec![], 3, 100, Conflict::Replace, None, false);
        assert!(r.is_err() && got.is_empty());
    }

    #[test]
    fn cloud_upload_cancelled_sends_no_whole_file() {
        let (r, got, _) = send(vec![(201, "")], 5, 100, Conflict::Ask, None, true);
        assert_eq!(r.err().as_deref(), Some(cancelled_error().as_str()));
        // O servidor nunca recebe o corpo completo.
        assert!(got.iter().all(|g| g.body_len != 5));
    }

    #[test]
    fn cloud_upload_in_parts_moves_without_overwriting() {
        // R14: acima do limite, partes de 10 MB e `MOVE` com `Overwrite: F`.
        let size = core::PART_SIZE + 7;
        let (r, got, seen) = send(
            vec![
                (404, ""),
                (201, ""),
                (201, ""),
                (201, ""),
                (404, ""),
                (201, ""),
            ],
            size,
            0,
            Conflict::Ask,
            None,
            false,
        );
        assert_eq!(done(&r), Some("Docs/a.txt"));
        let lines: Vec<&str> = got
            .iter()
            .map(|g| g.line.split(' ').next().unwrap())
            .collect();
        assert_eq!(
            lines,
            ["PROPFIND", "MKCOL", "PUT", "PUT", "PROPFIND", "MOVE"]
        );
        assert!(got[2].line.contains("/00001 "));
        assert_eq!(got[2].body_len as u64, core::PART_SIZE);
        assert!(got[3].line.contains("/00002 "));
        assert_eq!(got[3].body_len, 7);
        assert!(got[5].line.contains("/.file "));
        assert_eq!(got[5].header("overwrite"), Some("F"));
        assert_eq!(
            got[5].header("oc-total-length"),
            Some(size.to_string().as_str())
        );
        assert!(got[5]
            .header("destination")
            .is_some_and(|d| d.ends_with("/remote.php/dav/files/ana/Docs/a.txt")));
        assert_eq!(seen.last(), Some(&size));

        // Já existe: pergunta antes de enviar parte alguma.
        let (r, got, _) = send(
            vec![(207, FOUND), (207, FOUND)],
            size,
            0,
            Conflict::Ask,
            None,
            false,
        );
        assert!(matches!(r, Ok(Uploaded::Exists { .. })));
        assert_eq!(got.len(), 2);

        // Apareceu durante o envio das partes: nada de MOVE, pergunta.
        let (r, got, _) = send(
            vec![
                (404, ""),
                (201, ""),
                (201, ""),
                (201, ""),
                (207, FOUND),
                (204, ""),
                (207, FOUND),
            ],
            size,
            0,
            Conflict::Ask,
            None,
            false,
        );
        assert!(matches!(r, Ok(Uploaded::Exists { .. })));
        assert!(got.iter().all(|g| !g.line.starts_with("MOVE")));
        assert!(got[5]
            .line
            .starts_with("DELETE /remote.php/dav/uploads/ana/papeo-"));

        // Falha numa parte: a pasta de envio é apagada.
        let (r, got, _) = send(
            vec![(404, ""), (201, ""), (507, ""), (204, "")],
            size,
            0,
            Conflict::Ask,
            None,
            false,
        );
        assert!(r.is_err());
        assert!(got[3]
            .line
            .starts_with("DELETE /remote.php/dav/uploads/ana/papeo-"));
    }

    #[test]
    fn cloud_move_and_mkdir_never_overwrite() {
        // R15: `Overwrite: F`; 412 vira "já existe", e o MKCOL 405 também.
        let (base, handle) = server(vec![(201, ""), (412, ""), (405, "")]);
        let c = creds(&base);
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let (moved, taken, folder) = tauri::async_runtime::block_on(async {
            (
                relocate(&client, &c, "Docs/a.txt", "Fotos/a.txt".into(), false).await,
                relocate(&client, &c, "Docs/a.txt", "Fotos/a.txt".into(), true).await,
                mkcol(&client, &c, "Fotos".into()).await,
            )
        });
        let got = handle.join().unwrap();
        assert_eq!(moved.as_deref(), Ok("Fotos/a.txt"));
        assert!(got[0]
            .line
            .starts_with("MOVE /remote.php/dav/files/ana/Docs/a.txt "));
        assert_eq!(got[0].header("overwrite"), Some("F"));
        assert!(got[0]
            .header("destination")
            .is_some_and(|d| d.ends_with("/remote.php/dav/files/ana/Fotos/a.txt")));
        assert_eq!(taken, Err(exists_error()));
        assert!(got[1].line.starts_with("COPY "));
        assert_eq!(folder, Err(exists_error()));
        assert!(got[2]
            .line
            .starts_with("MKCOL /remote.php/dav/files/ana/Fotos "));
    }

    /// Contra um Nextcloud de verdade (`PAPEO_NC_URL`, `PAPEO_NC_USER`,
    /// `PAPEO_NC_PASS`); fora do `cargo test` comum. Trabalha numa pasta
    /// nova e a apaga no fim.
    #[test]
    #[ignore]
    fn real_nextcloud_upload_and_organize() {
        let (Ok(server), Ok(user), Ok(password)) = (
            std::env::var("PAPEO_NC_URL"),
            std::env::var("PAPEO_NC_USER"),
            std::env::var("PAPEO_NC_PASS"),
        ) else {
            return;
        };
        let c = Creds {
            account: TalkAccount {
                server,
                uid: user.clone(),
                user,
                site: true,
            },
            password,
        };
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let dir = std::env::temp_dir().join(format!("papeo-real-{}", papeo_core::new_item_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let base = format!("papeo-teste-{}", papeo_core::new_item_id());
        let flag = Arc::new(AtomicBool::new(false));
        let report: Report = Arc::new(|_| {});
        let up = |local: PathBuf,
                  single_max: u64,
                  name: &'static str,
                  conflict: Conflict,
                  etag: Option<String>| {
            let (c, client, flag, report, base) = (&c, &client, &flag, &report, &base);
            async move {
                let size = std::fs::metadata(&local).unwrap().len();
                Sending {
                    client,
                    c,
                    local: &local,
                    size,
                    cancel: flag,
                    report,
                    single_max,
                }
                .upload(base, name, conflict, etag.as_deref())
                .await
            }
        };
        let small = dir.join("a.txt");
        let big = dir.join("big.bin");
        tauri::async_runtime::block_on(async {
            mkcol(&client, &c, base.clone()).await.unwrap();
            assert!(mkcol(&client, &c, base.clone()).await.is_err());

            // Arquivo pequeno: novo, depois "já existe" sem sobrescrever.
            std::fs::write(&small, b"12345").unwrap();
            let a = format!("{base}/a.txt");
            let r = up(small.clone(), u64::MAX, "a.txt", Conflict::Ask, None)
                .await
                .unwrap();
            assert!(matches!(r, Uploaded::Done { ref path } if *path == a));
            assert_eq!(stat(&c, &a).await.unwrap().size, 5);
            let etag = match up(small.clone(), u64::MAX, "a.txt", Conflict::Ask, None)
                .await
                .unwrap()
            {
                Uploaded::Exists { etag, .. } => etag,
                _ => panic!("esperava Exists"),
            };
            assert_eq!(etag, stat(&c, &a).await.unwrap().etag);

            // Substituir só a versão vista (If-Match).
            std::fs::write(&small, b"123456789").unwrap();
            let stale = up(
                small.clone(),
                u64::MAX,
                "a.txt",
                Conflict::Replace,
                Some("\"velha\"".into()),
            )
            .await;
            assert!(stale.is_err());
            assert_eq!(stat(&c, &a).await.unwrap().size, 5);
            up(
                small.clone(),
                u64::MAX,
                "a.txt",
                Conflict::Replace,
                Some(etag.clone()),
            )
            .await
            .unwrap();
            assert_eq!(stat(&c, &a).await.unwrap().size, 9);
            let again = up(
                small.clone(),
                u64::MAX,
                "a.txt",
                Conflict::Replace,
                Some(etag),
            )
            .await;
            assert!(again.is_err(), "a ETag antiga não pode substituir de novo");

            // Manter os dois: outro nome, o original intacto.
            let r = up(small.clone(), u64::MAX, "a.txt", Conflict::Keep, None)
                .await
                .unwrap();
            let Uploaded::Done { path: kept } = r else {
                panic!()
            };
            assert_ne!(kept, a);
            assert!(kept.starts_with(&base));

            // Em partes (chunking v2): novo, "já existe", substituir.
            let size = core::PART_SIZE + 7;
            std::fs::write(&big, vec![b'y'; size as usize]).unwrap();
            let b = format!("{base}/big.bin");
            up(big.clone(), 0, "big.bin", Conflict::Ask, None)
                .await
                .unwrap();
            assert_eq!(stat(&c, &b).await.unwrap().size, size);
            let etag = match up(big.clone(), 0, "big.bin", Conflict::Ask, None)
                .await
                .unwrap()
            {
                Uploaded::Exists { etag, .. } => etag,
                _ => panic!("esperava Exists"),
            };
            let stale = up(
                big.clone(),
                0,
                "big.bin",
                Conflict::Replace,
                Some("\"velha\"".into()),
            )
            .await;
            assert!(stale.is_err());
            std::fs::write(&big, vec![b'z'; (size + 1) as usize]).unwrap();
            up(big.clone(), 0, "big.bin", Conflict::Replace, Some(etag))
                .await
                .unwrap();
            assert_eq!(stat(&c, &b).await.unwrap().size, size + 1);

            // Mover e copiar nunca sobrescrevem.
            assert!(relocate(&client, &c, &a, kept.clone(), false)
                .await
                .is_err());
            assert!(relocate(&client, &c, &a, kept.clone(), true).await.is_err());
            let moved = format!("{base}/b.txt");
            relocate(&client, &c, &a, moved.clone(), false)
                .await
                .unwrap();
            assert_eq!(stat(&c, &moved).await.unwrap().size, 9);
            assert!(stat(&c, &a).await.is_err());

            let _ = talk::send(&c, client.delete(files_url(&c, &base).unwrap())).await;
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// O `nextcloud.cfg` do cliente oficial instalado nesta máquina (R9,
    /// R10): contas e pastas lidas e cada pasta resolvendo dentro dela.
    /// Fora do `cargo test` comum; só conta, nunca mostra endereço,
    /// usuário ou caminho.
    #[test]
    #[ignore]
    fn real_client_cfg_is_read() {
        let path = client_cfg().unwrap();
        let text = std::fs::read_to_string(&path).expect("cliente oficial sem nextcloud.cfg");
        assert!(text.len() as u64 <= CFG_MAX);
        let accounts = core::parse_client_cfg(&text);
        assert!(!accounts.is_empty(), "nenhuma conta lida");
        let mut folders = 0;
        let mut files = 0;
        for a in &accounts {
            assert!(a.server.starts_with("https://") && !a.user.is_empty());
            let found = core::folders_for(&accounts, &a.server, &a.user);
            assert_eq!(found.len(), a.folders.len());
            for f in &a.folders {
                folders += 1;
                assert!(f.local.is_dir(), "pasta sincronizada sem pasta local");
                // Um arquivo do topo da pasta resolve para dentro dela.
                let Some(entry) = std::fs::read_dir(&f.local)
                    .unwrap()
                    .flatten()
                    .find(|e| e.file_type().is_ok_and(|t| t.is_file()))
                else {
                    continue;
                };
                let name = entry.file_name().to_string_lossy().into_owned();
                let remote = core::join(&f.remote, &name);
                let (real, meta) = local_file(&found, &remote).expect("arquivo não resolvido");
                assert!(meta.is_file());
                assert!(std::fs::canonicalize(&real)
                    .unwrap()
                    .starts_with(std::fs::canonicalize(&f.local).unwrap()));
                files += 1;
            }
        }
        eprintln!(
            "contas: {}, pastas: {folders}, arquivos conferidos: {files}",
            accounts.len()
        );
    }
}
