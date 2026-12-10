//! Transcrição local de áudio (spec 58): a pasta dos modelos, o download e
//! o processo que transcreve.
//!
//! O modelo é um download à parte, pedido pela pessoa, de endereço fixo no
//! catálogo (`papeo_speech::MODELS`), com tamanho e SHA-256 conferidos antes
//! de valer. A transcrição roda no mesmo executável com `--speech-worker`
//! (ver `speech_worker`): um áudio por vez, com prazo e teto de memória; o
//! áudio e o texto não saem do computador.
//!
//! O registro ([`Speech`]) tem o próprio lock, curto, nunca segurado junto
//! do `AppState::lock()`, do lock do guarda do WhatsApp nem durante espera.

use crate::speech_worker::{self, Job, Reply};
use crate::state::{AppState, UI_WEBVIEW};
use papeo_core::i18n::{tr, trf};
use papeo_speech::{Model, ModelFile, MAX_BYTES, MAX_SECONDS, MODELS};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// Estado dos modelos e do download, para as Configurações.
pub const EVENT: &str = "papeo://speech";
/// Marca do modelo conferido, dentro da pasta dele.
const OK: &str = "ok";
/// Sufixo da pasta de um download em andamento ou parado.
const PART: &str = ".part";
/// De quanto em quanto tempo o processo é vigiado (prazo, cancelar, memória).
const WATCH_EVERY: Duration = Duration::from_millis(250);
/// Prazo mínimo de uma transcrição (R9).
const MIN_DEADLINE: Duration = Duration::from_secs(120);
/// Tempo sem receber nada do servidor que encerra o download.
const QUIET: Duration = Duration::from_secs(60);
/// De quanto em quanto tempo a tela recebe o andamento do download.
const TICK: Duration = Duration::from_millis(400);
/// Onde não há Job Object, o app vigia a memória do processo.
const WATCH_MEMORY: bool = cfg!(not(windows));

#[derive(Default)]
pub struct Speech {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    download: Option<Download>,
    /// Por que o último download parou (some ao tentar de novo).
    error: Option<String>,
    /// Transcrição em andamento.
    job: Option<Busy>,
    /// Pedidos de cancelar que chegaram antes de a vez deles começar (spec
    /// 59): a vez é recusada quando chegar.
    dropped: Vec<Ticket>,
}

/// Quem pediu uma transcrição de arquivo (spec 59): a janela e o número
/// que ela deu ao pedido. Só esse par cancela esse pedido.
pub type Ticket = (String, u64);

/// Pedidos de cancelar guardados, no máximo.
const DROPPED_MAX: usize = 16;

struct Busy {
    /// O modelo que a transcrição usa: depois de uma troca, pode não ser
    /// mais o instalado.
    model: &'static Model,
    /// Marcar cancela.
    cancel: Arc<AtomicBool>,
    /// Sem dono: transcrição do WhatsApp, que qualquer janela da conta
    /// cancela.
    owner: Option<Ticket>,
}

/// Um pedido de cancelar de `who`: marca a vez, se for a dele; senão fica
/// guardado, e a vez dele é recusada quando chegar. Nunca atinge a vez de
/// outro.
fn cancel_ticket(inner: &mut Inner, who: Ticket) {
    match &inner.job {
        Some(job) if job.owner.as_ref() == Some(&who) => job.cancel.store(true, Ordering::SeqCst),
        _ => {
            if inner.dropped.len() >= DROPPED_MAX {
                inner.dropped.remove(0);
            }
            inner.dropped.push(who);
        }
    }
}

/// O pedido de `who` já foi cancelado antes de começar.
fn was_dropped(inner: &mut Inner, who: &Ticket) -> bool {
    match inner.dropped.iter().position(|d| d == who) {
        Some(at) => {
            inner.dropped.remove(at);
            true
        }
        None => false,
    }
}

struct Download {
    model: &'static Model,
    done: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
}

fn lock(speech: &Speech) -> MutexGuard<'_, Inner> {
    speech.inner.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelView {
    pub id: &'static str,
    /// Tamanho do download.
    pub bytes: u64,
    /// Memória que a transcrição usa.
    pub memory: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub model: &'static str,
    pub done: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StateView {
    pub models: Vec<ModelView>,
    pub installed: Option<&'static str>,
    /// Download em andamento.
    pub download: Option<Progress>,
    /// Download que parou no meio e pode continuar.
    pub partial: Option<Progress>,
    pub error: Option<String>,
    /// Há uma transcrição em andamento.
    pub busy: bool,
}

// ------------------------------------------------------------------ pasta

fn root(app: &AppHandle) -> PathBuf {
    let sessions = &app.state::<AppState>().sessions_dir;
    sessions.parent().unwrap_or(sessions).join("speech")
}

fn part_dir(root: &Path, model: &Model) -> PathBuf {
    root.join(format!("{}{PART}", model.id))
}

/// O modelo instalado: a pasta com a marca da revisão do catálogo (modelo
/// baixado de outra revisão não vale mais). Com duas (a troca de modelo foi
/// interrompida), vale a marca mais nova.
fn installed_in(root: &Path) -> Option<&'static Model> {
    MODELS
        .iter()
        .filter_map(|m| {
            let mark = root.join(m.id).join(OK);
            if std::fs::read_to_string(&mark).ok()?.trim() != m.revision {
                return None;
            }
            Some((std::fs::metadata(&mark).ok()?.modified().ok(), m))
        })
        .max_by_key(|(at, _)| *at)
        .map(|(_, m)| m)
}

/// Download parado no meio: o modelo e quanto já está no disco.
fn partial_in(root: &Path) -> Option<(&'static Model, u64)> {
    MODELS.iter().find_map(|m| {
        let dir = part_dir(root, m);
        if !dir.is_dir() {
            return None;
        }
        let done = m
            .files
            .iter()
            .map(|f| {
                std::fs::metadata(dir.join(f.name))
                    .map(|at| at.len().min(f.bytes))
                    .unwrap_or(0)
            })
            .sum();
        Some((m, done))
    })
}

