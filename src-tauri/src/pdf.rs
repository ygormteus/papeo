//! Leitor de PDF (spec 36, tarefa 2): uma janela `pdf-<n>` por arquivo e um
//! processo trabalhador (`papeo --pdf-worker`, ver `pdf_worker`) por janela.
//!
//! O PDF é lido e desenhado fora do processo do app: um arquivo malformado
//! que derrube o trabalhador fecha só aquela janela (aviso `pdf-worker-failed`),
//! e o resto do Papeo segue. O registro `rótulo → entrada` tem lock próprio,
//! nunca segurado junto do `AppState::lock()` nem durante chamadas de janela;
//! cada trabalhador tem um lock próprio para a conversa (um pedido por vez).
//! Fechar a janela encerra o processo.
//!
//! Limites por trabalhador: prazo por pedido ([`REQUEST_TIMEOUT`],
//! [`RENDER_TIMEOUT`]) e teto de memória ([`MEMORY_LIMIT`]): no Windows, um
//! Job Object; nos outros sistemas, o app vigia a memória do processo
//! enquanto há pedido pendente e o encerra acima do teto.
//!
//! Imagens das páginas: protocolo `papeo-pdf`, caminho
//! `/<rótulo>/<página>/<escala>.png` (ver [`parse_image_path`]).

use crate::pdf_worker::{self, FrameError, Request, Response};
use crate::state::AppState;
use papeo_core::i18n::{lang, Lang};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tauri::http;
use tauri::{
    AppHandle, Emitter, Manager, Webview, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};

/// Rótulo das janelas (e das webviews, capability `pdf`).
pub const PREFIX: &str = "pdf-";
/// Esquema do protocolo de imagens.
pub const SCHEME: &str = "papeo-pdf";
/// Evento para a janela: o trabalhador caiu (`crashed`, `timeout`, `memory`).
pub const WORKER_FAILED: &str = "pdf-worker-failed";
/// Base das URLs de imagem vistas pela webview (o Windows serve esquemas
/// próprios como `http://<esquema>.localhost`); a interface a monta sozinha.
#[cfg(feature = "selftest")]
pub const IMAGE_BASE: &str = if cfg!(windows) {
    "http://papeo-pdf.localhost"
} else {
    "papeo-pdf://localhost"
};

/// Prazo de `Open` e `Meta`.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// Prazo de uma página desenhada.
const RENDER_TIMEOUT: Duration = Duration::from_secs(30);
/// Teto de memória do trabalhador (1,5 GiB).
const MEMORY_LIMIT: u64 = 1536 << 20;
/// De quanto em quanto tempo a memória é conferida com um pedido pendente.
const WATCH_EVERY: Duration = Duration::from_millis(250);
/// Pedidos de imagem esperando o trabalhador: acima disso a janela recebe
/// 503 e tenta de novo (rolagem rápida não enfileira centenas de desenhos).
const MAX_WAITING: usize = 12;
/// Só o Windows tem o teto no sistema (Job Object); nos outros o app vigia.
const WATCH_MEMORY: bool = cfg!(not(windows));
/// Escalas aceitas (pixels por ponto), no texto exato da URL.
const SCALES: [(&str, f32); 7] = [
    ("0.25", 0.25),
    ("0.5", 0.5),
    ("1", 1.0),
    ("1.5", 1.5),
    ("2", 2.0),
    ("3", 3.0),
    ("4", 4.0),
];

type CmdResult<T> = Result<T, String>;
/// Páginas por pedido de busca (a interface pede o lote seguinte).
const FIND_BATCH: usize = 25;
/// Consulta mais longa aceita, em caracteres.
const MAX_QUERY_CHARS: usize = 200;
type Reply = (Response, Vec<u8>);
/// Tamanhos das páginas em pontos (largura, altura).
type Pages = Arc<Vec<(f32, f32)>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ------------------------------------------------------------ trabalhador

/// Job Object do Windows: teto de memória e fim do processo junto com o app.
#[cfg(windows)]
mod job {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    };

    pub struct Job(isize);

    impl Job {
        /// Cria o job com o teto de `limit` bytes por processo e põe o
        /// processo nele. Fechar o job (soltar o `Job`) encerra o processo.
        pub fn new(child: &Child, limit: u64) -> Result<Job, String> {
            // SAFETY: chamadas da API do Windows com ponteiros para variáveis
            // locais vivas e o tamanho exato da estrutura; o handle do job é
            // fechado em `Drop`, e o do processo pertence ao `Child`.
            unsafe {
                let handle = CreateJobObjectW(None, PCWSTR::null()).map_err(|e| e.to_string())?;
                let job = Job(handle.0 as isize);
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags =
                    JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                info.ProcessMemoryLimit = usize::try_from(limit).unwrap_or(usize::MAX);
                SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
                .map_err(|e| e.to_string())?;
                AssignProcessToJobObject(handle, HANDLE(child.as_raw_handle()))
                    .map_err(|e| e.to_string())?;
                Ok(job)
            }
        }

        /// Maior memória que o processo chegou a usar.
        pub fn peak(&self) -> Option<u64> {
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            // SAFETY: `info` é uma estrutura viva do tamanho informado.
            unsafe {
                QueryInformationJobObject(
                    Some(HANDLE(self.0 as *mut c_void)),
                    JobObjectExtendedLimitInformation,
                    &mut info as *mut _ as *mut c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                    None,
                )
                .ok()?;
            }
            Some(info.PeakProcessMemoryUsed as u64)
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: o handle foi criado em `new` e só é fechado aqui.
            unsafe {
                let _ = CloseHandle(HANDLE(self.0 as *mut c_void));
            }
        }
    }
}

