//! Editar no Papeo um arquivo do Nextcloud e salvar de volta (spec 51,
//! etapa 3, R18–R22 e R29).
//!
//! "Editar no Papeo" baixa uma cópia de trabalho em
//! `app_local_data_dir/cloud-work/<id>/<nome>` e a abre no editor de
//! sempre (planilha, documento ou PDF). Cada gravação do editor nesse
//! arquivo chama [`saved`], que envia a cópia ao servidor com `If-Match` e o
//! ETag da versão aberta: nada é sobrescrito se o arquivo mudou lá (412). A
//! janela mostra o estado pela [`CloudSaveBar`] (evento [`SAVED_EVENT`]).
//!
//! Locks: o registro tem `Mutex` próprio, nunca junto do estado nem durante
//! rede ou disco. Nada de nome ou caminho no log (R33).

use crate::cloud::{self, Sending};
use crate::talk;
use papeo_core::cloud_files as core;
use papeo_core::i18n::tr;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::{AppHandle, Emitter, Manager, Webview};

/// O estado do envio de uma cópia mudou (`{ info }`); a janela relê o seu.
pub const SAVED_EVENT: &str = "papeo://cloud-saved";
/// Fechar com alteração não enviada: a janela pergunta (R21).
pub const UNSENT_EVENT: &str = "papeo://cloud-unsent";

/// Teto da cópia de trabalho (o do leitor de PDF; as planilhas e os
/// documentos têm os seus, menores, conferidos ao abrir).
const EDIT_MAX: u64 = 500 * 1024 * 1024;

type CmdResult<T> = Result<T, String>;

#[derive(Clone, Copy, Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// A última gravação está no servidor.
    Saved,
    Sending,
    /// Falhou (sem rede, servidor fora): "Tentar de novo" (R21).
    Failed,
    /// Mudou no servidor (412): "Salvar como cópia" (R20).
    Conflict,
}

struct Work {
    id: String,
    /// Caminho no servidor.
    server: String,
    etag: String,
    /// Pasta da cópia (`cloud-work/<id>`), apagada ao fechar.
    dir: PathBuf,
    state: State,
    error: Option<String>,
    /// Outra gravação chegou durante o envio: envia de novo no fim.
    again: bool,
    /// A janela fechou durante o envio: decide a cópia no fim.
    closed: bool,
    /// A pessoa escolheu "Fechar sem enviar" (ou a janela trocou de
    /// arquivo): nada a guardar.
    discarded: bool,
    /// Para o envio em curso (descartar, desconectar, "Esqueci o PIN").
    cancel: Arc<AtomicBool>,
}

/// O que a tela mostra de uma entrada (lido sem segurar o registro).
struct Shown {
    id: String,
    server: String,
    state: State,
    error: Option<String>,
}