/// O que toda limpeza preserva: o modelo instalado e o que a transcrição
/// em andamento está usando.
fn in_use(root: &Path, inner: &Inner) -> Vec<PathBuf> {
    installed_in(root)
        .into_iter()
        .chain(inner.job.as_ref().map(|job| job.model))
        .map(|m| root.join(m.id))
        .collect()
}

/// As pastas de download que existem: o que está em curso ou parou no meio
/// e pode continuar.
fn parts(root: &Path) -> Vec<PathBuf> {
    MODELS
        .iter()
        .map(|m| part_dir(root, m))
        .filter(|dir| dir.is_dir())
        .collect()
}

/// Apaga da pasta dos modelos o que não é `keep` (a pasta do modelo
/// instalado ou a do download em curso). Falha ao apagar não é erro: o
/// arquivo em uso (Windows) sai na próxima vez.
fn sweep(root: &Path, keep: &[PathBuf]) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if keep.contains(&path) {
            continue;
        }
        if path.is_dir() {
            // A marca sai primeiro: pasta pela metade nunca vale.
            let _ = std::fs::remove_file(path.join(OK));
            let _ = std::fs::remove_dir_all(&path);
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
}

// ----------------------------------------------------------------- estado

pub fn state(app: &AppHandle) -> StateView {
    let root = root(app);
    let (download, error, busy) = {
        let speech = app.state::<Speech>();
        let inner = lock(&speech);
        (
            inner.download.as_ref().map(|d| Progress {
                model: d.model.id,
                done: d.done.load(Ordering::Relaxed).min(d.model.bytes()),
                total: d.model.bytes(),
            }),
            inner.error.clone(),
            inner.job.is_some(),
        )
    };
    let partial = match download {
        Some(_) => None,
        None => partial_in(&root).map(|(m, done)| Progress {
            model: m.id,
            done,
            total: m.bytes(),
        }),
    };
    StateView {
        models: MODELS
            .iter()
            .map(|m| ModelView {
                id: m.id,
                bytes: m.bytes(),
                memory: m.memory,
            })
            .collect(),
        installed: installed_in(&root).map(|m| m.id),
        download,
        partial,
        error,
        busy,
    }
}

fn emit(app: &AppHandle) {
    let _ = app.emit_to(UI_WEBVIEW, EVENT, state(app));
}

// --------------------------------------------------------------- download

#[derive(Debug, PartialEq)]
enum Fetch {
    Cancelled,
    /// O que veio não é o arquivo do catálogo.
    Mismatch,
    Net(String),
    Io(String),
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .user_agent(concat!("Papeo/", env!("CARGO_PKG_VERSION")))
        // Sem prazo total (o arquivo passa de 900 MB): o prazo é por pedaço.
        // O repositório redireciona para o servidor dos arquivos grandes:
        // nada secreto vai no pedido e o SHA-256 confere o que chega.
        .https_only(!cfg!(test))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(|e| e.to_string())
}

fn hex(hasher: Sha256) -> String {
    format!("{:x}", hasher.finalize())
}

/// O que já está no disco de um download anterior: o tamanho, com o resumo
/// alimentado. Arquivo maior que o esperado não serve (0). Para de ler se
/// `cancel` for marcado (quem chama confere).
async fn resume(path: &Path, file: &ModelFile, hasher: &mut Sha256, cancel: &AtomicBool) -> u64 {
    use tokio::io::AsyncReadExt;
    let Ok(mut f) = tokio::fs::File::open(path).await else {
        return 0;
    };
    let mut have = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    while !cancel.load(Ordering::SeqCst) {
        match f.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => {
                have += n as u64;
                if have > file.bytes {
                    return 0;
                }
                hasher.update(&buf[..n]);
            }
            Err(_) => return 0,
        }
    }
    have
}

/// Espera `work` olhando o cancelar a cada instante; sem resposta por
/// [`QUIET`], desiste.
async fn guarded<T>(
    work: impl std::future::Future<Output = T>,
    cancel: &AtomicBool,
) -> Result<T, Fetch> {
    let mut work = std::pin::pin!(work);
    let start = Instant::now();
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(Fetch::Cancelled);
        }
        match tokio::time::timeout(WATCH_EVERY, work.as_mut()).await {
            Ok(done) => return Ok(done),
            Err(_) if start.elapsed() >= QUIET => return Err(Fetch::Net("timeout".into())),
            Err(_) => {}
        }
    }
}

/// Andamento de um download: `done` recebe `base` (os arquivos anteriores)
/// mais o que o arquivo da vez já tem; `cancel` marcado encerra.
struct Track<'a> {
    base: u64,
    done: &'a AtomicU64,
    cancel: &'a AtomicBool,
}

/// Baixa um arquivo do modelo para `path`, continuando do que já estiver
/// lá, e confere o tamanho e o SHA-256 (R2). Arquivo que não confere é
/// apagado; o que só ficou incompleto (queda da rede) fica para continuar.
async fn fetch_file(
    client: &reqwest::Client,
    url: &str,
    path: &Path,
    file: &ModelFile,
    track: Track<'_>,
    tick: &mut (dyn FnMut() + Send),
) -> Result<(), Fetch> {
    use tokio::io::AsyncWriteExt;
    let Track { base, done, cancel } = track;
    let mut hasher = Sha256::new();
    let mut have = resume(path, file, &mut hasher, cancel).await;
    if cancel.load(Ordering::SeqCst) {
        return Err(Fetch::Cancelled);
    }
    if have == file.bytes {
        if hex(hasher) == file.sha256 {
            // Ao continuar, a conta já começou no que havia no disco: só sobe.
            done.fetch_max(base + have, Ordering::Relaxed);
            return Ok(());
        }
        (have, hasher) = (0, Sha256::new());
    }
    let mut request = client.get(url);
    if have > 0 {
        request = request.header(reqwest::header::RANGE, format!("bytes={have}-"));
    }
    let net = |e: reqwest::Error| Fetch::Net(papeo_core::clip(&e.without_url().to_string(), 200));
    let mut res = guarded(request.send(), cancel).await?.map_err(net)?;
    match res.status().as_u16() {
        206 if have > 0 => {
            // Só vale a continuação que começa onde o arquivo parou.
            let from = res
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.starts_with(&format!("bytes {have}-")));
            if !from {
                let _ = tokio::fs::remove_file(path).await;
                return Err(Fetch::Net("range".into()));
            }
        }
        // O servidor ignorou o pedido de continuar: começa de novo.
        200 => {
            (have, hasher) = (0, Sha256::new());
            done.store(base, Ordering::Relaxed);
        }
        status => return Err(Fetch::Net(format!("HTTP {status}"))),
    }
    let io = |e: std::io::Error| Fetch::Io(e.to_string());
    let out = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(have > 0)
        .truncate(have == 0)
        .open(path)
        .await
        .map_err(io)?;
    let mut out = tokio::io::BufWriter::new(out);
    done.fetch_max(base + have, Ordering::Relaxed);
    loop {
        let chunk = guarded(res.chunk(), cancel)
            .await
            .and_then(|r| r.map_err(net));
        let chunk = match chunk {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(e) => {
                // O que chegou fica no disco para continuar depois.
                let _ = out.flush().await;
                return Err(e);
            }
        };
        have += chunk.len() as u64;
        if have > file.bytes {
            drop(out);
            let _ = tokio::fs::remove_file(path).await;
            return Err(Fetch::Mismatch);
        }
        hasher.update(&chunk);
        out.write_all(&chunk).await.map_err(io)?;
        done.store(base + have, Ordering::Relaxed);
        tick();
    }
    out.flush().await.map_err(io)?;
    out.into_inner().sync_all().await.map_err(io)?;
    if have < file.bytes {
        return Err(Fetch::Net("incomplete".into()));
    }
    if hex(hasher) != file.sha256 {
        let _ = tokio::fs::remove_file(path).await;
        return Err(Fetch::Mismatch);
    }
    Ok(())
}