/// Conversa com o trabalhador: duas threads (escrita e leitura) fazem a E/S
/// dos pipes, e quem pede só espera a resposta com prazo.
struct Io {
    tx: mpsc::Sender<(Request, Vec<u8>)>,
    rx: mpsc::Receiver<Reply>,
    /// Para vigiar a memória (onde não há Job Object).
    system: Option<System>,
}

struct Worker {
    app: AppHandle,
    label: String,
    pid: u32,
    child: Mutex<Option<Child>>,
    /// Um pedido por vez; segurado enquanto espera a resposta, nunca junto
    /// do registro, do `AppState` nem de chamadas de janela.
    io: Mutex<Io>,
    /// Primeira falha (ou `closed`): depois dela nada mais é pedido.
    failed: Mutex<Option<&'static str>>,
    /// Pedidos de imagem em andamento ou na fila.
    waiting: AtomicUsize,
    #[cfg(windows)]
    job: job::Job,
}

impl Worker {
    /// Inicia o processo (sem janela de console no Windows).
    fn spawn(app: &AppHandle, label: &str) -> CmdResult<Arc<Worker>> {
        let exe = std::env::current_exe().map_err(|e| format!("io:{e}"))?;
        let mut command = Command::new(exe);
        command
            .arg(pdf_worker::WORKER_ARG)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|e| format!("io:{e}"))?;
        let (stdin, stdout) = match (child.stdin.take(), child.stdout.take()) {
            (Some(i), Some(o)) => (i, o),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("io:pipes".into());
            }
        };
        // Sem o teto não há trabalhador: o processo não roda solto.
        #[cfg(windows)]
        let job = match job::Job::new(&child, MEMORY_LIMIT) {
            Ok(job) => job,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("io:{e}"));
            }
        };
        let pid = child.id();
        let (req_tx, req_rx) = mpsc::channel::<(Request, Vec<u8>)>();
        let (reply_tx, reply_rx) = mpsc::channel::<Reply>();
        let name = |what: &str| format!("{label}-{what}");
        std::thread::Builder::new()
            .name(name("write"))
            .spawn(move || {
                let mut out = std::io::BufWriter::new(stdin);
                while let Ok((request, payload)) = req_rx.recv() {
                    let sent = pdf_worker::write_frame(&mut out, &request, &payload)
                        .and_then(|()| std::io::Write::flush(&mut out).map_err(FrameError::from));
                    if sent.is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| format!("io:{e}"))?;
        std::thread::Builder::new()
            .name(name("read"))
            .spawn(move || {
                let mut input = std::io::BufReader::new(stdout);
                while let Ok(Some(frame)) = pdf_worker::read_frame::<_, Response>(
                    &mut input,
                    pdf_worker::MAX_RESPONSE_PAYLOAD,
                ) {
                    if reply_tx.send(frame).is_err() {
                        break;
                    }
                }
                // Sair solta `reply_tx`: quem espera vê o processo encerrado.
            })
            .map_err(|e| format!("io:{e}"))?;
        Ok(Arc::new(Worker {
            app: app.clone(),
            label: label.to_string(),
            pid,
            child: Mutex::new(Some(child)),
            io: Mutex::new(Io {
                tx: req_tx,
                rx: reply_rx,
                system: if WATCH_MEMORY {
                    System::new().ok()
                } else {
                    None
                },
            }),
            failed: Mutex::new(None),
            waiting: AtomicUsize::new(0),
            #[cfg(windows)]
            job,
        }))
    }

    /// Um pedido, com prazo. Falha (`timeout`, `memory`, `crashed`,
    /// `closed`): o processo é encerrado e a janela avisada, uma vez só.
    fn call(
        &self,
        request: Request,
        payload: Vec<u8>,
        timeout: Duration,
    ) -> Result<Reply, &'static str> {
        if let Some(code) = *lock(&self.failed) {
            return Err(code);
        }
        // A falha é registrada ainda com `io`: o próximo pedido não pode
        // ler a resposta atrasada deste no canal (`fail` não pega `io`).
        let mut io = lock(&self.io);
        if let Some(code) = *lock(&self.failed) {
            return Err(code);
        }
        self.exchange(&mut io, request, payload, timeout)
            .map_err(|code| self.fail(code))
    }

    fn exchange(
        &self,
        io: &mut Io,
        request: Request,
        payload: Vec<u8>,
        timeout: Duration,
    ) -> Result<Reply, &'static str> {
        if io.tx.send((request, payload)).is_err() {
            return Err(self.exit_code());
        }
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("timeout");
            }
            match io.rx.recv_timeout(left.min(WATCH_EVERY)) {
                Ok(reply) => return Ok(reply),
                Err(RecvTimeoutError::Timeout) => {
                    let used = io.system.as_mut().and_then(|s| process_memory(s, self.pid));
                    if used.is_some_and(|bytes| bytes > MEMORY_LIMIT) {
                        return Err("memory");
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return Err(self.exit_code()),
            }
        }
    }

    /// O processo saiu sozinho: por memória (o Job Object recusou a
    /// alocação e o processo chegou perto do teto) ou por queda.
    fn exit_code(&self) -> &'static str {
        #[cfg(windows)]
        if self
            .job
            .peak()
            .is_some_and(|peak| peak >= MEMORY_LIMIT / 10 * 9)
        {
            return "memory";
        }
        "crashed"
    }

    /// Registra a falha, encerra o processo e avisa a janela. Devolve o
    /// código da primeira falha.
    fn fail(&self, code: &'static str) -> &'static str {
        let first = {
            let mut failed = lock(&self.failed);
            match *failed {
                Some(existing) => return existing,
                None => {
                    *failed = Some(code);
                    code
                }
            }
        };
        self.kill();
        if first != "closed" && self.app.get_webview_window(&self.label).is_some() {
            let _ = self.app.emit_to(&self.label, WORKER_FAILED, first);
        }
        first
    }

    /// A janela fechou: encerra o processo sem avisar ninguém.
    fn shutdown(&self) {
        let _ = self.fail("closed");
    }

    fn kill(&self) {
        let child = lock(&self.child).take();
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn render(&self, page: usize, scale: f32) -> Result<Vec<u8>, (u16, String)> {
        if self.waiting.fetch_add(1, Ordering::SeqCst) >= MAX_WAITING {
            self.waiting.fetch_sub(1, Ordering::SeqCst);
            return Err((503, "busy".into()));
        }
        let result = self.render_now(page, scale);
        self.waiting.fetch_sub(1, Ordering::SeqCst);
        result
    }

    fn render_now(&self, page: usize, scale: f32) -> Result<Vec<u8>, (u16, String)> {
        match self.call(
            Request::RenderPng { page, scale },
            Vec::new(),
            RENDER_TIMEOUT,
        ) {
            Ok((Response::Png, png)) => Ok(png),
            Ok((Response::Error { code }, _)) => {
                Err((if code == "pageOutOfRange" { 404 } else { 500 }, code))
            }
            Ok(_) => Err((500, "protocol".into())),
            Err("closed") => Err((410, "closed".into())),
            Err(code) => Err((500, code.into())),
        }
    }
}

impl Worker {
    /// Texto da página: um por página à vista, como os desenhos, então divide
    /// a fila com eles; cheia, devolve `busy` (a janela tenta de novo). Os
    /// outros pedidos JSON são poucos (busca em série, sumário uma vez,
    /// links depois do texto) e não entram na conta.
    fn json_queued<T: serde::de::DeserializeOwned>(
        &self,
        request: Request,
        timeout: Duration,
    ) -> CmdResult<T> {
        if self.waiting.fetch_add(1, Ordering::SeqCst) >= MAX_WAITING {
            self.waiting.fetch_sub(1, Ordering::SeqCst);
            return Err("busy".into());
        }
        let result = self.json(request, timeout);
        self.waiting.fetch_sub(1, Ordering::SeqCst);
        result
    }

    /// Pedido com resposta em JSON (texto, busca, sumário, links).
    fn json<T: serde::de::DeserializeOwned>(
        &self,
        request: Request,
        timeout: Duration,
    ) -> CmdResult<T> {
        match self.call(request, Vec::new(), timeout) {
            Ok((Response::Json, bytes)) => {
                serde_json::from_slice(&bytes).map_err(|_| "protocol".to_string())
            }
            Ok((Response::Error { code }, _)) => Err(code),
            Ok(_) => Err("protocol".into()),
            Err(code) => Err(code.into()),
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.kill();
    }
}

fn process_memory(system: &mut System, pid: u32) -> Option<u64> {
    let pid = Pid::from_u32(pid);
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    system.process(pid).map(|p| p.memory())
}

// --------------------------------------------------------------- registro

struct Entry {
    /// Caminho sem prefixo `\\?\`, para reconhecer o mesmo arquivo.
    path: Option<PathBuf>,
    /// PDF de anexo (sem arquivo no disco): os bytes, para "Salvar uma
    /// cópia" (R12). Só na memória do app, enquanto a janela existir.
    attachment: Option<Arc<Vec<u8>>>,
    title: String,
    worker: Arc<Worker>,
    pages: Pages,
}

static DOCS: Mutex<Option<HashMap<String, Entry>>> = Mutex::new(None);
static SEQ: AtomicU64 = AtomicU64::new(0);
/// Caminhos sendo abertos agora (duas aberturas do mesmo arquivo ao mesmo
/// tempo dariam duas janelas).
static OPENING: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
/// Janelas escondidas pelo bloqueio (R13).
static HIDDEN: AtomicBool = AtomicBool::new(false);

fn docs() -> MutexGuard<'static, Option<HashMap<String, Entry>>> {
    lock(&DOCS)
}

fn labels() -> Vec<String> {
    let mut v: Vec<String> = docs()
        .as_ref()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Trabalhador e páginas da janela, copiados para fora do lock.
fn lookup(label: &str) -> Option<(Arc<Worker>, Pages)> {
    docs()
        .as_ref()
        .and_then(|m| m.get(label))
        .map(|e| (e.worker.clone(), e.pages.clone()))
}

/// Janelas do leitor abertas (tema, proteção de tela, bloqueio).
pub fn windows(app: &AppHandle) -> Vec<WebviewWindow> {
    labels()
        .iter()
        .filter_map(|l| app.get_webview_window(l))
        .collect()
}

/// Troca de idioma: as janelas do leitor passam a usar o novo.
pub fn relabel(app: &AppHandle) {
    let script = crate::lang::set_script();
    for w in windows(app) {
        let _ = w.eval(&script);
    }
}

/// "Esqueci o PIN": fecha os leitores de anexos (dados das contas, que a
/// recuperação apaga); os bytes saem da memória com a entrada do registro.
pub fn close_attachments(app: &AppHandle) {
    let labels: Vec<String> = docs()
        .as_ref()
        .map(|m| {
            m.iter()
                .filter(|(_, e)| e.attachment.is_some())
                .map(|(l, _)| l.clone())
                .collect()
        })
        .unwrap_or_default();
    for label in labels {
        if let Some(w) = app.get_webview_window(&label) {
            let _ = w.destroy();
        }
    }
}

/// Fecha todas as janelas do leitor (a principal foi destruída); cada uma
/// encerra o seu trabalhador ao ser destruída.
pub fn close_all(app: &AppHandle) {
    for w in windows(app) {
        let _ = w.destroy();
    }
}

fn locked(app: &AppHandle) -> bool {
    app.state::<AppState>().lock().locked
}

/// Bloqueio (R13): esconde as janelas do leitor e as mostra de volta.
pub fn sync_lock(app: &AppHandle) {
    let locked = locked(app);
    if HIDDEN.swap(locked, Ordering::SeqCst) == locked {
        return;
    }
    for w in windows(app) {
        if locked {
            let _ = w.hide();
        } else {
            let _ = w.show();
        }
    }
}

// ---------------------------------------------------------- abrir e janela

/// O que o leitor abre: `.pdf` (R10, R11).
pub fn is_pdf_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

fn canonical(path: &Path) -> PathBuf {
    crate::sheets::plain_path(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
}

fn title_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "PDF".to_string())
}

/// Erro do trabalhador ao abrir → código para a interface. Queda, prazo ou
/// memória enquanto abre apontam para o arquivo: ilegível ou grande demais.
fn open_error(code: &str) -> String {
    match code {
        "memory" | "tooLarge" => "pdfTooLarge",
        "timeout" | "crashed" | "closed" | "protocol" => "corrupt",
        other => other,
    }
    .to_string()
}

/// Abre o PDF numa janela nova (ou traz a que já o mostra). Bloqueante:
/// chamar fora da thread principal. Erros: `locked`, `pdfTooLarge`, `notPdf`,
/// `encrypted`, `corrupt` e `io:…`.
pub(crate) fn open_path(app: &AppHandle, path: PathBuf) -> CmdResult<()> {
    if locked(app) {
        return Err("locked".into());
    }
    let canon = canonical(&path);
    if !lock(&OPENING)
        .get_or_insert_with(HashSet::new)
        .insert(canon.clone())
    {
        return Ok(());
    }
    let result = open_new(app, &path, canon.clone());
    if let Some(set) = lock(&OPENING).as_mut() {
        set.remove(&canon);
    }
    result
}

fn open_new(app: &AppHandle, path: &Path, canon: PathBuf) -> CmdResult<()> {
    let open = docs().as_ref().and_then(|m| {
        m.iter()
            .find(|(_, e)| e.path.as_ref() == Some(&canon))
            .map(|(l, _)| l.clone())
    });
    if let Some(label) = open {
        if let Some(w) = app.get_webview_window(&label) {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
        crate::docs::touch(app, &canon);
        return Ok(());
    }
    let max = papeo_pdf::MAX_BYTES as u64;
    let len = std::fs::metadata(path)
        .map_err(|e| format!("io:{e}"))?
        .len();
    if len > max {
        return Err("pdfTooLarge".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("io:{e}"))?;
    if bytes.len() as u64 > max {
        return Err("pdfTooLarge".into());
    }
    start(app, bytes, Some(canon.clone()), None, title_of(path))?;
    // Recentes da tela Documentos (R11).
    crate::docs::touch(app, &canon);
    Ok(())
}

/// Abre um anexo PDF no leitor (R12): sem arquivo no disco, fora dos
/// recentes e da posição; "Salvar uma cópia" grava os bytes com a marca de
/// arquivo vindo da internet. Bloqueante: chamar fora da thread principal.
pub(crate) fn open_attachment(app: &AppHandle, bytes: Vec<u8>, file_name: &str) -> CmdResult<()> {
    if locked(app) {
        return Err("locked".into());
    }
    if bytes.len() > papeo_pdf::MAX_BYTES {
        return Err("pdfTooLarge".into());
    }
    let title = title_of(Path::new(file_name));
    let copy = Arc::new(bytes);
    start(app, copy.to_vec(), None, Some(copy), title)
}

/// Confere o cabeçalho, inicia o trabalhador, abre o PDF nele e cria a
/// janela. Falha em qualquer passo encerra o trabalhador.
fn start(
    app: &AppHandle,
    bytes: Vec<u8>,
    path: Option<PathBuf>,
    attachment: Option<Arc<Vec<u8>>>,
    title: String,
) -> CmdResult<()> {
    let head = &bytes[..bytes.len().min(1024)];
    if !head.windows(5).any(|w| w == b"%PDF-") {
        return Err("notPdf".into());
    }
    let label = format!("{PREFIX}{}", SEQ.fetch_add(1, Ordering::SeqCst) + 1);
    let worker = Worker::spawn(app, &label)?;
    let pages = match worker.call(Request::Open, bytes, REQUEST_TIMEOUT) {
        Ok((Response::Meta { pages }, _)) => Arc::new(pages),
        Ok((Response::Error { code }, _)) => return Err(open_error(&code)),
        Ok(_) => return Err(open_error("protocol")),
        Err(code) => return Err(open_error(code)),
    };
    // Anexo: bloquear (e "Esqueci o PIN") durante a abertura não pode
    // deixar o leitor aparecer depois com os bytes (R12).
    if attachment.is_some() && locked(app) {
        worker.shutdown();
        return Err("locked".into());
    }
    docs().get_or_insert_with(HashMap::new).insert(
        label.clone(),
        Entry {
            path,
            attachment,
            title: title.clone(),
            worker: worker.clone(),
            pages,
        },
    );
    if let Err(e) = build_window(app, &label, &title) {
        let removed = docs().as_mut().and_then(|m| m.remove(&label));
        drop(removed);
        worker.shutdown();
        return Err(format!("io:{e}"));
    }
    Ok(())
}

fn build_window(app: &AppHandle, label: &str, title: &str) -> tauri::Result<()> {
    let (protected, appearance) = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        (
            inner.config.settings.protect_screen,
            inner.config.settings.appearance,
        )
    };
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::App(Default::default()))
        .initialization_script(crate::lang::view_script("pdf"))
        .title(title)
        .inner_size(980.0, 760.0)
        .min_inner_size(420.0, 320.0)
        .content_protected(protected)
        .theme(crate::window_theme(appearance))
        .visible(true)
        .build()?;
    let handle = app.clone();
    let label = label.to_string();
    window.on_window_event(move |event| on_event(&handle, &label, event));
    // Bloqueado enquanto a janela nascia: `sync_lock` já passou sem ela.
    if HIDDEN.load(Ordering::SeqCst) || locked(app) {
        let _ = window.hide();
    } else {
        let _ = window.set_focus();
    }
    Ok(())
}

fn on_event(app: &AppHandle, label: &str, event: &WindowEvent) {
    match event {
        WindowEvent::Destroyed => {
            // Fora do lock: encerrar o processo espera por ele.
            let entry = docs().as_mut().and_then(|m| m.remove(label));
            if let Some(entry) = entry {
                entry.worker.shutdown();
            }
        }
        // Ler um PDF é usar o Papeo: o bloqueio automático não conta.
        WindowEvent::Focused(focused) => {
            let state = app.state::<AppState>();
            let mut inner = state.lock();
            if *focused {
                inner.unfocused_since = None;
            } else if !inner.window_focused && inner.unfocused_since.is_none() {
                inner.unfocused_since = Some(Instant::now());
            }
        }
        _ => {}
    }
}

// ------------------------------------------------------ protocolo de imagens

/// Motivo de recusa de uma imagem.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Reject {
    /// Outra webview pediu.
    Forbidden,
    /// Caminho ou escala fora do formato.
    BadRequest,
    /// Página fora do documento.
    NotFound,
}