impl Work {
    fn shown(&self) -> Shown {
        Shown {
            id: self.id.clone(),
            server: self.server.clone(),
            state: if self.again {
                State::Sending
            } else {
                self.state
            },
            error: self.error.clone(),
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkInfo {
    /// Nome da conta no Papeo.
    account: String,
    /// Pasta no servidor (`""` = a pasta da pessoa).
    folder: String,
    name: String,
    state: State,
    error: Option<String>,
}

#[derive(Default)]
pub struct Works(Mutex<HashMap<PathBuf, Work>>);

fn works(app: &AppHandle) -> Option<MutexGuard<'_, HashMap<PathBuf, Work>>> {
    app.try_state::<Works>()
        .map(|w| w.inner().0.lock().unwrap_or_else(|e| e.into_inner()))
}

fn root(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|d| d.join("cloud-work"))
}

/// Caminho como o registro guarda (resolvido, sem `\\?\`).
fn key(path: &Path) -> PathBuf {
    crate::sheets::plain_path(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
}

/// Ao abrir o app: o registro e as sobras de antes apagadas (R29).
pub fn init(app: &AppHandle) {
    app.manage(Works::default());
    if let Some(root) = root(app) {
        let _ = std::fs::remove_dir_all(root);
    }
}

/// É uma cópia de trabalho? ("Esqueci o PIN" fecha a janela.)
pub fn is_work(app: &AppHandle, path: &Path) -> bool {
    root(app).is_some_and(|r| key(path).starts_with(key(&r)))
}

/// Alteração gravada no computador mas ainda não no servidor.
pub fn unsent(app: &AppHandle, path: &Path) -> bool {
    let k = key(path);
    works(app)
        .and_then(|m| m.get(&k).map(|w| w.state != State::Saved || w.again))
        .unwrap_or(false)
}

/// Caminho do arquivo da janela `label` de um editor.
fn label_path(label: &str) -> Option<PathBuf> {
    if label.starts_with(crate::sheets::PREFIX) {
        crate::sheets::path_of(label)
    } else if label.starts_with(crate::writer::PREFIX) {
        crate::writer::path_of(label)
    } else if label.starts_with(crate::pdf::PREFIX) {
        crate::pdf::path_of(label)
    } else {
        None
    }
}

/// Alguma gravação ainda não chegou ao Nextcloud, com ou sem janela aberta
/// (a instalação sozinha espera; spec 10, R11).
pub fn any_unsent(app: &AppHandle) -> bool {
    works(app).is_some_and(|m| m.values().any(|w| w.state != State::Saved || w.again))
}

/// A janela `label` tem gravação fora do Nextcloud: fechar e sair do app
/// perguntam antes (R21), por qualquer caminho.
pub fn label_unsent(app: &AppHandle, label: &str) -> bool {
    label_path(label).is_some_and(|p| unsent(app, &p))
}

/// Para os envios de uma conta (`None` = todas).
pub fn cancel_account(app: &AppHandle, id: Option<&str>) {
    if let Some(m) = works(app) {
        for w in m.values().filter(|w| id.is_none_or(|id| id == w.id)) {
            w.cancel.store(true, Ordering::SeqCst);
        }
    }
}

/// "Esqueci o PIN": as janelas já fecharam (`close_attachments`); para os
/// envios e apaga as cópias. Se o sistema ainda segura um arquivo (envio
/// terminando), a sobra sai na próxima abertura do app.
pub fn forget_all(app: &AppHandle) -> Result<(), String> {
    cancel_account(app, None);
    if let Some(mut m) = works(app) {
        m.clear();
    }
    if let Some(root) = root(app).filter(|r| r.exists()) {
        if std::fs::remove_dir_all(&root).is_err() {
            eprintln!("papeo: cópias do Nextcloud em uso; saem ao abrir o app");
        }
    }
    Ok(())
}

/// Gravação que não chegou ao Nextcloud e cuja janela já fechou sem a
/// pessoa descartar (saída do app no meio do envio): vai para Downloads em
/// vez de sumir.
fn rescue(app: &AppHandle, local: &Path) {
    let downloads = crate::downloads::downloads_dir(app);
    let name = local
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let _ = std::fs::create_dir_all(&downloads);
    if let Ok((target, file)) = papeo_core::create_unique(
        &downloads,
        &papeo_core::safe_file_name(&name),
        &crate::downloads::reserved(app),
    ) {
        drop(file);
        if std::fs::copy(local, &target).is_err() {
            let _ = std::fs::remove_file(&target);
        }
    }
}

/// Tira a entrada do registro e apaga a pasta (guardando antes, se for o
/// caso, a gravação não enviada).
fn finish(app: &AppHandle, k: &Path) {
    let gone = works(app).and_then(|mut m| m.remove(k));
    if let Some(w) = gone {
        if w.state != State::Saved && !w.discarded {
            rescue(app, k);
        }
        let _ = std::fs::remove_dir_all(w.dir);
    }
}

/// A janela do editor fechou: a cópia sai (no fim do envio, se houver um).
pub fn closed(app: &AppHandle, path: &Path) {
    let k = key(path);
    let sending = {
        let Some(mut m) = works(app) else { return };
        match m.get_mut(&k) {
            Some(w) if w.state == State::Sending => {
                w.closed = true;
                true
            }
            Some(_) => false,
            None => return,
        }
    };
    if !sending {
        finish(app, &k);
    }
}

/// A janela passou a ser de outro arquivo ("Salvar como" no computador):
/// a cópia de trabalho deixa de valer.
/// Devolve se desligou uma cópia: o editor chama `refresh_bars` depois de
/// passar a janela para o arquivo novo.
#[must_use]
pub fn moved(app: &AppHandle, old: Option<&Path>, new: &Path) -> bool {
    let Some(old) = old else { return false };
    let (ko, kn) = (key(old), key(new));
    if ko == kn {
        return false;
    }
    let found = works(app).is_some_and(|mut m| match m.get_mut(&ko) {
        Some(w) => {
            // O arquivo novo tem tudo: nada a guardar da cópia.
            w.discarded = true;
            w.cancel.store(true, Ordering::SeqCst);
            true
        }
        None => false,
    });
    if found {
        closed(app, &ko);
    }
    found
}

/// As faixas das janelas dos editores releem o próprio estado (a de uma
/// janela que deixou a cópia some).
pub fn refresh_bars(app: &AppHandle) {
    let _ = app.emit_filter(SAVED_EVENT, (), editors);
}

/// Só as janelas dos editores (nunca os sites das contas).
fn editors(target: &tauri::EventTarget) -> bool {
    match target {
        tauri::EventTarget::WebviewWindow { label } | tauri::EventTarget::Webview { label } => [
            crate::sheets::PREFIX,
            crate::writer::PREFIX,
            crate::pdf::PREFIX,
        ]
        .iter()
        .any(|p| label.starts_with(p)),
        _ => false,
    }
}

fn info_of(app: &AppHandle, w: &Shown) -> WorkInfo {
    let account = app
        .state::<crate::state::AppState>()
        .lock()
        .service(&w.id)
        .map(|s| s.name.clone())
        .unwrap_or_default();
    WorkInfo {
        account,
        folder: core::parent_of(&w.server).to_owned(),
        name: core::name_of(&w.server).to_owned(),
        state: w.state,
        error: w.error.clone(),
    }
}

#[derive(Clone, Serialize)]
struct Saved {
    info: WorkInfo,
}

fn publish(app: &AppHandle, k: &Path) {
    let snapshot = works(app).and_then(|m| m.get(k).map(Work::shown));
    // Nome da conta lido fora do lock do registro.
    if let Some(w) = snapshot {
        let info = info_of(app, &w);
        // Cada janela de editor relê o próprio estado.
        let _ = app.emit_filter(SAVED_EVENT, Saved { info }, editors);
    }
}

/// O editor gravou `path`: se for uma cópia de trabalho, envia ao servidor
/// (R19). Chamada fora de qualquer lock do estado.
pub fn saved(app: &AppHandle, path: &Path) {
    let k = key(path);
    let start = {
        let Some(mut m) = works(app) else { return };
        let Some(w) = m.get_mut(&k) else { return };
        if w.state == State::Sending {
            w.again = true;
            false
        } else {
            w.state = State::Sending;
            w.error = None;
            true
        }
    };
    // O editor pode chamar com o lock da edição: o aviso (que lê o estado)
    // e o envio vão numa tarefa.
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        publish(&app, &k);
        if start {
            send_loop(&app, k).await;
        }
    });
}