/// Baixa e confere os arquivos do modelo e só então o instala (R2).
async fn fetch_model(
    app: &AppHandle,
    root: &Path,
    model: &'static Model,
    done: &AtomicU64,
    cancel: &AtomicBool,
) -> Result<(), Fetch> {
    let io = |e: std::io::Error| Fetch::Io(e.to_string());
    let part = part_dir(root, model);
    tokio::fs::create_dir_all(&part).await.map_err(io)?;
    let client = client().map_err(Fetch::Net)?;
    let mut last = Instant::now();
    let mut tick = || {
        if last.elapsed() >= TICK {
            last = Instant::now();
            emit(app);
        }
    };
    let mut base = 0u64;
    for file in &model.files {
        fetch_file(
            &client,
            &model.url(file),
            &part.join(file.name),
            file,
            Track { base, done, cancel },
            &mut tick,
        )
        .await?;
        base += file.bytes;
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(Fetch::Cancelled);
    }
    // Os três arquivos conferidos continuam ali: nada que tenha mexido na
    // pasta no meio do caminho deixa um modelo pela metade com a marca.
    for file in &model.files {
        let len = tokio::fs::metadata(part.join(file.name))
            .await
            .map_or(0, |at| at.len());
        if len != file.bytes {
            return Err(Fetch::Io("incomplete".into()));
        }
    }
    // A marca leva a revisão; a pasta só ganha o nome do modelo completa.
    tokio::fs::write(part.join(OK), model.revision)
        .await
        .map_err(io)?;
    let target = root.join(model.id);
    let _ = tokio::fs::remove_dir_all(&target).await;
    tokio::fs::rename(&part, &target).await.map_err(io)?;
    // O modelo anterior sai depois que o novo deu certo. Com uma
    // transcrição em andamento ele ainda está em uso: sai quando ela acabar.
    {
        let speech = app.state::<Speech>();
        let inner = lock(&speech);
        let mut keep = in_use(root, &inner);
        keep.push(target);
        sweep(root, &keep);
    }
    Ok(())
}

fn fetch_error(e: &Fetch) -> Option<String> {
    match e {
        Fetch::Cancelled => None,
        Fetch::Mismatch => {
            Some(tr("O arquivo baixado não é o esperado e foi descartado. Tente de novo.").into())
        }
        Fetch::Net(e) => Some(trf(
            "O download do modelo parou ({erro}). Tente de novo: ele continua de onde parou.",
            &[("erro", e)],
        )),
        Fetch::Io(e) => Some(trf(
            "Não deu para gravar o modelo no disco ({erro}).",
            &[("erro", e)],
        )),
    }
}

/// Começa a baixar um modelo (R2). Um download por vez; o progresso vai
/// pelo evento [`EVENT`].
pub fn download(app: &AppHandle, id: &str) -> Result<(), String> {
    let model = papeo_speech::model(id).ok_or(tr("Modelo desconhecido."))?;
    let root = root(app);
    if installed_in(&root).is_some_and(|m| m.id == model.id) {
        return Ok(());
    }
    let part = part_dir(&root, model);
    let have = partial_in(&root)
        .filter(|(m, _)| m.id == model.id)
        .map_or(0, |(_, done)| done);
    let free = crate::mail_offline::free_space(&root);
    if free.is_some_and(|free| !papeo_core::cloud_files::fits(free, model.bytes() - have)) {
        return Err(
            tr("Não há espaço no disco para baixar o modelo (sobraria menos de 1 GB).").into(),
        );
    }
    let (done, cancel) = {
        let speech = app.state::<Speech>();
        let mut inner = lock(&speech);
        if inner.download.is_some() {
            return Err(tr("Já há um download de modelo em andamento.").into());
        }
        let done = Arc::new(AtomicU64::new(have));
        let cancel = Arc::new(AtomicBool::new(false));
        inner.error = None;
        inner.download = Some(Download {
            model,
            done: done.clone(),
            cancel: cancel.clone(),
        });
        // O que sobrou de outro modelo sai antes; o instalado, o que está
        // em uso e este ficam. As limpezas são feitas com o lock: nenhuma
        // apaga o que outra operação acabou de começar.
        let mut keep = in_use(&root, &inner);
        keep.push(part.clone());
        sweep(&root, &keep);
        (done, cancel)
    };
    emit(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = fetch_model(&app, &root, model, &done, &cancel).await;
        if result == Err(Fetch::Cancelled) {
            // Cancelar descarta o que já veio.
            let _ = tokio::fs::remove_dir_all(&part).await;
        }
        {
            let speech = app.state::<Speech>();
            let mut inner = lock(&speech);
            inner.download = None;
            inner.error = result.as_ref().err().and_then(fetch_error);
        }
        emit(&app);
    });
    Ok(())
}