impl Reject {
    fn status(&self) -> u16 {
        match self {
            Reject::Forbidden => 403,
            Reject::BadRequest => 400,
            Reject::NotFound => 404,
        }
    }
}

/// Valida `/<rótulo>/<página>/<escala>.png` pedido pela webview
/// `webview_label` de um documento com `pages` páginas: o rótulo do caminho
/// deve ser o da própria webview (403), a escala deve estar na lista (400) e
/// a página dentro do documento (404). Devolve (página, escala).
pub(crate) fn parse_image_path(
    path: &str,
    webview_label: &str,
    pages: usize,
) -> Result<(usize, f32), Reject> {
    let mut parts = path.strip_prefix('/').unwrap_or(path).split('/');
    let (label, page, file) = (parts.next(), parts.next(), parts.next());
    if label != Some(webview_label) {
        return Err(Reject::Forbidden);
    }
    let (Some(page), Some(file), None) = (page, file, parts.next()) else {
        return Err(Reject::BadRequest);
    };
    let scale = file
        .strip_suffix(".png")
        .and_then(|text| SCALES.iter().find(|(t, _)| *t == text))
        .map(|(_, value)| *value)
        .ok_or(Reject::BadRequest)?;
    if page.is_empty() || page.len() > 9 || !page.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Reject::BadRequest);
    }
    let page: usize = page.parse().map_err(|_| Reject::BadRequest)?;
    if page >= pages {
        return Err(Reject::NotFound);
    }
    Ok((page, scale))
}