/// Envia até não sobrar gravação nova; depois publica o estado.
async fn send_loop(app: &AppHandle, k: PathBuf) {
    loop {
        let Some((id, server, etag, cancel)) = works(app).and_then(|m| {
            m.get(&k).map(|w| {
                (
                    w.id.clone(),
                    w.server.clone(),
                    w.etag.clone(),
                    w.cancel.clone(),
                )
            })
        }) else {
            return;
        };
        let result = put(app, &id, &k, &server, ("If-Match", etag), &cancel).await;
        let (again, closed) = {
            let Some(mut m) = works(app) else { return };
            let Some(w) = m.get_mut(&k) else { return };
            match result {
                Ok(Put::Done(etag)) => {
                    w.etag = etag;
                    w.state = State::Saved;
                }
                Ok(Put::Conflict) => w.state = State::Conflict,
                Err(e) => {
                    w.state = State::Failed;
                    w.error = Some(e);
                }
            }
            let again = std::mem::take(&mut w.again) && w.state == State::Saved && !w.discarded;
            if again {
                w.state = State::Sending;
            }
            (again, w.closed && !again)
        };
        if closed {
            finish(app, &k);
            return;
        }
        publish(app, &k);
        if !again {
            return;
        }
    }
}

enum Put {
    Done(String),
    Conflict,
}