/// Cancela o download em andamento, ou descarta o que parou no meio (R2).
pub fn download_cancel(app: &AppHandle) {
    let root = root(app);
    {
        let speech = app.state::<Speech>();
        let mut inner = lock(&speech);
        if let Some(d) = &inner.download {
            // Quem baixa vê a marca, para e apaga o que já veio.
            d.cancel.store(true, Ordering::SeqCst);
            return;
        }
        inner.error = None;
        sweep(&root, &in_use(&root, &inner));
    }
    emit(app);
}

/// Apaga o modelo instalado (R3). As transcrições já feitas ficam.
pub fn remove(app: &AppHandle) -> Result<(), String> {
    let root = root(app);
    {
        let speech = app.state::<Speech>();
        let inner = lock(&speech);
        if inner.job.is_some() {
            return Err(tr("Espere a transcrição em andamento terminar.").into());
        }
        // O download em curso ou parado no meio não é o modelo instalado.
        sweep(&root, &parts(&root));
    }
    emit(app);
    Ok(())
}

// ------------------------------------------------------------ transcrição

/// Encerra o processo ao sair, por qualquer caminho.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A vez de transcrever (um áudio por vez no app), com o modelo que vai
/// ser usado. Soltar devolve a vez.
pub struct Turn {
    app: AppHandle,
    root: PathBuf,
    model: &'static Model,
    cancel: Arc<AtomicBool>,
}

/// Toma a vez de transcrever, antes de qualquer espera (R4, R8): sem modelo
/// instalado ou com outra transcrição em andamento, diz o motivo e nada é
/// baixado nem rodado.
pub fn begin(app: &AppHandle) -> Result<Turn, String> {
    begin_for(app, None)
}

/// [`begin`] para um pedido com dono (spec 59): cancelado antes de começar,
/// nem começa.
fn begin_for(app: &AppHandle, owner: Option<Ticket>) -> Result<Turn, String> {
    let root = root(app);
    let (model, cancel) = {
        let speech = app.state::<Speech>();
        let mut inner = lock(&speech);
        if owner
            .as_ref()
            .is_some_and(|who| was_dropped(&mut inner, who))
        {
            return Err(cancelled_error());
        }
        if inner.job.is_some() {
            return Err(tr("Já há uma transcrição em andamento. Espere ela terminar.").into());
        }
        // Sob o lock: "Apagar o modelo" não passa entre a conferência e a vez.
        let model = installed_in(&root).ok_or(tr(
            "Baixe um modelo em Configurações → Transcrição de áudio para transcrever.",
        ))?;
        let cancel = Arc::new(AtomicBool::new(false));
        inner.job = Some(Busy {
            model,
            cancel: cancel.clone(),
            owner,
        });
        (model, cancel)
    };
    emit(app);
    Ok(Turn {
        app: app.clone(),
        root,
        model,
        cancel,
    })
}

impl Turn {
    /// A pessoa pediu para cancelar.
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        {
            let speech = self.app.state::<Speech>();
            let mut inner = lock(&speech);
            inner.job = None;
            // Modelo trocado durante a transcrição: o anterior ficou porque
            // estava em uso e sai agora. O download em curso ou parado no
            // meio fica.
            let mut keep = in_use(&self.root, &inner);
            keep.extend(parts(&self.root));
            sweep(&self.root, &keep);
        }
        emit(&self.app);
    }
}

/// Mensagem de quem cancelou.
pub fn cancelled_error() -> String {
    job_error("cancelled")
}

/// Prazo de uma transcrição: 10 vezes a duração do áudio, com mínimo (R9).
fn deadline_for(seconds: u64) -> Duration {
    Duration::from_secs(seconds.min(MAX_SECONDS as u64) * 10).max(MIN_DEADLINE)
}

/// O texto que o processo devolveu, tratado como dado de fora: UTF-8
/// válido, sem caracteres de controle nem invisíveis de direção de texto, e
/// dentro do limite.
fn clean(payload: Vec<u8>) -> Option<String> {
    let text = String::from_utf8(payload).ok()?;
    let flat: String = text
        .chars()
        .filter(|c| {
            !matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
        })
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    Some(papeo_speech::clamp_text(&flat))
}

/// Um trabalho de transcrição: o executável que vira o trabalhador, a
/// pasta do modelo, o teto de memória dele, o áudio e o idioma.
struct Work {
    exe: PathBuf,
    dir: PathBuf,
    memory_limit: u64,
    audio: Vec<u8>,
    lang: &'static str,
}