fn text_response(status: u16, body: &str) -> http::Response<Vec<u8>> {
    http::Response::builder()
        .status(status)
        .header(http::header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(http::header::CACHE_CONTROL, "no-store")
        .body(body.as_bytes().to_vec())
        .unwrap_or_default()
}

/// Responde a um pedido de imagem. Bloqueante (espera o trabalhador).
pub(crate) fn serve(webview_label: &str, path: &str) -> http::Response<Vec<u8>> {
    let entry = lookup(webview_label);
    let pages = entry.as_ref().map_or(0, |(_, pages)| pages.len());
    let (page, scale) = match parse_image_path(path, webview_label, pages) {
        Ok(ok) => ok,
        Err(reject) => {
            let why = match reject {
                Reject::Forbidden => "forbidden",
                Reject::BadRequest => "bad request",
                Reject::NotFound => "not found",
            };
            return text_response(reject.status(), why);
        }
    };
    let Some((worker, _)) = entry else {
        return text_response(404, "not found");
    };
    match worker.render(page, scale) {
        Ok(png) => http::Response::builder()
            .status(200)
            .header(http::header::CONTENT_TYPE, "image/png")
            // Sem cache: o rótulo se repete entre execuções e a página não
            // deve ficar gravada no disco do perfil da webview.
            .header(http::header::CACHE_CONTROL, "no-store")
            .body(png)
            .unwrap_or_default(),
        Err((status, why)) => text_response(status, &why),
    }
}

/// Manipulador do esquema `papeo-pdf` (registrado em `run`).
pub(crate) fn protocol(
    ctx: tauri::UriSchemeContext<'_, tauri::Wry>,
    request: http::Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    if request.method() != http::Method::GET {
        responder.respond(text_response(405, "method not allowed").map(Cow::Owned));
        return;
    }
    let label = ctx.webview_label().to_string();
    let path = request.uri().path().to_string();
    // O desenho espera o trabalhador: fora da thread principal.
    tauri::async_runtime::spawn_blocking(move || {
        responder.respond(serve(&label, &path).map(Cow::Owned));
    });
}

/// Pid do trabalhador da janela (autoteste).
#[cfg(feature = "selftest")]
pub(crate) fn worker_pid(label: &str) -> Option<u32> {
    lookup(label).map(|(worker, _)| worker.pid)
}

// --------------------------------------------------------------- comandos

#[derive(Serialize)]
pub struct PageOut {
    w: f32,
    h: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaOut {
    title: String,
    path: Option<String>,
    pages: Vec<PageOut>,
    lang: &'static str,
    /// Onde a pessoa parou da última vez (R9).
    position: Option<crate::pdf_positions::Position>,
}

/// Janela principal e tela Documentos: abrir um PDF (R11). Sem caminho,
/// pergunta num diálogo.
#[tauri::command]
pub async fn pdf_open(app: AppHandle, path: Option<String>) -> CmdResult<()> {
    if locked(&app) {
        return Err("locked".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let path = match path {
            Some(p) => PathBuf::from(p),
            None => {
                use tauri_plugin_dialog::DialogExt;
                let mut dialog = app
                    .dialog()
                    .file()
                    .add_filter(papeo_core::i18n::tr("Documento PDF"), &["pdf"]);
                if let Some(main) = app.get_webview_window(crate::state::MAIN_WINDOW) {
                    dialog = dialog.set_parent(&main);
                }
                match dialog.blocking_pick_file().and_then(|p| p.into_path().ok()) {
                    Some(p) => p,
                    None => return Ok(()),
                }
            }
        };
        if !is_pdf_file(&path) {
            return Err("notPdf".into());
        }
        open_path(&app, path)
    })
    .await
    .map_err(|e| format!("io:{e}"))?
}

/// Título, caminho e tamanho das páginas do documento da janela.
#[tauri::command]
pub async fn pdf_meta(webview: Webview) -> CmdResult<MetaOut> {
    let label = webview.label();
    let mut out = docs()
        .as_ref()
        .and_then(|m| m.get(label))
        .map(|e| MetaOut {
            title: e.title.clone(),
            path: e.path.as_ref().map(|p| p.display().to_string()),
            pages: e.pages.iter().map(|&(w, h)| PageOut { w, h }).collect(),
            lang: match lang() {
                Lang::Pt => "pt",
                Lang::En => "en",
            },
            position: None,
        })
        .ok_or_else(|| "io:closed".to_string())?;
    // Fora do registro: lê o arquivo de posições (lock próprio).
    if let Some(path) = out.path.as_ref().map(PathBuf::from) {
        out.position = crate::pdf_positions::get(webview.app_handle(), &path)
            .filter(|p| p.page < out.pages.len());
    }
    Ok(out)
}

/// Caminho, número de páginas e título do documento da janela.
fn source_of(webview: &Webview) -> CmdResult<(Option<PathBuf>, usize, String)> {
    docs()
        .as_ref()
        .and_then(|m| m.get(webview.label()))
        .map(|e| (e.path.clone(), e.pages.len(), e.title.clone()))
        .ok_or_else(|| "io:closed".to_string())
}

/// De onde vem a cópia: o arquivo do disco ou os bytes do anexo.
enum CopySource {
    File(PathBuf),
    Attachment(Arc<Vec<u8>>),
}

fn copy_source_of(webview: &Webview) -> CmdResult<(CopySource, String)> {
    docs()
        .as_ref()
        .and_then(|m| m.get(webview.label()))
        .ok_or_else(|| "io:closed".to_string())
        .and_then(|e| {
            let source = match (&e.path, &e.attachment) {
                (Some(p), _) => CopySource::File(p.clone()),
                (None, Some(b)) => CopySource::Attachment(b.clone()),
                (None, None) => return Err("noSource".to_string()),
            };
            Ok((source, e.title.clone()))
        })
}

/// Grava `bytes` em `dst` sem deixar `dst` pela metade (temporário na pasta
/// de destino e troca).
pub(crate) fn write_file(bytes: &[u8], dst: &Path) -> std::io::Result<()> {
    let name = dst
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "copia.pdf".into());
    let tmp = dst.with_file_name(format!(".{name}.papeo-tmp"));
    let done = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, dst));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// Guarda onde a pessoa está (R9). PDF sem caminho (anexo) não guarda.