/// Um `PUT` com a condição; o ETag novo vem na resposta ou num `PROPFIND`.
async fn put(
    app: &AppHandle,
    id: &str,
    local: &Path,
    server: &str,
    condition: (&'static str, String),
    cancel: &Arc<AtomicBool>,
) -> CmdResult<Put> {
    let wipes = crate::lock::wipes();
    let c = cloud::creds(app, id)?;
    let size = tokio::fs::metadata(local)
        .await
        .map_err(|e| e.to_string())?
        .len();
    let client = talk::http()?;
    let report: cloud::Report = Arc::new(|_| {});
    let (code, etag) = Sending {
        client: &client,
        c: &c,
        local,
        size,
        cancel,
        report: &report,
        single_max: u64::MAX,
    }
    .put_single(server, condition)
    .await?;
    if !talk::still_valid(app, id, &c, wipes) {
        return Err(tr("A conta mudou. Tente de novo.").into());
    }
    match code {
        200..=299 => {
            let etag = match etag {
                Some(e) => e,
                // Sem ETag na resposta (proxy): o do servidor só vale se for
                // do que acabou de ir; senão, pode ser de outra pessoa.
                None => {
                    let now = cloud::stat(&c, server).await?;
                    if now.size != size {
                        return Ok(Put::Conflict);
                    }
                    now.etag
                }
            };
            Ok(Put::Done(etag))
        }
        412 => Ok(Put::Conflict),
        code => Err(cloud::refused(code)),
    }
}

/// Baixa a cópia de trabalho e abre no editor (R18). Um arquivo que o
/// cliente oficial já tem na mesma versão abre direto (R22).
#[tauri::command]
pub async fn cloud_edit(app: AppHandle, id: String, path: String) -> CmdResult<()> {
    cloud::unlocked(&app)?;
    let path = core::clean_path(&path)
        .filter(|p| !p.is_empty())
        .ok_or(tr("Caminho inválido."))?;
    if !cloud::opens_locally(Path::new(&path)) {
        return Err(tr("O Papeo abre planilhas .xlsx ou .csv, documentos .docx e PDFs.").into());
    }
    let wipes = crate::lock::wipes();
    let c = cloud::creds(&app, &id)?;
    let entry = cloud::stat(&c, &path).await?;
    if entry.dir {
        return Err(tr("Escolha um arquivo.").into());
    }
    if entry.encrypted {
        return Err(tr("Este arquivo tem criptografia de ponta a ponta e só abre no site ou no app do Nextcloud.").into());
    }
    if entry.size > EDIT_MAX {
        return Err(tr("Arquivo grande demais para abrir pelo Papeo.").into());
    }
    if let Some(local) = cloud::synced_copy(c.clone(), &path, &entry).await {
        return cloud::open_local(&app, &local).await;
    }
    let root = root(&app).ok_or(tr("Não foi possível abrir o anexo."))?;
    let dir = root.join(papeo_core::new_item_id());
    let local = dir.join(papeo_core::safe_file_name(&entry.name));
    let cleanup = |dir: &Path| {
        let _ = std::fs::remove_dir_all(dir);
    };
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| e.to_string())?;
    // Só a pessoa lê a cópia (a gravação do editor troca o arquivo, então a
    // proteção fica na pasta).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for d in [&root, &dir] {
            let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700));
        }
    }
    let downloaded = async {
        let client = talk::http()?;
        let res = talk::send(
            &c,
            client
                .get(cloud::files_url(&c, &path)?)
                .timeout(std::time::Duration::from_secs(600)),
        )
        .await
        .map_err(cloud::fail)?;
        if !res.status().is_success() {
            return Err(cloud::refused(res.status().as_u16()));
        }
        // A versão aberta é a do download (o ETag do `GET`, se vier).
        let etag = res
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
            .unwrap_or_else(|| entry.etag.clone());
        // Também o teto da cópia: um servidor que informa tamanho menor não
        // enche o disco.
        let cap = EDIT_MAX.saturating_add(core::FREE_MARGIN);
        let free = crate::mail_offline::free_space(&dir).map_or(cap, |f| f.min(cap));
        cloud::stream_to(res, &local, Some(free)).await?;
        Ok::<_, String>(etag)
    }
    .await;
    let etag = match downloaded {
        Ok(etag) if talk::still_valid(&app, &id, &c, wipes) => etag,
        Ok(_) => {
            cleanup(&dir);
            return Err(tr("A conta mudou. Tente de novo.").into());
        }
        Err(e) => {
            cleanup(&dir);
            return Err(e);
        }
    };
    let k = key(&local);
    if let Some(mut m) = works(&app) {
        m.insert(
            k.clone(),
            Work {
                id,
                server: path,
                etag,
                dir: dir.clone(),
                state: State::Saved,
                error: None,
                again: false,
                closed: false,
                discarded: false,
                cancel: Arc::new(AtomicBool::new(false)),
            },
        );
    }
    if let Err(e) = cloud::open_local(&app, &k).await {
        if let Some(mut m) = works(&app) {
            m.remove(&k);
        }
        cleanup(&dir);
        return Err(e);
    }
    Ok(())
}

/// Caminho do arquivo aberto na janela do editor.
fn window_path(webview: &Webview) -> CmdResult<PathBuf> {
    label_path(webview.label()).ok_or_else(|| "io:closed".to_string())
}

