//! Arquivos do Nextcloud (spec 51, etapa 1): listar, buscar, favoritos,
//! compartilhados comigo, miniaturas, abrir e baixar pela WebDAV com a
//! senha de app do Login Flow v2 (a mesma do Talk, spec 29), e o arquivo
//! local quando o cliente oficial do Nextcloud já o sincroniza (só lê a
//! configuração dele). A leitura das respostas fica em
//! `papeo_core::cloud_files`.
//!
//! Locks: o do estado só por um instante (ler a conta); nunca durante rede
//! ou disco. Nada de nome ou caminho de arquivo no log (R33).

use crate::state::AppState;
use crate::talk::{self, Creds, Fail};
use papeo_core::cloud_files::{self as core, Entry, SyncFolder};
use papeo_core::i18n::{tr, trf};
use papeo_core::ServiceKind;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{AppHandle, Manager};

type CmdResult<T> = Result<T, String>;

/// Teto de uma resposta da WebDAV (pasta enorme, busca).
const XML_MAX: usize = 16 * 1024 * 1024;
/// Teto do `nextcloud.cfg` lido.
const CFG_MAX: u64 = 1024 * 1024;

fn unlocked(app: &AppHandle) -> CmdResult<()> {
    if app.state::<AppState>().lock().locked {
        Err(tr("Desbloqueie o Papeo primeiro.").into())
    } else {
        Ok(())
    }
}

/// Conta e senha de app, com a mensagem dos arquivos.
fn creds(app: &AppHandle, id: &str) -> CmdResult<Creds> {
    talk::creds(app, id).map_err(|_| tr("Conecte o Nextcloud para ver os arquivos.").into())
}

fn refused(code: u16) -> String {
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

fn fail(f: Fail) -> String {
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
fn files_url(c: &Creds, path: &str) -> CmdResult<reqwest::Url> {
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
    let client = talk::http()?;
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
async fn stat(c: &Creds, path: &str) -> CmdResult<Entry> {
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
fn synced_folders(c: &Creds) -> Vec<SyncFolder> {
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
fn local_file(folders: &[SyncFolder], path: &str) -> Option<(PathBuf, std::fs::Metadata)> {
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

fn mtime(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}

/// Tipos que o Papeo abre direto do arquivo local do cliente oficial. O
/// resto nunca vai ao app do sistema por um clique (um `.exe` ou `.lnk`
/// sincronizado rodaria): segue pela visualização, como do servidor.
fn opens_locally(path: &Path) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    matches!(ext.as_str(), "pdf" | "xlsx" | "csv" | "docx")
}

/// Abre um arquivo local no leitor ou editor do Papeo pelo tipo.
async fn open_local(app: &AppHandle, local: &Path) -> CmdResult<()> {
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

/// Contas Nextcloud (para o seletor da tela Documentos).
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
    .await?;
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
    .await?;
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
    let data = talk::ocs(&c, client.get(u)).await.map_err(fail)?;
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
    let entries = dav(&c, "SEARCH", u, None, body).await?;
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
    let found = {
        let path = path.clone();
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
    };
    if let Some(local) = found {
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
async fn stream_to(mut res: reqwest::Response, path: &Path, free: Option<u64>) -> CmdResult<()> {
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