/// Roda o processo que transcreve e espera o texto, com prazo, teto de
/// memória e cancelamento. Devolve o texto ou um código de falha.
fn run_job(
    work: Work,
    cancel: &AtomicBool,
    progress: &dyn Fn(usize, usize),
    stop: &dyn Fn() -> bool,
) -> Result<String, &'static str> {
    let Work {
        exe,
        dir,
        memory_limit,
        audio,
        lang,
    } = work;
    let mut command = Command::new(exe);
    command
        .arg(speech_worker::WORKER_ARG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Abaixo do normal: o app e os outros programas seguem responsivos
        // enquanto o processador inteiro transcreve.
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        command.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    let mut running = Running(command.spawn().map_err(|_| "crashed")?);
    // Sem o teto não há trabalho: o processo não roda solto.
    #[cfg(windows)]
    let job = crate::pdf::job::Job::new(&running.0, memory_limit).map_err(|_| "crashed")?;
    let pid = running.0.id();
    let (Some(stdin), Some(stdout)) = (running.0.stdin.take(), running.0.stdout.take()) else {
        return Err("crashed");
    };
    let request = Job {
        dir,
        lang: lang.to_owned(),
    };
    // A escrita (até 64 MB) e a leitura ficam em threads: o prazo e o
    // cancelar valem desde o começo.
    std::thread::Builder::new()
        .name("speech-write".into())
        .spawn(move || {
            let mut out = std::io::BufWriter::new(stdin);
            let _ = crate::pdf_worker::write_frame(&mut out, &request, &audio);
            let _ = std::io::Write::flush(&mut out);
        })
        .map_err(|_| "crashed")?;
    let (tx, rx) = mpsc::channel::<(Reply, Vec<u8>)>();
    std::thread::Builder::new()
        .name("speech-read".into())
        .spawn(move || {
            let mut input = std::io::BufReader::new(stdout);
            while let Ok(Some(frame)) =
                crate::pdf_worker::read_frame::<_, Reply>(&mut input, speech_worker::MAX_REPLY)
            {
                if tx.send(frame).is_err() {
                    break;
                }
            }
        })
        .map_err(|_| "crashed")?;
    let mut system = if WATCH_MEMORY {
        sysinfo::System::new().ok()
    } else {
        None
    };
    let start = Instant::now();
    // Até o processo dizer a duração do áudio já decodificado, vale o
    // prazo mínimo: ler e decodificar leva instantes.
    let mut deadline = start + MIN_DEADLINE;
    loop {
        if cancel.load(Ordering::SeqCst) || stop() {
            return Err("cancelled");
        }
        if Instant::now() >= deadline {
            return Err("timeout");
        }
        match rx.recv_timeout(WATCH_EVERY) {
            Ok((Reply::Audio { seconds }, _)) => deadline = start + deadline_for(seconds),
            Ok((Reply::Progress { done, total }, _)) => progress(done, total),
            Ok((Reply::Text, payload)) => return clean(payload).ok_or("protocol"),
            Ok((Reply::Error { code }, _)) => {
                return Err(match code.as_str() {
                    "unsupported" => "unsupported",
                    "tooLong" => "tooLong",
                    "corrupt" => "corrupt",
                    "model" => "model",
                    "engine" => "engine",
                    _ => "protocol",
                })
            }
            Err(RecvTimeoutError::Timeout) => {
                let used = system
                    .as_mut()
                    .and_then(|s| crate::pdf::process_memory(s, pid));
                if used.is_some_and(|bytes| bytes > memory_limit) {
                    return Err("memory");
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                // Saiu sozinho: por memória (o Job Object recusou a alocação
                // perto do teto) ou por queda.
                #[cfg(windows)]
                if job.peak().is_some_and(|peak| peak >= memory_limit / 10 * 9) {
                    return Err("memory");
                }
                return Err("crashed");
            }
        }
    }
}

fn job_error(code: &str) -> String {
    match code {
        "cancelled" => tr("Transcrição cancelada."),
        "unsupported" => {
            tr("O Papeo transcreve áudio em Opus, MP3, M4A (AAC) e WAV; este arquivo é de outro formato.")
        }
        "tooLong" => tr("Áudio longo demais para transcrever (mais de 30 minutos)."),
        "corrupt" => tr("Não deu para ler este áudio."),
        "model" => {
            tr("O modelo de transcrição não abriu. Apague-o e baixe de novo em Configurações.")
        }
        "timeout" => tr("A transcrição demorou demais e foi encerrada."),
        "memory" => {
            tr("A transcrição precisou de mais memória do que o Papeo permite e foi encerrada.")
        }
        _ => tr("A transcrição falhou."),
    }
    .into()
}

/// Arquivo que passa de [`MAX_BYTES`] (spec 59, R6).
pub fn too_big() -> String {
    tr("Áudio grande demais para transcrever (mais de 64 MB).").into()
}

/// Transcreve um arquivo de áudio com o modelo da vez (spec 58, R4, R8, R9;
/// spec 59, R4). `progress(feitos, total)` vem a cada trecho; `stop` é
/// consultado enquanto o processo roda e, se disser que sim, encerra o
/// trabalho. Texto vazio: o modelo não ouviu fala.
pub async fn transcribe(
    turn: &Turn,
    audio: Vec<u8>,
    progress: impl Fn(usize, usize) + Send + 'static,
    stop: impl Fn() -> bool + Send + 'static,
) -> Result<String, String> {
    if audio.len() > MAX_BYTES {
        return Err(too_big());
    }
    // Só a triagem pelo começo do arquivo: quem lê o áudio é o processo.
    if !papeo_speech::looks_like_audio(&audio) {
        return Err(job_error("unsupported"));
    }
    let lang = match papeo_core::i18n::lang() {
        papeo_core::Lang::Pt => "pt",
        papeo_core::Lang::En => "en",
    };
    let work = Work {
        exe: std::env::current_exe().map_err(|e| e.to_string())?,
        dir: turn.root.join(turn.model.id),
        memory_limit: turn.model.memory_limit,
        audio,
        lang,
    };
    let cancel = turn.cancel.clone();
    tauri::async_runtime::spawn_blocking(move || run_job(work, &cancel, &progress, &stop))
        .await
        .map_err(|e| e.to_string())?
        .map_err(job_error)
}

/// Andamento e fim de uma transcrição pedida por uma janela (spec 59):
/// `{ ticket, done, total }` (zeros enquanto o arquivo é buscado) e
/// `{ ticket, end: true }`. Vai para a janela que pediu; o número do
/// pedido deixa quem ouve separar o seu.
pub const JOB_EVENT: &str = "papeo://transcribe";

/// A vez tomada para uma janela: ao sair, avisa o fim a ela e só então
/// devolve a vez.
struct Asked {
    app: AppHandle,
    who: Ticket,
    turn: Turn,
}

impl Drop for Asked {
    fn drop(&mut self) {
        let _ = self.app.emit_to(
            self.who.0.as_str(),
            JOB_EVENT,
            serde_json::json!({ "ticket": self.who.1, "end": true }),
        );
    }
}

/// Transcreve para o pedido `who` (janela e número) o arquivo que `fetch`
/// trouxer (spec 59, R4, R6, R8). A vez é tomada antes da busca (sem modelo
/// ou com outra transcrição, nada é baixado). "Cancelar", a janela que
/// fechou e `stop` (bloqueio do app, conta que mudou) interrompem a busca e
/// o processo; `stop` é conferido de novo antes de devolver o texto.
pub async fn transcribe_for(
    app: &AppHandle,
    who: Ticket,
    fetch: impl std::future::Future<Output = Result<Vec<u8>, String>>,
    stop: impl Fn() -> bool + Clone + Send + 'static,
) -> Result<String, String> {
    let asked = Asked {
        turn: begin_for(app, Some(who.clone()))?,
        app: app.clone(),
        who: who.clone(),
    };
    let progress = {
        let (app, who) = (app.clone(), who.clone());
        move |done: usize, total: usize| {
            let _ = app.emit_to(
                who.0.as_str(),
                JOB_EVENT,
                serde_json::json!({ "ticket": who.1, "done": done, "total": total }),
            );
        }
    };
    progress(0, 0);
    // Janela fechada: não há para quem transcrever, e ninguém cancelaria.
    let stop = {
        let app = app.clone();
        move || stop() || app.get_webview(&who.0).is_none()
    };
    let audio = {
        let mut fetch = std::pin::pin!(fetch);
        loop {
            if asked.turn.cancelled() {
                return Err(cancelled_error());
            }
            if stop() {
                return Err(tr("A conta mudou durante o download. Tente de novo.").into());
            }
            if let Ok(found) = tokio::time::timeout(WATCH_EVERY, fetch.as_mut()).await {
                break found?;
            }
        }
    };
    if asked.turn.cancelled() {
        return Err(cancelled_error());
    }
    if stop() {
        return Err(tr("A conta mudou durante o download. Tente de novo.").into());
    }
    let text = transcribe(&asked.turn, audio, progress, stop.clone()).await?;
    if stop() {
        return Err(tr("A conta mudou durante a transcrição. Tente de novo.").into());
    }
    if text.is_empty() {
        return Err(tr("O Papeo não encontrou fala neste áudio.").into());
    }
    Ok(text)
}

/// Cancela a transcrição do WhatsApp em andamento (spec 58, R4). A de um
/// arquivo do Talk ou do e-mail tem dono: só [`cancel_for`] a cancela.
pub fn cancel(app: &AppHandle) {
    if let Some(job) = &lock(&app.state::<Speech>()).job {
        if job.owner.is_none() {
            job.cancel.store(true, Ordering::SeqCst);
        }
    }
}

/// Cancela o pedido `who` (spec 59, R9): em andamento ou ainda por começar.
pub fn cancel_for(app: &AppHandle, who: Ticket) {
    cancel_ticket(&mut lock(&app.state::<Speech>()), who);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "papeo-speech-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sha(bytes: &[u8]) -> &'static str {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        Box::leak(hex(hasher).into_boxed_str())
    }

    fn file_of(bytes: &[u8]) -> ModelFile {
        ModelFile {
            name: "model.safetensors",
            bytes: bytes.len() as u64,
            sha256: sha(bytes),
        }
    }

    /// Servidor de um arquivo só, que atende `Range` (ou não, com
    /// `ranges = false`) e devolve os pedidos que recebeu.
    fn serve(body: Vec<u8>, ranges: bool, requests: usize) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/model", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for _ in 0..requests {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    if stream.read(&mut byte).unwrap_or(0) == 0 {
                        break;
                    }
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).to_lowercase();
                let from = head
                    .lines()
                    .find_map(|l| l.strip_prefix("range: bytes="))
                    .and_then(|r| r.trim_end_matches('-').parse::<usize>().ok())
                    .filter(|_| ranges);
                let _ = tx.send(head.clone());
                let (status, part) = match from {
                    Some(from) => (
                        format!(
                            "206 Partial Content\r\nContent-Range: bytes {from}-{}/{}",
                            body.len() - 1,
                            body.len()
                        ),
                        &body[from..],
                    ),
                    None => ("200 OK".to_string(), &body[..]),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    part.len()
                );
                let _ = stream.write_all(part);
            }
        });
        (url, rx)
    }

    fn fetch(url: &str, path: &Path, file: &ModelFile, cancel: bool) -> (Result<(), Fetch>, u64) {
        let done = AtomicU64::new(0);
        let cancel = AtomicBool::new(cancel);
        let result = tauri::async_runtime::block_on(async {
            let client = client().unwrap();
            let track = Track {
                base: 100,
                done: &done,
                cancel: &cancel,
            };
            fetch_file(&client, url, path, file, track, &mut || {}).await
        });
        (result, done.load(Ordering::Relaxed))
    }

    #[test]
    fn downloads_and_checks_a_file() {
        let dir = tmp("fetch");
        let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let file = file_of(&body);
        let path = dir.join(file.name);
        let (url, _) = serve(body.clone(), true, 1);
        let (result, done) = fetch(&url, &path, &file, false);
        assert_eq!(result, Ok(()));
        assert_eq!(done, 100 + body.len() as u64);
        assert_eq!(std::fs::read(&path).unwrap(), body);
        // Já completo e conferido: não pede nada ao servidor.
        let (result, _) = fetch("http://127.0.0.1:9/nada", &path, &file, false);
        assert_eq!(result, Ok(()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn continues_from_what_is_on_disk() {
        let dir = tmp("resume");
        let body: Vec<u8> = (0..150_000u32).map(|i| (i % 241) as u8).collect();
        let file = file_of(&body);
        let path = dir.join(file.name);
        std::fs::write(&path, &body[..60_000]).unwrap();
        let (url, seen) = serve(body.clone(), true, 1);
        assert_eq!(fetch(&url, &path, &file, false).0, Ok(()));
        assert!(seen.recv().unwrap().contains("range: bytes=60000-"));
        assert_eq!(std::fs::read(&path).unwrap(), body);
        // Servidor que ignora o pedido de continuar: começa de novo.
        std::fs::write(&path, &body[..60_000]).unwrap();
        let (url, _) = serve(body.clone(), false, 1);
        assert_eq!(fetch(&url, &path, &file, false).0, Ok(()));
        assert_eq!(std::fs::read(&path).unwrap(), body);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn refuses_what_is_not_the_catalog_file() {
        let dir = tmp("mismatch");
        let body = vec![7u8; 50_000];
        let path = dir.join("model.safetensors");
        // Mesmo tamanho, outro conteúdo.
        let mut other = file_of(&body);
        other.sha256 = sha(b"outro");
        let (url, _) = serve(body.clone(), true, 1);
        assert_eq!(fetch(&url, &path, &other, false).0, Err(Fetch::Mismatch));
        assert!(!path.exists());
        // Maior que o esperado: para no limite e descarta.
        let short = file_of(&body[..10_000]);
        let (url, _) = serve(body.clone(), true, 1);
        assert_eq!(fetch(&url, &path, &short, false).0, Err(Fetch::Mismatch));
        assert!(!path.exists());
        // Menor: fica para continuar.
        let long = ModelFile {
            bytes: 80_000,
            ..file_of(&body)
        };
        let (url, _) = serve(body.clone(), true, 1);
        assert!(matches!(
            fetch(&url, &path, &long, false).0,
            Err(Fetch::Net(_))
        ));
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 50_000);
        // Parte no disco que não é o começo do arquivo: descartada no fim.
        std::fs::write(&path, vec![9u8; 20_000]).unwrap();
        let exact = file_of(&body);
        let (url, _) = serve(body.clone(), true, 1);
        assert_eq!(fetch(&url, &path, &exact, false).0, Err(Fetch::Mismatch));
        assert!(!path.exists());
        // Erro do servidor.
        let (result, _) = fetch("http://127.0.0.1:9/nada", &path, &exact, false);
        assert!(matches!(result, Err(Fetch::Net(_))));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cancel_stops_before_writing_more() {
        let dir = tmp("cancel");
        let body = vec![3u8; 40_000];
        let file = file_of(&body);
        let path = dir.join(file.name);
        let (url, _) = serve(body, true, 1);
        assert_eq!(fetch(&url, &path, &file, true).0, Err(Fetch::Cancelled));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn install(root: &Path, model: &Model) {
        let dir = root.join(model.id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("model.safetensors"), b"x").unwrap();
        std::fs::write(dir.join(OK), model.revision).unwrap();
    }

    #[test]
    fn a_silent_server_does_not_hold_the_cancel() {
        let cancel = AtomicBool::new(false);
        let start = Instant::now();
        let got = tauri::async_runtime::block_on(async {
            let stalled = guarded(std::future::pending::<()>(), &cancel);
            let ask = async {
                tokio::time::sleep(Duration::from_millis(50)).await;
                cancel.store(true, Ordering::SeqCst);
            };
            tokio::join!(stalled, ask).0
        });
        assert_eq!(got, Err(Fetch::Cancelled));
        assert!(start.elapsed() < QUIET / 2);
    }

    #[test]
    fn a_cancel_only_reaches_its_own_request() {
        let ticket = |label: &str, n: u64| (label.to_string(), n);
        let busy = |owner: Option<Ticket>| Busy {
            model: &MODELS[0],
            cancel: Arc::default(),
            owner,
        };
        let cancelled = |inner: &Inner| {
            inner
                .job
                .as_ref()
                .is_some_and(|job| job.cancel.load(Ordering::SeqCst))
        };
        // A vez é do WhatsApp (sem dono): o cancelar de uma janela não a
        // atinge e fica guardado para o pedido dela.
        let mut inner = Inner {
            job: Some(busy(None)),
            ..Inner::default()
        };
        cancel_ticket(&mut inner, ticket("mv-1", 7));
        assert!(!cancelled(&inner));
        assert!(!was_dropped(&mut inner, &ticket("mv-1", 8)));
        assert!(!was_dropped(&mut inner, &ticket("ui", 7)));
        assert!(was_dropped(&mut inner, &ticket("mv-1", 7)));
        // Vale uma vez só.
        assert!(!was_dropped(&mut inner, &ticket("mv-1", 7)));
        // A vez de outra janela, ou de outro pedido da mesma, também não.
        inner.job = Some(busy(Some(ticket("ui", 1))));
        cancel_ticket(&mut inner, ticket("mv-1", 1));
        cancel_ticket(&mut inner, ticket("ui", 2));
        assert!(!cancelled(&inner));
        // O dono cancela.
        cancel_ticket(&mut inner, ticket("ui", 1));
        assert!(cancelled(&inner));
        // Os pedidos guardados não crescem sem limite.
        for n in 0..100 {
            cancel_ticket(&mut inner, ticket("ui", 1000 + n));
        }
        assert_eq!(inner.dropped.len(), DROPPED_MAX);
        assert!(was_dropped(&mut inner, &ticket("ui", 1099)));
    }

    #[test]
    fn installed_model_needs_the_mark() {
        let root = tmp("installed");
        assert_eq!(installed_in(&root), None);
        let (base, small) = (&MODELS[0], &MODELS[1]);
        // Pasta sem a marca (download pela metade renomeado à mão): não vale.
        std::fs::create_dir_all(root.join(base.id)).unwrap();
        assert_eq!(installed_in(&root), None);
        install(&root, base);
        assert_eq!(installed_in(&root).map(|m| m.id), Some("base"));
        // Duas marcas (troca interrompida): vale a mais nova.
        std::thread::sleep(Duration::from_millis(30));
        install(&root, small);
        assert_eq!(installed_in(&root).map(|m| m.id), Some("small"));
        // Marca de outra revisão do catálogo: o modelo não vale mais.
        std::fs::write(root.join(small.id).join(OK), "0".repeat(40)).unwrap();
        assert_eq!(installed_in(&root).map(|m| m.id), Some("base"));
        install(&root, small);
        // A limpeza deixa só o que foi pedido.
        std::fs::create_dir_all(part_dir(&root, base)).unwrap();
        std::fs::write(root.join("solto.tmp"), b"x").unwrap();
        let left = |root: &Path| {
            let mut names: Vec<String> = std::fs::read_dir(root)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };
        // Com a transcrição usando o modelo anterior (troca no meio), ele
        // fica; o download parado no meio só sai quando a limpeza é a dele.
        let mut inner = Inner {
            job: Some(Busy {
                model: base,
                cancel: Arc::default(),
                owner: None,
            }),
            ..Inner::default()
        };
        assert_eq!(
            in_use(&root, &inner),
            vec![root.join(small.id), root.join(base.id)]
        );
        assert_eq!(parts(&root), vec![part_dir(&root, base)]);
        let mut keep = in_use(&root, &inner);
        keep.extend(parts(&root));
        sweep(&root, &keep);
        assert_eq!(left(&root), ["base", "base.part", "small"]);
        // Acabou a transcrição: o anterior sai, o download parado fica.
        inner.job = None;
        let mut keep = in_use(&root, &inner);
        keep.extend(parts(&root));
        sweep(&root, &keep);
        assert_eq!(left(&root), ["base.part", "small"]);
        // "Descartar": só o instalado fica.
        sweep(&root, &in_use(&root, &inner));
        assert_eq!(left(&root), ["small"]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn partial_download_counts_what_is_on_disk() {
        let root = tmp("partial");
        assert_eq!(partial_in(&root), None);
        let base = &MODELS[0];
        let part = part_dir(&root, base);
        std::fs::create_dir_all(&part).unwrap();
        std::fs::write(part.join("config.json"), vec![0u8; 1_983]).unwrap();
        std::fs::write(part.join("tokenizer.json"), vec![0u8; 500]).unwrap();
        assert_eq!(
            partial_in(&root).map(|(m, n)| (m.id, n)),
            Some(("base", 2_483))
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// Com o app de verdade como trabalhador: `PAPEO_SPEECH_EXE` (o
    /// `papeo` compilado), `PAPEO_SPEECH_MODEL` (pasta de um modelo do
    /// catálogo, `base` ou `small` no nome) e `PAPEO_SPEECH_OGG` (um áudio
    /// com fala); fora do `cargo test` comum. Confere o processo com o teto
    /// de memória do modelo, o andamento, o cancelar e o teto baixo demais.
    #[test]
    #[ignore]
    fn real_worker_transcribes_within_the_limits() {
        let (Ok(exe), Ok(dir), Ok(ogg)) = (
            std::env::var("PAPEO_SPEECH_EXE"),
            std::env::var("PAPEO_SPEECH_MODEL"),
            std::env::var("PAPEO_SPEECH_OGG"),
        ) else {
            return;
        };
        let dir = PathBuf::from(dir);
        let model = MODELS
            .iter()
            .find(|m| dir.ends_with(m.id))
            .expect("pasta de um modelo do catálogo");
        let audio = std::fs::read(ogg).unwrap();
        let work = |memory_limit: u64, audio: &[u8]| Work {
            exe: PathBuf::from(&exe),
            dir: dir.clone(),
            memory_limit,
            audio: audio.to_vec(),
            lang: "pt",
        };
        let never = AtomicBool::new(false);
        // Dentro do teto do modelo: texto e andamento até o fim.
        let steps = Mutex::new(Vec::new());
        let start = Instant::now();
        let text = run_job(
            work(model.memory_limit, &audio),
            &never,
            &|done, total| steps.lock().unwrap().push((done, total)),
            &|| false,
        );
        let steps = steps.into_inner().unwrap();
        println!(
            "{:?} em {:.1} s, {steps:?}",
            text,
            start.elapsed().as_secs_f64()
        );
        assert!(text
            .as_ref()
            .is_ok_and(|t| t.split_whitespace().count() > 3));
        assert_eq!(steps.first().map(|s| s.0), Some(0));
        assert!(steps.last().is_some_and(|(done, total)| done == total));
        // O que não é áudio: o motivo vem do processo.
        assert_eq!(
            run_job(
                work(model.memory_limit, b"ID3 nada"),
                &never,
                &|_, _| {},
                &|| false
            ),
            Err("unsupported")
        );
        // Cancelado de saída e parado por quem chama.
        let cancelled = AtomicBool::new(true);
        assert_eq!(
            run_job(
                work(model.memory_limit, &audio),
                &cancelled,
                &|_, _| {},
                &|| false
            ),
            Err("cancelled")
        );
        let start = Instant::now();
        assert_eq!(
            run_job(
                work(model.memory_limit, &audio),
                &never,
                &|_, _| {},
                &|| { start.elapsed() > Duration::from_millis(700) }
            ),
            Err("cancelled")
        );
        assert!(start.elapsed() < Duration::from_secs(5));
        // Teto de memória menor que o modelo: o processo é encerrado e o
        // app segue (R9).
        let low = run_job(work(96 << 20, &audio), &never, &|_, _| {}, &|| false);
        println!("teto baixo: {low:?}");
        assert!(matches!(
            low,
            Err("memory" | "crashed" | "model" | "engine")
        ));
    }

    #[test]
    fn deadline_is_ten_times_the_audio_with_a_floor() {
        assert_eq!(deadline_for(0), Duration::from_secs(120));
        assert_eq!(deadline_for(5), Duration::from_secs(120));
        assert_eq!(deadline_for(60), Duration::from_secs(600));
        // O que o processo disser acima do limite não estica o prazo.
        assert_eq!(deadline_for(u64::MAX), Duration::from_secs(18_000));
    }

    #[test]
    fn worker_text_is_treated_as_outside_data() {
        assert_eq!(
            clean(b" ol\xc3\xa1\r\nmundo\x07 ".to_vec()).as_deref(),
            Some("olá  mundo")
        );
        assert_eq!(clean(vec![0xff, 0xfe]), None);
        let long = "a".repeat(papeo_speech::MAX_TEXT + 10).into_bytes();
        assert_eq!(clean(long).unwrap().len(), papeo_speech::MAX_TEXT);
        assert_eq!(clean(Vec::new()).as_deref(), Some(""));
        // Invisíveis de direção de texto não passam.
        assert_eq!(
            clean("fatura\u{202E}fdp\u{200B}".as_bytes().to_vec()).as_deref(),
            Some("faturafdp")
        );
        // O guarda do WhatsApp corta no mesmo limite.
        assert_eq!(papeo_whatsapp::TRANSCRIPT_MAX, papeo_speech::MAX_TEXT);
    }

    #[test]
    fn failures_have_a_phrase_each() {
        for code in [
            "cancelled",
            "unsupported",
            "tooLong",
            "corrupt",
            "model",
            "timeout",
            "memory",
        ] {
            assert_ne!(job_error(code), job_error("crashed"), "{code}");
        }
        assert_eq!(job_error("protocol"), job_error("engine"));
        assert!(fetch_error(&Fetch::Cancelled).is_none());
        assert!(fetch_error(&Fetch::Net("HTTP 503".into()))
            .unwrap()
            .contains("HTTP 503"));
    }
}