/// A janela abriu uma cópia de trabalho? Com a conta, a pasta e o estado.
#[tauri::command]
pub async fn cloud_work_info(webview: Webview) -> CmdResult<Option<WorkInfo>> {
    let app = webview.app_handle().clone();
    // Bloqueado: nem o nome do arquivo (R28).
    if cloud::unlocked(&app).is_err() {
        return Ok(None);
    }
    let Ok(path) = window_path(&webview) else {
        return Ok(None);
    };
    let k = key(&path);
    let snapshot = works(&app).and_then(|m| m.get(&k).map(Work::shown));
    Ok(snapshot.map(|w| info_of(&app, &w)))
}

/// "Voltar" na pergunta de fechar: a saída do app em andamento para.
#[tauri::command]
pub async fn cloud_work_stay() -> CmdResult<()> {
    crate::sheets::stop_quit();
    Ok(())
}

/// "Tentar de novo" (R21): envia a última gravação.
#[tauri::command]
pub async fn cloud_work_retry(webview: Webview) -> CmdResult<()> {
    cloud::unlocked(webview.app_handle())?;
    let path = window_path(&webview)?;
    saved(webview.app_handle(), &path);
    Ok(())
}

/// "Salvar como cópia" (R20): envia a cópia com outro nome, na mesma pasta,
/// sem sobrescrever nada; a janela passa a salvar nela.
#[tauri::command]
pub async fn cloud_work_copy(webview: Webview) -> CmdResult<()> {
    let app = webview.app_handle().clone();
    cloud::unlocked(&app)?;
    let k = key(&window_path(&webview)?);
    let (id, server, cancel) = {
        let mut m = works(&app).ok_or("io:closed")?;
        let w = m.get_mut(&k).ok_or("io:closed")?;
        if w.state == State::Sending {
            return Ok(());
        }
        w.state = State::Sending;
        w.error = None;
        (w.id.clone(), w.server.clone(), w.cancel.clone())
    };
    publish(&app, &k);
    let stamp = chrono::Local::now().format("%Y-%m-%d %H-%M").to_string();
    let base = core::conflict_name(core::name_of(&server), &stamp);
    let folder = core::parent_of(&server).to_owned();
    let mut result = Err(String::new());
    for n in 1..=20 {
        let name = if n == 1 {
            base.clone()
        } else {
            core::numbered(&base, n)
        };
        let target = core::join(&folder, &name);
        match put(
            &app,
            &id,
            &k,
            &target,
            ("If-None-Match", "*".to_owned()),
            &cancel,
        )
        .await
        {
            Ok(Put::Conflict) => continue,
            Ok(Put::Done(etag)) => {
                result = Ok((target, etag));
                break;
            }
            Err(e) => {
                result = Err(e);
                break;
            }
        }
    }
    let closed = {
        let Some(mut m) = works(&app) else {
            return Ok(());
        };
        let Some(w) = m.get_mut(&k) else {
            return Ok(());
        };
        match &result {
            Ok((target, etag)) => {
                w.server = target.clone();
                w.etag = etag.clone();
                w.state = State::Saved;
            }
            Err(e) => {
                w.state = State::Conflict;
                w.error = (!e.is_empty()).then(|| e.clone());
            }
        }
        w.closed
    };
    // A janela fechou durante a cópia.
    if closed {
        finish(&app, &k);
        return result.map(|_| ());
    }
    publish(&app, &k);
    // Uma gravação feita durante a cópia vai para o arquivo novo.
    if works(&app).is_some_and(|m| m.get(&k).is_some_and(|w| w.again)) {
        if let Some(mut m) = works(&app) {
            if let Some(w) = m.get_mut(&k) {
                w.again = false;
            }
        }
        saved(&app, &k);
    }
    result.map(|_| ())
}

/// "Fechar sem enviar" (R21): a janela fecha e a cópia é apagada.
#[tauri::command]
pub async fn cloud_work_discard(webview: Webview) -> CmdResult<()> {
    let app = webview.app_handle().clone();
    let k = key(&window_path(&webview)?);
    if let Some(mut m) = works(&app) {
        if let Some(w) = m.get_mut(&k) {
            w.again = false;
            w.discarded = true;
            // Um envio em curso para: "sem enviar" é sem enviar.
            w.cancel.store(true, Ordering::SeqCst);
        }
    }
    if let Some(w) = app.get_webview_window(webview.label()) {
        w.destroy().map_err(|e| e.to_string())?;
    }
    Ok(())
}