#[tauri::command]
pub async fn pdf_position(webview: Webview, page: usize, zoom: f64) -> CmdResult<()> {
    let (path, count, _) = source_of(&webview)?;
    let Some(path) = path else {
        return Ok(());
    };
    if page >= count {
        return Err("pageOutOfRange".into());
    }
    let app = webview.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::pdf_positions::set(&app, &path, crate::pdf_positions::Position { page, zoom })
    })
    .await
    .map_err(|e| format!("io:{e}"))?
}

/// Imprime pela webview da janela (R6): a interface já montou as páginas.
#[tauri::command]
pub async fn pdf_print(webview: Webview) -> CmdResult<()> {
    let app = webview.app_handle().clone();
    if locked(&app) {
        return Err("locked".into());
    }
    let window = app
        .get_webview_window(webview.label())
        .ok_or_else(|| "io:closed".to_string())?;
    window.print().map_err(|e| format!("io:{e}"))
}

/// Destino do "Salvar uma cópia" no autoteste (no lugar do diálogo).
#[cfg(feature = "selftest")]
pub(crate) static SAVE_TARGET: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Os dois caminhos são o mesmo arquivo (o destino pode não existir).
fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Copia `src` para `dst` sem deixar `dst` pela metade: copia para um
/// temporário na pasta de destino e troca. Mesmo arquivo: nada a fazer
/// (`false`).
pub(crate) fn copy_file(src: &Path, dst: &Path) -> std::io::Result<bool> {
    if same_file(src, dst) {
        return Ok(false);
    }
    let name = dst
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "copia.pdf".into());
    let tmp = dst.with_file_name(format!(".{name}.papeo-tmp"));
    let done = std::fs::copy(src, &tmp).and_then(|_| std::fs::rename(&tmp, dst));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done.map(|()| true)
}

/// "Salvar uma cópia" (R6): o arquivo como ele é, onde a pessoa escolher.
/// `None` se ela cancelar. De anexo (R12): os bytes, na pasta de downloads
/// por padrão, com a marca de arquivo vindo da internet.
#[tauri::command]
pub async fn pdf_save_copy(webview: Webview) -> CmdResult<Option<String>> {
    let app = webview.app_handle().clone();
    if locked(&app) {
        return Err("locked".into());
    }
    let (source, title) = copy_source_of(&webview)?;
    let label = webview.label().to_string();
    let dir = match &source {
        CopySource::File(src) => src.parent().map(Path::to_path_buf),
        CopySource::Attachment(_) => None,
    }
    .unwrap_or_else(|| crate::downloads::downloads_dir(&app));
    #[cfg(feature = "selftest")]
    let picked = {
        let _ = (&label, &dir, &title);
        lock(&SAVE_TARGET).take()
    };
    #[cfg(not(feature = "selftest"))]
    let picked = {
        use tauri_plugin_dialog::DialogExt;
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let mut dialog = app
                .dialog()
                .file()
                .add_filter("PDF", &["pdf"])
                .set_file_name(&title)
                .set_directory(dir);
            if let Some(w) = app.get_webview_window(&label) {
                dialog = dialog.set_parent(&w);
            }
            dialog.blocking_save_file().and_then(|p| p.into_path().ok())
        })
        .await
        .map_err(|e| format!("io:{e}"))?
    };
    let Some(mut dst) = picked else {
        return Ok(None);
    };
    let is_pdf = dst
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    if !is_pdf {
        let mut s = dst.into_os_string();
        s.push(".pdf");
        dst = PathBuf::from(s);
        // O diálogo confirmou a troca do nome digitado, não deste.
        if dst.exists() {
            return Err("exists".into());
        }
    }
    // O app pode ter bloqueado com o diálogo aberto.
    if locked(&app) {
        return Err("locked".into());
    }
    let shown = crate::sheets::plain_path(dst.clone()).display().to_string();
    tauri::async_runtime::spawn_blocking(move || match source {
        CopySource::File(src) => copy_file(&src, &dst).map(|_| ()),
        CopySource::Attachment(bytes) => write_file(&bytes, &dst).map(|()| {
            crate::mailbox::mark_downloaded(&dst);
        }),
    })
    .await
    .map_err(|e| format!("io:{e}"))?
    .map_err(|e| format!("io:{e}"))?;
    Ok(Some(shown))
}

/// Trabalhador e páginas do documento da janela que chamou.
fn worker_of(webview: &Webview) -> CmdResult<(Arc<Worker>, Pages)> {
    lookup(webview.label()).ok_or_else(|| "io:closed".to_string())
}

/// Roda um pedido JSON ao trabalhador fora da thread do comando.
async fn ask<T: serde::de::DeserializeOwned + Send + 'static>(
    worker: Arc<Worker>,
    request: Request,
    timeout: Duration,
) -> CmdResult<T> {
    let queued = matches!(request, Request::Text { .. });
    tauri::async_runtime::spawn_blocking(move || {
        if queued {
            worker.json_queued(request, timeout)
        } else {
            worker.json(request, timeout)
        }
    })
    .await
    .map_err(|e| format!("io:{e}"))?
}

fn check_page(pages: &Pages, page: usize) -> CmdResult<()> {
    if page < pages.len() {
        Ok(())
    } else {
        Err("pageOutOfRange".into())
    }
}

/// Texto da página (camada de seleção, R5).
#[tauri::command]
pub async fn pdf_text(webview: Webview, page: usize) -> CmdResult<pdf_worker::TextOut> {
    let (worker, pages) = worker_of(&webview)?;
    check_page(&pages, page)?;
    ask(worker, Request::Text { page }, RENDER_TIMEOUT).await
}

/// Um lote da busca a partir de `from` (R3); `next` diz de onde continuar.
#[tauri::command]
pub async fn pdf_find(
    webview: Webview,
    query: String,
    from: usize,
) -> CmdResult<pdf_worker::FindOut> {
    if query.chars().count() > MAX_QUERY_CHARS {
        return Err("queryTooLong".into());
    }
    let (worker, pages) = worker_of(&webview)?;
    if query.trim().is_empty() || from >= pages.len() {
        return Ok(pdf_worker::FindOut {
            hits: Vec::new(),
            next: None,
        });
    }
    let to = from.saturating_add(FIND_BATCH).min(pages.len());
    ask(worker, Request::Find { query, from, to }, RENDER_TIMEOUT).await
}

/// Sumário (marcadores) do documento (R4).
#[tauri::command]
pub async fn pdf_outline(webview: Webview) -> CmdResult<Vec<pdf_worker::OutlineOut>> {
    let (worker, _) = worker_of(&webview)?;
    ask(worker, Request::Outline, REQUEST_TIMEOUT).await
}

/// Links da página (R7).
#[tauri::command]
pub async fn pdf_links(webview: Webview, page: usize) -> CmdResult<Vec<pdf_worker::LinkOut>> {
    let (worker, pages) = worker_of(&webview)?;
    check_page(&pages, page)?;
    ask(worker, Request::Links { page }, RENDER_TIMEOUT).await
}

/// Abre o link externo `index` da página (R7). O endereço é relido do
/// trabalhador, nunca recebido da janela, e abre pelo caminho dos links das
/// contas (prévia do Papeo ou navegador; `mailto` no programa padrão).
#[tauri::command]
pub async fn pdf_open_link(webview: Webview, page: usize, index: usize) -> CmdResult<()> {
    let app = webview.app_handle().clone();
    if locked(&app) {
        return Err("locked".into());
    }
    let (worker, pages) = worker_of(&webview)?;
    check_page(&pages, page)?;
    let links: Vec<pdf_worker::LinkOut> =
        ask(worker, Request::Links { page }, RENDER_TIMEOUT).await?;
    let url = links
        .into_iter()
        .nth(index)
        .and_then(|l| l.uri)
        .and_then(|u| tauri::Url::parse(&u).ok())
        .filter(|u| matches!(u.scheme(), "http" | "https" | "mailto"))
        .ok_or_else(|| "badLink".to_string())?;
    crate::webviews::open_link(&app, url);
    Ok(())
}

/// Fecha a janela (e, com ela, o trabalhador).
#[tauri::command]
pub async fn pdf_close(webview: Webview) -> CmdResult<()> {
    let app = webview.app_handle().clone();
    if let Some(w) = app.get_webview_window(webview.label()) {
        w.destroy().map_err(|e| format!("io:{e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_path_accepts_the_own_window_and_listed_scales() {
        for (text, scale) in SCALES {
            let path = format!("/pdf-3/12/{text}.png");
            assert_eq!(parse_image_path(&path, "pdf-3", 13), Ok((12, scale)));
        }
        // Sem a barra inicial também (alguns hosts a tiram).
        assert_eq!(parse_image_path("pdf-3/0/1.png", "pdf-3", 1), Ok((0, 1.0)));
    }

    #[test]
    fn image_path_refuses_another_webview() {
        for webview in ["ui", "main", "pdf-4", "pdf-33", "sheet-3", ""] {
            assert_eq!(
                parse_image_path("/pdf-3/0/1.png", webview, 5),
                Err(Reject::Forbidden),
                "{webview}"
            );
        }
        // O rótulo é conferido antes do resto do caminho.
        assert_eq!(
            parse_image_path("/pdf-3/lixo", "ui", 5),
            Err(Reject::Forbidden)
        );
    }

    #[test]
    fn copy_file_copies_and_replaces_but_never_onto_itself() {
        let dir = std::env::temp_dir().join(format!("papeo-pdf-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("a.pdf");
        let dst = dir.join("b.pdf");
        std::fs::write(&src, b"%PDF-original").unwrap();
        std::fs::write(&dst, b"antigo").unwrap();
        assert!(copy_file(&src, &dst).unwrap());
        assert_eq!(std::fs::read(&dst).unwrap(), b"%PDF-original");
        // Sobre si mesmo: nada muda (sem truncar).
        assert!(!copy_file(&src, &src).unwrap());
        assert_eq!(std::fs::read(&src).unwrap(), b"%PDF-original");
        // Origem que sumiu: erro, sem temporário largado e destino intacto.
        assert!(copy_file(&dir.join("x.pdf"), &dst).is_err());
        assert_eq!(std::fs::read(&dst).unwrap(), b"%PDF-original");
        let left = std::fs::read_dir(&dir).unwrap().flatten().count();
        assert_eq!(left, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_file_replaces_whole_and_leaves_no_temp() {
        let dir = std::env::temp_dir().join(format!("papeo-pdf-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dst = dir.join("anexo.pdf");
        std::fs::write(&dst, b"antigo e mais comprido").unwrap();
        write_file(b"%PDF-novo", &dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"%PDF-novo");
        // Pasta que não existe: erro, sem temporário largado.
        assert!(write_file(b"x", &dir.join("nao").join("a.pdf")).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().flatten().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_path_refuses_scales_outside_the_list() {
        for file in [
            "0.png",
            "0.2.png",
            ".25.png",
            "1.0.png",
            "01.png",
            "5.png",
            "8.png",
            "-1.png",
            "nan.png",
            "inf.png",
            "1e0.png",
            ".png",
            "1",
            "1.jpg",
            "1.PNG",
            "1.png.png",
            "",
        ] {
            let path = format!("/pdf-3/0/{file}");
            assert_eq!(
                parse_image_path(&path, "pdf-3", 5),
                Err(Reject::BadRequest),
                "{file}"
            );
        }
    }

    #[test]
    fn image_path_checks_the_page() {
        assert_eq!(
            parse_image_path("/pdf-3/5/1.png", "pdf-3", 5),
            Err(Reject::NotFound)
        );
        assert_eq!(
            parse_image_path("/pdf-3/0/1.png", "pdf-3", 0),
            Err(Reject::NotFound)
        );
        for page in ["", "-1", "+1", "1.5", "a", "0x1", "1234567890", " 1"] {
            let path = format!("/pdf-3/{page}/1.png");
            assert_eq!(
                parse_image_path(&path, "pdf-3", 5),
                Err(Reject::BadRequest),
                "{page:?}"
            );
        }
    }

    #[test]
    fn image_path_refuses_wrong_shapes() {
        // Sem rótulo, não é a própria janela: 403.
        for path in ["/", ""] {
            assert_eq!(
                parse_image_path(path, "pdf-3", 5),
                Err(Reject::Forbidden),
                "{path:?}"
            );
        }
        for path in [
            "/pdf-3",
            "/pdf-3/0",
            "/pdf-3/0/1.png/extra",
            "/pdf-3//1.png",
        ] {
            assert_eq!(
                parse_image_path(path, "pdf-3", 5),
                Err(Reject::BadRequest),
                "{path:?}"
            );
        }
    }

    #[test]
    fn rejections_map_to_http_status() {
        assert_eq!(Reject::Forbidden.status(), 403);
        assert_eq!(Reject::BadRequest.status(), 400);
        assert_eq!(Reject::NotFound.status(), 404);
    }

    #[test]
    fn open_errors_are_codes_for_the_interface() {
        assert_eq!(open_error("memory"), "pdfTooLarge");
        assert_eq!(open_error("tooLarge"), "pdfTooLarge");
        assert_eq!(open_error("crashed"), "corrupt");
        assert_eq!(open_error("timeout"), "corrupt");
        assert_eq!(open_error("encrypted"), "encrypted");
        assert_eq!(open_error("notPdf"), "notPdf");
    }
}
