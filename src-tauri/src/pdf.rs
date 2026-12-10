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
//!
//! Edição (spec 37, tarefa 3): o app guarda a lista de operações de cada
//! janela (desfazer e refazer andam nela) e manda a lista inteira ao
//! trabalhador, que a aplica sobre o PDF como foi aberto. Salvar pede os
//! bytes ao trabalhador e grava por temporário e troca. O estado da edição
//! tem lock próprio por janela, segurado durante a conversa com o
//! trabalhador (edições da mesma janela em série) e nunca pego com o
//! registro na mão.

use crate::pdf_worker::{self, FrameError, Request, Response};
use crate::state::AppState;
use papeo_core::i18n::{lang, Lang};
use papeo_pdf::edit::{Op, Protect};
use papeo_pdf::{Password, Perm, Protection};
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
/// Pede à interface a pergunta Salvar/Descartar/Cancelar (spec 37 R5).
pub const ASK_CLOSE: &str = "pdf-ask-close";
/// O app bloqueou: a janela apaga o que foi digitado nos campos de senha
/// (spec 46 R24).
pub const LOCKED: &str = "pdf-locked";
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
/// Prazo de uma edição ou da montagem do arquivo para salvar (spec 37 R30).
const EDIT_TIMEOUT: Duration = Duration::from_secs(60);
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
pub(crate) mod job {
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
        if first != "closed" {
            crate::diag::record(papeo_core::diagnostic::Area::Pdf, "pdf-worker-failed");
        }
        if first != "closed" && self.app.get_webview_window(&self.label).is_some() {
            let _ = self.app.emit_to(&self.label, WORKER_FAILED, first);
        }
        first
    }

    /// A janela fechou: encerra o processo sem avisar ninguém.
    fn shutdown(&self) {
        let _ = self.fail("closed");
    }

    /// O processo já terminou (caiu sem que um pedido percebesse ainda).
    fn exited(&self) -> bool {
        lock(&self.child)
            .as_mut()
            .is_none_or(|c| !matches!(c.try_wait(), Ok(None)))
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

pub(crate) fn process_memory(system: &mut System, pid: u32) -> Option<u64> {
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
    /// Páginas e proteção do documento aberto.
    doc: Doc,
    /// Veio da internet (anexo): toda gravação leva a marca (spec 37 R7).
    from_internet: bool,
    /// Alterações não salvas: cópia do estado da edição, lida sem o lock
    /// dela (o fechar da janela roda na thread principal).
    modified: bool,
    /// Edição da janela (lock próprio).
    edit: Arc<Mutex<EditState>>,
    /// Resultado de "Juntar PDFs…" com algum arquivo que pedia senha (spec
    /// 46 R20).
    protected_sources: bool,
}

/// O documento aberto na janela: muda de uma vez quando a senha certa o
/// abre ou quando o trabalhador é refeito com outra proteção (spec 46).
struct Doc {
    pages: Pages,
    /// Documento com assinatura digital (spec 37 R8).
    signed: bool,
    /// Documento com formulário (spec 37 R16).
    form: bool,
    /// PDF que pede senha e ainda não foi aberto: a janela mostra só o
    /// pedido de senha, sem páginas (spec 46 R1).
    locked_doc: bool,
    /// Senha que abriu o documento (de abertura ou de dono), só na memória e
    /// zerada ao soltar a entrada (fechar a janela): refaz o trabalhador
    /// sem pedir de novo (R2, R23).
    password: Option<Password>,
    /// Proteção do documento (nunca a senha).
    protection: Option<Protection>,
}

impl Doc {
    /// O trabalhador abriu o documento (ou o liberou como dono): a entrada
    /// passa a dizer o mesmo que ele.
    fn opened(&mut self, o: Opened, password: Option<Password>) {
        self.pages = o.pages;
        self.signed = o.signed;
        self.form = o.form;
        self.protection = o.protection;
        self.password = password;
        self.locked_doc = false;
    }

    /// A senha de abertura só vale na janela bloqueada e a de dono só
    /// depois dela (R1, R9).
    fn unlock_route(locked_doc: bool, owner: bool) -> CmdResult<()> {
        if owner == locked_doc {
            return Err(if locked_doc { "locked" } else { "notLocked" }.into());
        }
        Ok(())
    }
}

/// Tamanho e data do arquivo quando foi aberto ou salvo (spec 37 R6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<std::time::SystemTime>,
}

impl Stamp {
    fn of(path: &Path) -> Option<Stamp> {
        let m = std::fs::metadata(path).ok()?;
        Some(Stamp {
            len: m.len(),
            modified: m.modified().ok(),
        })
    }
}

/// Lista de operações da janela e o que foi salvo (spec 37 R4, R5).
#[derive(Default)]
pub(crate) struct EditState {
    /// Operações; as de `cursor` em diante foram desfeitas (refazer).
    ops: Vec<Op>,
    cursor: usize,
    /// `cursor` da última gravação; `None` quando aquele ponto deixou de
    /// existir (desfez abaixo dele e fez outra coisa).
    saved: Option<usize>,
    /// Muda a cada edição: a interface pede as imagens de novo.
    rev: u64,
    /// O PDF como foi aberto, guardado na primeira edição para refazer o
    /// trabalhador se ele cair (R28).
    base: Option<Arc<Vec<u8>>>,
    /// Arquivo no disco quando foi aberto ou salvo (R6).
    stamp: Option<Stamp>,
    /// Título mostrado (com a marca de modificado).
    shown_title: String,
    /// PDFs que `InsertPages` cita (R25), na ordem do trabalhador, com a
    /// senha de cada um (spec 46 R20): mandados de novo quando ele é
    /// refeito.
    sources: Vec<(Arc<Vec<u8>>, Password)>,
    /// Arquivo escolhido em "Inserir de outro PDF" que pediu senha: a
    /// próxima chamada com senha usa ele, sem abrir o diálogo de novo.
    pending_insert: Option<PathBuf>,
    /// O arquivo foi gravado com uma proteção que a janela não conseguiu
    /// reabrir: a janela ainda edita o documento anterior, e gravar nele
    /// de novo trocaria a proteção nova pela velha.
    stale: bool,
}

impl EditState {
    fn new(stamp: Option<Stamp>, title: &str) -> EditState {
        EditState {
            saved: Some(0),
            stamp,
            shown_title: title.to_string(),
            ..EditState::default()
        }
    }

    pub(crate) fn modified(&self) -> bool {
        self.saved != Some(self.cursor)
    }

    /// Acrescenta uma operação depois do cursor (o que estava desfeito sai).
    fn push(&mut self, op: Op) {
        if self.saved.is_some_and(|s| s > self.cursor) {
            self.saved = None;
        }
        self.ops.truncate(self.cursor);
        self.ops.push(op);
        self.cursor += 1;
        self.rev += 1;
    }

    /// Volta uma operação; `false` se não havia o que desfazer.
    fn undo(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        self.cursor -= 1;
        self.rev += 1;
        true
    }

    /// Reaplica a operação desfeita; `false` se não havia.
    fn redo(&mut self) -> bool {
        if self.cursor >= self.ops.len() {
            return false;
        }
        self.cursor += 1;
        self.rev += 1;
        true
    }

    /// O ponto atual passou a ser o do arquivo gravado.
    fn mark_saved(&mut self) {
        self.saved = Some(self.cursor);
    }

    fn applied(&self) -> &[Op] {
        &self.ops[..self.cursor]
    }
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
        .map(|e| (e.worker.clone(), e.doc.pages.clone()))
}

/// Rótulos das janelas do leitor (saída do app, spec 37 R5).
pub(crate) fn labels_snapshot() -> Vec<String> {
    labels()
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
    // Anexos e cópias de trabalho do Nextcloud (spec 51, R29); o caminho é
    // conferido fora do lock.
    let open: Vec<(String, bool, Option<PathBuf>)> = docs()
        .as_ref()
        .map(|m| {
            m.iter()
                .map(|(l, e)| (l.clone(), e.attachment.is_some(), e.path.clone()))
                .collect()
        })
        .unwrap_or_default();
    let labels = open
        .into_iter()
        .filter(|(_, attachment, path)| {
            *attachment
                || path
                    .as_deref()
                    .is_some_and(|p| crate::cloud_work::is_work(app, p))
        })
        .map(|(l, _, _)| l);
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
    if locked {
        // Campos de senha apagados antes de esconder (spec 46 R24): nas
        // janelas do leitor e no pedido do "Juntar PDFs…" da principal.
        let _ = app.emit(LOCKED, ());
    }
    for w in windows(app) {
        if locked {
            let _ = w.hide();
        } else {
            let _ = w.show();
        }
    }
    if locked {
        // "Juntar PDFs…" à espera de senha: as dadas saem da memória, e um
        // `merge_job` em andamento não as guarda de volta.
        merge_reset();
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
/// `encryptedUnsupported`, `corrupt` e `io:…`. O PDF que pede senha abre
/// numa janela bloqueada (spec 46 R1).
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
    // Antes de ler: uma mudança no disco durante a leitura também conta
    // como mudança (R6).
    let stamp = Stamp::of(path);
    let bytes = std::fs::read(path).map_err(|e| format!("io:{e}"))?;
    if bytes.len() as u64 > max {
        return Err("pdfTooLarge".into());
    }
    start(
        app,
        bytes,
        Some(canon.clone()),
        stamp,
        None,
        title_of(path),
        Origin::File,
    )?;
    // Recentes da tela Documentos (R11).
    crate::docs::touch(app, &canon);
    Ok(())
}

/// Abre um PDF gerado por outra janela (o documento de texto para
/// imprimir, spec 50 R18): só na memória, como o de "Juntar PDFs", e
/// marcado como vindo da internet se a origem era. Bloqueante.
pub(crate) fn open_generated(
    app: &AppHandle,
    bytes: Vec<u8>,
    title: String,
    from_internet: bool,
) -> CmdResult<()> {
    if locked(app) {
        return Err("locked".into());
    }
    if bytes.len() > papeo_pdf::MAX_BYTES {
        return Err("pdfTooLarge".into());
    }
    start(
        app,
        bytes,
        None,
        None,
        None,
        title,
        Origin::Merged {
            from_internet,
            protected_sources: false,
        },
    )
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
    start(
        app,
        copy.to_vec(),
        None,
        None,
        Some(copy),
        title,
        Origin::Attachment,
    )
}

/// De onde veio o documento de uma janela nova.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// Arquivo do disco.
    File,
    /// Anexo (spec 36 R12): veio da internet.
    Attachment,
    /// "Juntar PDFs…" (R26): só na memória, ainda não salvo.
    Merged {
        /// Algum dos arquivos veio da internet.
        from_internet: bool,
        /// Algum dos arquivos pedia senha para abrir (spec 46 R20): o
        /// "Salvar como" sugere proteger a cópia.
        protected_sources: bool,
    },
}

/// Confere o cabeçalho, inicia o trabalhador, abre o PDF nele e cria a
/// janela. Falha em qualquer passo encerra o trabalhador.
fn start(
    app: &AppHandle,
    bytes: Vec<u8>,
    path: Option<PathBuf>,
    stamp: Option<Stamp>,
    attachment: Option<Arc<Vec<u8>>>,
    title: String,
    origin: Origin,
) -> CmdResult<()> {
    let head = &bytes[..bytes.len().min(1024)];
    if !head.windows(5).any(|w| w == b"%PDF-") {
        return Err("notPdf".into());
    }
    let label = format!("{PREFIX}{}", SEQ.fetch_add(1, Ordering::SeqCst) + 1);
    let worker = Worker::spawn(app, &label)?;
    let from_internet = matches!(
        origin,
        Origin::Attachment
            | Origin::Merged {
                from_internet: true,
                ..
            }
    );
    let merged = matches!(origin, Origin::Merged { .. });
    let protected_sources = matches!(
        origin,
        Origin::Merged {
            protected_sources: true,
            ..
        }
    );
    let mut locked_doc = false;
    let (pages, signed, form, protection) = match worker.call(Request::Open, bytes, REQUEST_TIMEOUT)
    {
        Ok((
            Response::Meta {
                pages,
                signed,
                form,
                protection,
            },
            _,
        )) => (Arc::new(pages), signed, form, protection),
        // Pede senha: a janela abre bloqueada e o trabalhador guarda os
        // bytes até a senha certa (spec 46 R1).
        Ok((Response::Error { code }, _)) if code == "encrypted" && !merged => {
            locked_doc = true;
            (Arc::new(Vec::new()), false, false, None)
        }
        Ok((Response::Error { code }, _)) => {
            worker.shutdown();
            return Err(open_error(&code));
        }
        Ok(_) => {
            worker.shutdown();
            return Err(open_error("protocol"));
        }
        Err(code) => return Err(open_error(code)),
    };
    // Anexo: bloquear (e "Esqueci o PIN") durante a abertura não pode
    // deixar o leitor aparecer depois com os bytes (R12).
    if (attachment.is_some() || merged) && locked(app) {
        worker.shutdown();
        return Err("locked".into());
    }
    let mut edit = EditState::new(stamp, &title);
    let mut shown = title.clone();
    if merged {
        // Documento novo: fechar sem salvar pergunta (R5).
        edit.saved = None;
        shown = format!("{title} •");
        edit.shown_title = shown.clone();
    }
    docs().get_or_insert_with(HashMap::new).insert(
        label.clone(),
        Entry {
            path,
            attachment,
            title: title.clone(),
            worker: worker.clone(),
            from_internet,
            doc: Doc {
                pages,
                signed,
                form,
                locked_doc,
                password: None,
                protection,
            },
            modified: merged,
            edit: Arc::new(Mutex::new(edit)),
            protected_sources,
        },
    );
    if let Err(e) = build_window(app, &label, &shown) {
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
        WindowEvent::CloseRequested { api, .. } => {
            // Fechar pela própria janela interrompe uma saída em andamento.
            crate::sheets::stop_quit();
            if is_modified(label) {
                api.prevent_close();
                let _ = app.emit_to(label, ASK_CLOSE, ());
            } else if path_of(label).is_some_and(|p| crate::cloud_work::unsent(app, &p)) {
                // Gravado aqui, mas não no Nextcloud (spec 51, R21).
                api.prevent_close();
                let _ = app.emit_to(label, crate::cloud_work::UNSENT_EVENT, ());
            }
        }
        WindowEvent::Destroyed => {
            // Fora do lock: encerrar o processo espera por ele.
            let entry = docs().as_mut().and_then(|m| m.remove(label));
            if let Some(entry) = entry {
                if let Some(path) = &entry.path {
                    crate::cloud_work::closed(app, path);
                }
                entry.worker.shutdown();
            }
            crate::sheets::continue_quit_if_quitting(app);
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

#[derive(Serialize, Clone)]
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
    /// Documento com assinatura digital (spec 37 R8).
    signed: bool,
    /// Documento com formulário: a interface oferece achatar (spec 37 R16).
    form: bool,
    /// Sem arquivo no disco (anexo): salvar pede "Salvar como" (spec 37 R7).
    attachment: bool,
    /// Estado da edição (spec 37).
    edit: EditOut,
    /// Pede a senha de abertura: sem páginas até `pdf_unlock` (spec 46 R1).
    locked: bool,
    /// Proteção do PDF cifrado: algoritmo, permissões e se foi liberado como
    /// dono (spec 46 R8, R9). Nunca a senha.
    protection: Option<Protection>,
    /// Resultado de "Juntar PDFs…" com algum arquivo que pedia senha: o
    /// diálogo de proteção avisa e sugere proteger (spec 46 R20).
    protected_sources: bool,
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
    let edit = edit_of(label)?;
    // O lock da edição pode estar com uma gravação: espera fora do runtime.
    let edit = {
        let label = label.to_string();
        // Páginas lidas depois do lock: as da mesma versão que `rev`.
        tauri::async_runtime::spawn_blocking(move || {
            let state = lock(&edit);
            edit_out(&state, &current_pages(&label))
        })
        .await
        .map_err(|e| format!("io:{e}"))?
    };
    let mut out = docs()
        .as_ref()
        .and_then(|m| m.get(label))
        .map(|e| MetaOut {
            title: e.title.clone(),
            path: e.path.as_ref().map(|p| p.display().to_string()),
            pages: e.doc.pages.iter().map(|&(w, h)| PageOut { w, h }).collect(),
            lang: match lang() {
                Lang::Pt => "pt",
                Lang::En => "en",
            },
            position: None,
            signed: e.doc.signed,
            form: e.doc.form,
            attachment: e.path.is_none(),
            edit: edit.clone(),
            locked: e.doc.locked_doc,
            protection: e.doc.protection.clone(),
            protected_sources: e.protected_sources,
        })
        .ok_or_else(|| "io:closed".to_string())?;
    // Fora do registro: lê o arquivo de posições (lock próprio).
    if let Some(path) = out.path.as_ref().map(PathBuf::from).filter(|_| !out.locked) {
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
        .map(|e| (e.path.clone(), e.doc.pages.len(), e.title.clone()))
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
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        // No disco antes da troca: uma queda de energia não deixa o
        // arquivo trocado vazio.
        file.sync_all()?;
        drop(file);
        // O arquivo substituído mantém as permissões (um PDF só do dono
        // não passa a ser legível por outros).
        #[cfg(unix)]
        if let Ok(old) = std::fs::metadata(dst) {
            std::fs::set_permissions(&tmp, old.permissions())?;
        }
        std::fs::rename(&tmp, dst)
    };
    let done = write();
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
    // O `/P` do PDF aberto só como usuário (spec 46 R8).
    if !allows(webview.label(), Perm::Print) {
        return Err("permPrint".into());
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

/// Anotações da página, do documento mostrado (spec 37 R11, R13).
#[tauri::command]
pub async fn pdf_annots(webview: Webview, page: usize) -> CmdResult<serde_json::Value> {
    let (worker, pages) = worker_of(&webview)?;
    check_page(&pages, page)?;
    ask(worker, Request::Annots { page }, RENDER_TIMEOUT).await
}

/// Campos de formulário da página, do documento mostrado (spec 37 R14).
#[tauri::command]
pub async fn pdf_fields(webview: Webview, page: usize) -> CmdResult<serde_json::Value> {
    let (worker, pages) = worker_of(&webview)?;
    check_page(&pages, page)?;
    ask(worker, Request::Fields { page }, RENDER_TIMEOUT).await
}

/// Trechos de texto da página para trocar ou cobrir (spec 37 R21, R22),
/// do documento mostrado.
#[tauri::command]
pub async fn pdf_text_runs(webview: Webview, page: usize) -> CmdResult<serde_json::Value> {
    let (worker, pages) = worker_of(&webview)?;
    check_page(&pages, page)?;
    ask(worker, Request::TextRuns { page }, RENDER_TIMEOUT).await
}

/// Autor padrão das anotações (spec 37 R12): `None` se ainda não foi
/// perguntado; vazio, sem autor.
#[tauri::command]
pub async fn pdf_author(app: AppHandle) -> CmdResult<Option<String>> {
    let state = app.state::<AppState>();
    let inner = state.lock();
    if inner.locked {
        return Err("locked".into());
    }
    Ok(inner.config.settings.annotation_author.clone())
}

/// Assinaturas guardadas (spec 37 R18). Cofre e disco fora do executor.
async fn signatures_job<T: Send + 'static>(
    app: AppHandle,
    job: impl FnOnce(&AppHandle) -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    if locked(&app) {
        return Err("locked".into());
    }
    tauri::async_runtime::spawn_blocking(move || job(&app))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn pdf_signatures(app: AppHandle) -> CmdResult<Vec<crate::pdf_signatures::Signature>> {
    signatures_job(app, crate::pdf_signatures::list).await
}

/// Guarda uma assinatura (`full` com 5; `badSignature`,
/// `signatureTooLarge`; `signaturesUnreadable` se a lista guardada não
/// abre); devolve a lista.
#[tauri::command]
pub async fn pdf_signature_save(
    app: AppHandle,
    mark: papeo_pdf::edit::Mark,
) -> CmdResult<Vec<crate::pdf_signatures::Signature>> {
    signatures_job(app, move |app| crate::pdf_signatures::add(app, mark)).await
}

#[tauri::command]
pub async fn pdf_signature_delete(
    app: AppHandle,
    id: Option<String>,
) -> CmdResult<Vec<crate::pdf_signatures::Signature>> {
    signatures_job(app, move |app| {
        crate::pdf_signatures::delete(app, id.as_deref())
    })
    .await
}

/// Guarda o autor padrão das anotações (a resposta da primeira pergunta).
#[tauri::command]
pub async fn pdf_set_author(app: AppHandle, name: String) -> CmdResult<String> {
    if locked(&app) {
        return Err("locked".into());
    }
    let clean = papeo_core::clean_author(&name);
    let saved = clean.clone();
    app.state::<AppState>().update(move |inner| {
        inner.config.settings.annotation_author = Some(saved);
        Ok(())
    })?;
    crate::state::publish(&app);
    Ok(clean)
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

/// Fecha a janela (e, com ela, o trabalhador). Com alterações não salvas e
/// sem `discard`, pergunta de novo em vez de fechar (spec 37 R5).
#[tauri::command]
pub async fn pdf_close(webview: Webview, discard: Option<bool>) -> CmdResult<()> {
    let app = webview.app_handle().clone();
    if !discard.unwrap_or(false) && is_modified(webview.label()) {
        let _ = app.emit_to(webview.label(), ASK_CLOSE, ());
        return Ok(());
    }
    // Gravação fora do Nextcloud: pergunta antes (spec 51, R21).
    if crate::cloud_work::label_unsent(&app, webview.label()) {
        let _ = app.emit_to(webview.label(), crate::cloud_work::UNSENT_EVENT, ());
        return Ok(());
    }
    if let Some(w) = app.get_webview_window(webview.label()) {
        w.destroy().map_err(|e| format!("io:{e}"))?;
    }
    Ok(())
}

// ------------------------------------------------------- senha (spec 46)

/// A janela permite `perm` pelo `/P` do PDF (sem proteção, tudo; bloqueada,
/// nada).
fn allows(label: &str, perm: Perm) -> bool {
    docs().as_ref().and_then(|m| m.get(label)).is_some_and(|e| {
        !e.doc.locked_doc && e.doc.protection.as_ref().is_none_or(|p| p.allows(perm))
    })
}

/// Senha guardada da janela (cópia, zerada ao soltar).
fn password_of(label: &str) -> Option<Password> {
    docs()
        .as_ref()
        .and_then(|m| m.get(label))
        .and_then(|e| e.doc.password.clone())
}

/// O que a abertura no trabalhador devolveu.
struct Opened {
    pages: Pages,
    signed: bool,
    form: bool,
    protection: Option<Protection>,
}

fn opened(reply: Result<Reply, &'static str>) -> CmdResult<Opened> {
    match reply {
        Ok((
            Response::Meta {
                pages,
                signed,
                form,
                protection,
            },
            _,
        )) => Ok(Opened {
            pages: Arc::new(pages),
            signed,
            form,
            protection,
        }),
        Ok((Response::Error { code }, _)) => Err(code),
        Ok(_) => Err("protocol".into()),
        Err(code) => Err(code.into()),
    }
}

/// Abre `bytes` num trabalhador e, com `password`, desbloqueia (de abertura
/// ou de dono; spec 46 R2).
fn reopen_in(worker: &Worker, bytes: Vec<u8>, password: Option<&Password>) -> CmdResult<Opened> {
    let first = opened(worker.call(Request::Open, bytes, REQUEST_TIMEOUT));
    match (first, password) {
        (Ok(o), None) => Ok(o),
        (Err(code), Some(_)) if code != "encrypted" => Err(code),
        (_, Some(password)) => opened(worker.call(
            Request::Unlock {
                password: password.clone(),
            },
            Vec::new(),
            REQUEST_TIMEOUT,
        )),
        (Err(code), None) => Err(code),
    }
}

/// Bytes do PDF de uma janela bloqueada, para refazer o trabalhador que
/// caiu antes da senha certa (R26): o arquivo do disco ou o anexo.
fn locked_source(label: &str) -> CmdResult<Vec<u8>> {
    let (path, attachment) = docs()
        .as_ref()
        .and_then(|m| m.get(label))
        .map(|e| (e.path.clone(), e.attachment.clone()))
        .ok_or_else(|| "io:closed".to_string())?;
    match (attachment, path) {
        (Some(bytes), _) => Ok(bytes.to_vec()),
        (None, Some(path)) => read_pdf(&path),
        (None, None) => Err("noSource".into()),
    }
}

/// Desbloqueia a janela: senha de abertura (`owner == false`, R1–R3) ou de
/// dono ("Desbloquear permissões…", R9). Uma tentativa por vez (o lock da
/// edição). Bloqueante.
fn unlock_window(app: &AppHandle, label: &str, password: Password, owner: bool) -> CmdResult<()> {
    if locked(app) {
        return Err("locked".into());
    }
    if password.is_empty() {
        return Err("wrongPassword".into());
    }
    let edit = edit_of(label)?;
    let state = lock(&edit);
    let (worker, locked_doc) = docs()
        .as_ref()
        .and_then(|m| m.get(label))
        .map(|e| (e.worker.clone(), e.doc.locked_doc))
        .ok_or_else(|| "io:closed".to_string())?;
    Doc::unlock_route(locked_doc, owner)?;
    let result = if locked_doc {
        // O trabalhador caiu numa tentativa anterior: outro, com os bytes do
        // disco ou do anexo (R26).
        let worker = if lock(&worker.failed).is_some() || worker.exited() {
            let fresh = Worker::spawn(app, label)?;
            let bytes = locked_source(label)?;
            match opened(fresh.call(Request::Open, bytes, REQUEST_TIMEOUT)) {
                Err(code) if code == "encrypted" => {}
                _ => {
                    fresh.shutdown();
                    return Err("crashed".into());
                }
            }
            let old = docs()
                .as_mut()
                .and_then(|m| m.get_mut(label))
                .map(|e| std::mem::replace(&mut e.worker, fresh.clone()));
            if let Some(old) = old {
                old.shutdown();
            }
            fresh
        } else {
            worker
        };
        opened(worker.call(
            Request::Unlock {
                password: password.clone(),
            },
            Vec::new(),
            REQUEST_TIMEOUT,
        ))
    } else {
        let worker = live_worker(app, label, &state)?;
        with_retry(app, label, &state, worker, |w| {
            opened(w.call(
                Request::Unlock {
                    password: password.clone(),
                },
                Vec::new(),
                EDIT_TIMEOUT,
            ))
        })
    };
    let o = result?;
    // Grava sempre, mesmo que o app tenha bloqueado durante a derivação: o
    // trabalhador já abriu (ou liberou como dono) e a entrada precisa dizer o
    // mesmo, senão a próxima senha cai no caminho errado. A janela está
    // escondida enquanto o app estiver bloqueado (R24), então nada aparece.
    let entry = docs()
        .as_mut()
        .and_then(|m| m.get_mut(label))
        .map(|e| e.doc.opened(o, Some(password)));
    entry.ok_or_else(|| "io:closed".to_string())
}

/// Senha de abertura da janela bloqueada (spec 46 R1–R3). Erros:
/// `wrongPassword`, `encryptedUnsupported`, `locked`, `crashed`.
#[tauri::command]
pub async fn pdf_unlock(webview: Webview, password: Password) -> CmdResult<()> {
    let app = webview.app_handle().clone();
    let label = webview.label().to_string();
    tauri::async_runtime::spawn_blocking(move || unlock_window(&app, &label, password, false))
        .await
        .map_err(|e| format!("io:{e}"))?
}

/// "Desbloquear permissões…" (R9): a senha de dono libera imprimir, copiar
/// e editar. Erros: `wrongPassword`, `notOwner` (é a de abertura), `locked`.
#[tauri::command]
pub async fn pdf_unlock_owner(webview: Webview, password: Password) -> CmdResult<()> {
    let app = webview.app_handle().clone();
    let label = webview.label().to_string();
    tauri::async_runtime::spawn_blocking(move || unlock_window(&app, &label, password, true))
        .await
        .map_err(|e| format!("io:{e}"))?
}

// ---------------------------------------------------------------- edição

/// Estado da edição para a interface.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EditOut {
    rev: u64,
    pages: Vec<PageOut>,
    can_undo: bool,
    can_redo: bool,
    modified: bool,
}

fn edit_out(state: &EditState, pages: &Pages) -> EditOut {
    EditOut {
        rev: state.rev,
        pages: pages.iter().map(|&(w, h)| PageOut { w, h }).collect(),
        can_undo: state.cursor > 0,
        can_redo: state.cursor < state.ops.len(),
        modified: state.modified(),
    }
}

fn edit_of(label: &str) -> CmdResult<Arc<Mutex<EditState>>> {
    docs()
        .as_ref()
        .and_then(|m| m.get(label))
        .map(|e| e.edit.clone())
        .ok_or_else(|| "io:closed".to_string())
}

fn current_pages(label: &str) -> Pages {
    lookup(label).map(|(_, p)| p).unwrap_or_default()
}

/// A janela tem alterações não salvas (pelo registro: não espera uma
/// gravação em andamento).
/// Arquivo aberto na janela (sem caminho: anexo).
pub(crate) fn path_of(label: &str) -> Option<PathBuf> {
    docs().as_ref()?.get(label)?.path.clone()
}

fn is_modified(label: &str) -> bool {
    docs()
        .as_ref()
        .and_then(|m| m.get(label))
        .is_some_and(|e| e.modified)
}

/// Janelas do leitor com alterações não salvas (sair e atualizar, R5).
pub(crate) fn modified_labels() -> Vec<String> {
    let mut out: Vec<String> = docs()
        .as_ref()
        .map(|m| {
            m.iter()
                .filter(|(_, e)| e.modified)
                .map(|(l, _)| l.clone())
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// "Modificado" no registro e título da janela com a marca (R5).
fn publish_title(app: &AppHandle, label: &str, state: &mut EditState) {
    let modified = state.modified();
    let Some(title) = docs().as_mut().and_then(|m| m.get_mut(label)).map(|e| {
        e.modified = modified;
        e.title.clone()
    }) else {
        return;
    };
    let shown = if state.modified() {
        format!("{title} •")
    } else {
        title
    };
    if shown != state.shown_title {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.set_title(&shown);
        }
        state.shown_title = shown;
    }
}

/// Trabalhador que responde: se o da janela caiu e há edição, sobe outro
/// com o PDF como foi aberto e as operações aplicadas (R28). Bloqueante.
fn live_worker(app: &AppHandle, label: &str, state: &EditState) -> CmdResult<Arc<Worker>> {
    let (worker, _) = lookup(label).ok_or_else(|| "io:closed".to_string())?;
    // Caiu fora de um pedido: marca a falha (a janela é avisada) para
    // refazer abaixo em vez de mandar a edição a um processo morto.
    if lock(&worker.failed).is_none() && worker.exited() {
        worker.fail("crashed");
    }
    let failed = *lock(&worker.failed);
    match failed {
        None => return Ok(worker),
        Some("closed") => return Err("io:closed".into()),
        Some(code) if state.base.is_none() => return Err(code.into()),
        Some(_) => {}
    }
    let base = state.base.clone().unwrap_or_default();
    let fresh = Worker::spawn(app, label)?;
    // Com a senha guardada: não pede de novo (spec 46 R2).
    if reopen_in(&fresh, base.to_vec(), password_of(label).as_ref()).is_err() {
        fresh.shutdown();
        return Err("crashed".into());
    }
    for (i, (source, password)) in state.sources.iter().enumerate() {
        if add_source(&fresh, source.to_vec(), password.clone()) != Ok(i) {
            fresh.shutdown();
            return Err("crashed".into());
        }
    }
    let pages = apply_ops(&fresh, state.applied())?;
    let replaced = match docs().as_mut().and_then(|m| m.get_mut(label)) {
        Some(e) => {
            e.doc.pages = pages;
            Some(std::mem::replace(&mut e.worker, fresh.clone()))
        }
        None => None,
    };
    match replaced {
        Some(old) => {
            old.shutdown();
            Ok(fresh)
        }
        None => {
            fresh.shutdown();
            Err("io:closed".into())
        }
    }
}

/// Faz o pedido; se o trabalhador cair no meio, refaz o trabalhador com o
/// original e as operações aplicadas e tenta uma vez mais (R28).
fn with_retry<T>(
    app: &AppHandle,
    label: &str,
    state: &EditState,
    worker: Arc<Worker>,
    call: impl Fn(&Worker) -> CmdResult<T>,
) -> CmdResult<T> {
    match call(&worker) {
        Err(code) if code == "crashed" && state.base.is_some() => {
            let fresh: Arc<Worker> = live_worker(app, label, state)?;
            call(&fresh)
        }
        other => other,
    }
}

/// Manda a lista ao trabalhador; devolve as páginas do documento editado.
fn apply_ops(worker: &Worker, ops: &[Op]) -> CmdResult<Pages> {
    let payload = serde_json::to_vec(ops).map_err(|_| "badEdit".to_string())?;
    match worker.call(Request::Edit, payload, EDIT_TIMEOUT) {
        Ok((Response::Meta { pages, .. }, _)) => Ok(Arc::new(pages)),
        Ok((Response::Error { code }, _)) => Err(code),
        Ok(_) => Err("protocol".into()),
        Err(code) => Err(code.into()),
    }
}

/// Guarda no trabalhador um PDF que `InsertPages` cita; devolve o índice.
fn add_source(worker: &Worker, bytes: Vec<u8>, password: Password) -> CmdResult<usize> {
    match worker.call(Request::AddSource { password }, bytes, REQUEST_TIMEOUT) {
        Ok((Response::Json, out)) => serde_json::from_slice::<pdf_worker::SourceOut>(&out)
            .map(|s| s.index)
            .map_err(|_| "protocol".to_string()),
        Ok((Response::Error { code }, _)) => Err(code),
        Ok(_) => Err("protocol".into()),
        Err(code) => Err(code.into()),
    }
}

/// Pedido cuja resposta é um arquivo (`Bytes`).
fn worker_file(worker: &Worker, request: Request) -> CmdResult<Vec<u8>> {
    match worker.call(request, Vec::new(), EDIT_TIMEOUT) {
        Ok((Response::Bytes, bytes)) => Ok(bytes),
        Ok((Response::Error { code }, _)) => Err(code),
        Ok(_) => Err("protocol".into()),
        Err(code) => Err(code.into()),
    }
}

/// Bytes do documento mostrado (o original antes de editar, o editado
/// depois), com a proteção do documento.
fn worker_bytes(worker: &Worker) -> CmdResult<Vec<u8>> {
    worker_bytes_as(worker, Protect::Keep)
}

/// [`worker_bytes`] com a proteção `protect` (spec 46 R15).
fn worker_bytes_as(worker: &Worker, protect: Protect) -> CmdResult<Vec<u8>> {
    match worker.call(Request::Bytes { protect }, Vec::new(), EDIT_TIMEOUT) {
        Ok((Response::Bytes, bytes)) => Ok(bytes),
        Ok((Response::Error { code }, _)) => Err(code),
        Ok(_) => Err("protocol".into()),
        Err(code) => Err(code.into()),
    }
}

/// O documento mostrado com o formulário achatado (R16), com a proteção
/// `protect` (spec 46 R15).
fn worker_flatten(worker: &Worker, protect: Protect) -> CmdResult<Vec<u8>> {
    match worker.call(Request::Flatten { protect }, Vec::new(), EDIT_TIMEOUT) {
        Ok((Response::Bytes, bytes)) => Ok(bytes),
        Ok((Response::Error { code }, _)) => Err(code),
        Ok(_) => Err("protocol".into()),
        Err(code) => Err(code.into()),
    }
}

/// O que um comando de edição faz com a lista.
enum Change {
    Push(Op),
    Undo,
    Redo,
}

/// Aplica a mudança na lista e no trabalhador. Bloqueante: chamar fora da
/// thread principal. Erro do trabalhador deixa a lista como estava.
fn change(app: &AppHandle, label: &str, change: Change) -> CmdResult<EditOut> {
    if locked(app) {
        return Err("locked".into());
    }
    let edit = edit_of(label)?;
    let mut state = lock(&edit);
    if docs()
        .as_ref()
        .and_then(|m| m.get(label))
        .is_some_and(|e| e.doc.locked_doc)
    {
        return Err("notOpen".into());
    }
    let worker = live_worker(app, label, &state)?;
    if state.base.is_none() {
        // Primeira edição: o original é o do anexo (já na memória) ou o que
        // o trabalhador ainda mostra.
        let attachment = docs()
            .as_ref()
            .and_then(|m| m.get(label))
            .and_then(|e| e.attachment.clone());
        state.base = Some(match attachment {
            Some(bytes) => bytes,
            None => Arc::new(worker_bytes(&worker)?),
        });
    }
    let mut next: Vec<Op> = state.applied().to_vec();
    match &change {
        Change::Push(op) => {
            if next.len() >= papeo_pdf::edit::MAX_OPS {
                return Err("badEdit".into());
            }
            next.push(op.clone());
        }
        Change::Undo => {
            if next.pop().is_none() {
                return Ok(edit_out(&state, &current_pages(label)));
            }
        }
        Change::Redo => match state.ops.get(state.cursor) {
            Some(op) => next.push(op.clone()),
            None => return Ok(edit_out(&state, &current_pages(label))),
        },
    }
    let pages = with_retry(app, label, &state, worker, |w| apply_ops(w, &next))?;
    match change {
        Change::Push(op) => state.push(op),
        Change::Undo => {
            state.undo();
        }
        Change::Redo => {
            state.redo();
        }
    }
    if let Some(e) = docs().as_mut().and_then(|m| m.get_mut(label)) {
        e.doc.pages = pages.clone();
    }
    publish_title(app, label, &mut state);
    Ok(edit_out(&state, &pages))
}

async fn run_change(webview: &Webview, c: Change) -> CmdResult<EditOut> {
    let app = webview.app_handle().clone();
    let label = webview.label().to_string();
    tauri::async_runtime::spawn_blocking(move || change(&app, &label, c))
        .await
        .map_err(|e| format!("io:{e}"))?
}

/// Uma alteração nova (spec 37 R9–R11, R20, R23); o que estava desfeito sai.
#[tauri::command]
pub async fn pdf_edit(webview: Webview, op: Op) -> CmdResult<EditOut> {
    run_change(&webview, Change::Push(op)).await
}

/// Desfaz a última alteração (R4).
#[tauri::command]
pub async fn pdf_undo(webview: Webview) -> CmdResult<EditOut> {
    run_change(&webview, Change::Undo).await
}

/// Refaz a alteração desfeita (R4).
#[tauri::command]
pub async fn pdf_redo(webview: Webview) -> CmdResult<EditOut> {
    run_change(&webview, Change::Redo).await
}

/// Destino do "Salvar como" no autoteste (no lugar do diálogo).
#[cfg(feature = "selftest")]
pub(crate) static SAVE_AS_TARGET: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Resultado de uma gravação: onde ficou e o estado da edição.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedOut {
    path: String,
    title: String,
    edit: EditOut,
}

/// Grava o documento editado em `dst` (temporário e troca) e passa a
/// editar esse arquivo; sem `dst`, no arquivo da própria janela (resolvido
/// já com o lock da edição, depois de um "Salvar como" na fila).
/// Bloqueante.
fn save_to(
    app: &AppHandle,
    label: &str,
    dst: Option<&Path>,
    check_disk: bool,
    protect: Protect,
) -> CmdResult<SavedOut> {
    let edit = edit_of(label)?;
    let mut state = lock(&edit);
    let own;
    let dst = match dst {
        Some(dst) => dst,
        None => {
            own = docs()
                .as_ref()
                .and_then(|m| m.get(label))
                .ok_or_else(|| "io:closed".to_string())?
                .path
                .clone()
                .ok_or_else(|| "needsSaveAs".to_string())?;
            own.as_path()
        }
    };
    if state.stale {
        let own = docs()
            .as_ref()
            .and_then(|m| m.get(label))
            .and_then(|e| e.path.clone());
        if own.is_some_and(|p| canonical(&p) == canonical(dst)) {
            return Err("staleReopen".into());
        }
    }
    if check_disk {
        if let Some(stamp) = state.stamp {
            if Stamp::of(dst) != Some(stamp) {
                return Err("changedOnDisk".into());
            }
        }
    }
    let worker = live_worker(app, label, &state)?;
    let bytes = with_retry(app, label, &state, worker, |w| {
        worker_bytes_as(w, protect.clone())
    })?;
    // O app pode ter bloqueado durante a montagem.
    if locked(app) {
        return Err("locked".into());
    }
    // A troca cria um arquivo novo: a marca de arquivo vindo da internet
    // (do anexo, ou que o arquivo do disco já tinha) é posta de novo.
    // A janela fechou ("Não salvar") enquanto montava: não grava.
    let (from_internet, current) = docs()
        .as_ref()
        .and_then(|m| m.get(label))
        .map(|e| (e.from_internet, e.doc.protection.clone()))
        .ok_or_else(|| "io:closed".to_string())?;
    let mark = from_internet || crate::mailbox::is_marked_downloaded(dst);
    write_file(&bytes, dst).map_err(|e| format!("io:{e}"))?;
    if mark {
        crate::mailbox::mark_downloaded(dst);
    }
    let before = docs()
        .as_ref()
        .and_then(|m| m.get(label))
        .and_then(|e| e.path.clone());
    let detached = crate::cloud_work::moved(app, before.as_deref(), dst);
    crate::cloud_work::saved(app, dst);
    let canon = canonical(dst);
    let title = title_of(dst);
    if let Some(e) = docs().as_mut().and_then(|m| m.get_mut(label)) {
        e.path = Some(canon.clone());
        e.attachment = None;
        e.title = title.clone();
    }
    if detached {
        crate::cloud_work::refresh_bars(app);
    }
    state.stamp = Stamp::of(dst);
    state.mark_saved();
    // Gravou da base desta janela: o arquivo e ela voltam a combinar.
    state.stale = false;
    // Proteção nova (ou nenhuma, num PDF que tinha): a janela passa a editar
    // o arquivo gravado, com ela (spec 46 R19); o histórico recomeça. Sem
    // mudança (inclusive "sem proteção" de um PDF sem proteção), o desfazer
    // e as fontes de "Inserir" continuam (spec 37).
    if protect.changes(current.as_ref()) {
        // O arquivo já foi gravado: falhar aqui não é "não salvou". A janela
        // segue no documento anterior; a interface pede para reabrir.
        if let Err(err) = restart_on(app, label, &mut state, bytes, &protect) {
            eprintln!("papeo: PDF salvo, mas não reabriu na janela ({err})");
            state.stale = true;
            state.shown_title.clear();
            publish_title(app, label, &mut state);
            return Err("savedReopen".into());
        }
    }
    // Título novo (Salvar como) ou sem a marca de modificado.
    state.shown_title.clear();
    publish_title(app, label, &mut state);
    crate::docs::touch(app, &canon);
    Ok(SavedOut {
        path: canon.display().to_string(),
        title,
        edit: edit_out(&state, &current_pages(label)),
    })
}

/// Depois de "Salvar como" com outra proteção (R19): um trabalhador novo
/// com o arquivo gravado e a senha nova, a lista vazia.
fn restart_on(
    app: &AppHandle,
    label: &str,
    state: &mut EditState,
    bytes: Vec<u8>,
    protect: &Protect,
) -> CmdResult<()> {
    let password = match protect {
        Protect::Keep | Protect::Upgrade => password_of(label),
        Protect::None => None,
        // A de dono, quando há, deixa a janela liberada.
        Protect::New { user, owner, .. } => {
            Some(if owner.is_empty() { user } else { owner }.clone())
        }
    };
    let fresh = Worker::spawn(app, label)?;
    let o = match reopen_in(&fresh, bytes, password.as_ref()) {
        Ok(o) => o,
        Err(code) => {
            fresh.shutdown();
            return Err(code);
        }
    };
    let old = docs().as_mut().and_then(|m| m.get_mut(label)).map(|e| {
        e.doc.opened(o, password);
        std::mem::replace(&mut e.worker, fresh.clone())
    });
    match old {
        Some(old) => old.shutdown(),
        None => {
            fresh.shutdown();
            return Err("io:closed".into());
        }
    }
    state.ops.clear();
    state.cursor = 0;
    state.saved = Some(0);
    state.base = None;
    state.sources.clear();
    state.pending_insert = None;
    state.rev += 1;
    Ok(())
}

/// Grava em `dst` uma cópia do documento mostrado com o formulário achatado
/// (R16). A janela continua no documento dela: a cópia não é o arquivo
/// editado. Bloqueante.
fn save_flat(app: &AppHandle, label: &str, dst: &Path, protect: Protect) -> CmdResult<SavedOut> {
    let edit = edit_of(label)?;
    let state = lock(&edit);
    let worker = live_worker(app, label, &state)?;
    let bytes = with_retry(app, label, &state, worker, |w| {
        worker_flatten(w, protect.clone())
    })?;
    if locked(app) {
        return Err("locked".into());
    }
    let (from_internet, title) = docs()
        .as_ref()
        .and_then(|m| m.get(label))
        .map(|e| (e.from_internet, e.title.clone()))
        .ok_or_else(|| "io:closed".to_string())?;
    let mark = from_internet || crate::mailbox::is_marked_downloaded(dst);
    write_file(&bytes, dst).map_err(|e| format!("io:{e}"))?;
    if mark {
        crate::mailbox::mark_downloaded(dst);
    }
    let canon = canonical(dst);
    crate::docs::touch(app, &canon);
    Ok(SavedOut {
        path: canon.display().to_string(),
        title,
        edit: edit_out(&state, &current_pages(label)),
    })
}

/// Salvar (Ctrl/⌘+S, R2): grava no próprio arquivo. Se o arquivo mudou no
/// disco desde que foi aberto ou salvo, recusa com `changedOnDisk`, a menos
/// que `force` (R6). Sem arquivo (anexo): erro `needsSaveAs` (R7).
#[tauri::command]
pub async fn pdf_save(webview: Webview, force: Option<bool>) -> CmdResult<SavedOut> {
    let app = webview.app_handle().clone();
    if locked(&app) {
        return Err("locked".into());
    }
    let label = webview.label().to_string();
    let force = force.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || save_to(&app, &label, None, !force, Protect::Keep))
        .await
        .map_err(|e| format!("io:{e}"))?
}

/// "Salvar como" (Ctrl/⌘+Shift+S, R2): diálogo do sistema; grava e passa a
/// editar o arquivo novo. De anexo (R7): pasta de downloads por padrão e
/// marca de arquivo vindo da internet. `None` se a pessoa cancelar. Com
/// `flatten` (R16), grava uma cópia com o formulário achatado e a janela
/// continua no documento dela. `protect`: a proteção da cópia (spec 46
/// R15–R18; sem ela, a do original).
#[tauri::command]
pub async fn pdf_save_as(
    webview: Webview,
    flatten: Option<bool>,
    protect: Option<Protect>,
) -> CmdResult<Option<SavedOut>> {
    let app = webview.app_handle().clone();
    if locked(&app) {
        return Err("locked".into());
    }
    let label = webview.label().to_string();
    let (path, title) = docs()
        .as_ref()
        .and_then(|m| m.get(&label))
        .map(|e| (e.path.clone(), e.title.clone()))
        .ok_or_else(|| "io:closed".to_string())?;
    let flatten = flatten.unwrap_or(false);
    let protect = protect.unwrap_or_default();
    // Cópia achatada: nome próprio sugerido (não o do arquivo da janela).
    let title = if flatten {
        let stem = Path::new(&title)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| title.clone());
        format!("{stem} (achatado).pdf")
    } else {
        title
    };
    let Some(dst) = pick_target(&app, &label, title, path.as_deref()).await? else {
        return Ok(None);
    };
    let canon = canonical(&dst);
    // A cópia achatada não pode ir para o arquivo da própria janela: a
    // janela continuaria no documento dela e o original se perderia.
    if flatten && path.as_ref().is_some_and(|p| canonical(p) == canon) {
        return Err("flattenOwnFile".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        if flatten {
            save_flat(&app, &label, &dst, protect)
        } else {
            save_to(&app, &label, Some(&dst), false, protect)
        }
    })
    .await
    .map_err(|e| format!("io:{e}"))?
    .map(Some)
}

/// Pasta sugerida: a do arquivo da janela ou a de downloads.
fn suggested_dir(app: &AppHandle, path: Option<&Path>) -> PathBuf {
    path.and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| crate::downloads::downloads_dir(app))
}

/// Diálogo "salvar" do sistema para um PDF da janela `label`, com `.pdf`
/// acrescentado (`exists` se o nome assim já existe) e recusa
/// (`openElsewhere`) quando outra janela mostra o destino. `None` se a
/// pessoa cancelar.
async fn pick_target(
    app: &AppHandle,
    label: &str,
    title: String,
    path: Option<&Path>,
) -> CmdResult<Option<PathBuf>> {
    let dir = suggested_dir(app, path);
    #[cfg(feature = "selftest")]
    let picked = {
        let _ = (&dir, &title);
        lock(&SAVE_AS_TARGET).take()
    };
    #[cfg(not(feature = "selftest"))]
    let picked = {
        use tauri_plugin_dialog::DialogExt;
        let app = app.clone();
        let label = label.to_string();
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
    // Outro leitor já mostra esse arquivo: gravar por cima o deixaria
    // desatualizado.
    let canon = canonical(&dst);
    let open_elsewhere = docs().as_ref().is_some_and(|m| {
        m.iter()
            .any(|(l, e)| *l != label && e.path.as_ref() == Some(&canon))
    });
    if open_elsewhere {
        return Err("openElsewhere".into());
    }
    Ok(Some(dst))
}

/// Teto da soma dos PDFs inseridos numa janela (o trabalhador guarda todos
/// além do documento e do montado).
const MAX_SOURCE_BYTES: usize = 256 << 20;

/// Arquivo escolhido no autoteste no lugar do diálogo de "Inserir de outro
/// PDF" e os de "Juntar PDFs…".
#[cfg(feature = "selftest")]
pub(crate) static PICK_TARGETS: Mutex<Option<Vec<PathBuf>>> = Mutex::new(None);

/// Diálogo "abrir" do sistema para um ou vários PDFs, com a janela `parent`
/// por cima.
async fn pick_pdfs(app: &AppHandle, parent: &str, many: bool) -> CmdResult<Vec<PathBuf>> {
    #[cfg(feature = "selftest")]
    {
        let _ = (app, parent, many);
        Ok(lock(&PICK_TARGETS).take().unwrap_or_default())
    }
    #[cfg(not(feature = "selftest"))]
    {
        use tauri_plugin_dialog::DialogExt;
        let app = app.clone();
        let parent = parent.to_string();
        tauri::async_runtime::spawn_blocking(move || {
            let mut dialog = app
                .dialog()
                .file()
                .add_filter(papeo_core::i18n::tr("Documento PDF"), &["pdf"]);
            if let Some(w) = app.get_webview_window(&parent) {
                dialog = dialog.set_parent(&w);
            }
            let paths: Vec<PathBuf> = if many {
                dialog
                    .blocking_pick_files()
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|p| p.into_path().ok())
                    .collect()
            } else {
                dialog
                    .blocking_pick_file()
                    .and_then(|p| p.into_path().ok())
                    .into_iter()
                    .collect()
            };
            paths
        })
        .await
        .map_err(|e| format!("io:{e}"))
    }
}

/// Lê um PDF escolhido pela pessoa (até `MAX_BYTES`).
fn read_pdf(path: &Path) -> CmdResult<Vec<u8>> {
    if !is_pdf_file(path) {
        return Err("notPdf".into());
    }
    let len = std::fs::metadata(path)
        .map_err(|e| format!("io:{e}"))?
        .len();
    if len > papeo_pdf::MAX_BYTES as u64 {
        return Err("pdfTooLarge".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("io:{e}"))?;
    if bytes.len() > papeo_pdf::MAX_BYTES {
        return Err("pdfTooLarge".into());
    }
    Ok(bytes)
}

/// "Inserir de outro PDF" (R25): diálogo do sistema; todas as páginas do
/// arquivo escolhido entram a partir da posição `at`. `None` se a pessoa
/// cancelar. Arquivo cifrado (spec 46 R20): erro `sourceEncrypted` (ou
/// `sourceWrongPassword`) e a chamada seguinte com `password` usa o mesmo
/// arquivo, sem o diálogo.
#[tauri::command]
pub async fn pdf_insert_from(
    webview: Webview,
    at: usize,
    password: Option<Password>,
) -> CmdResult<Option<EditOut>> {
    let app = webview.app_handle().clone();
    if locked(&app) {
        return Err("locked".into());
    }
    let label = webview.label().to_string();
    let path = match &password {
        Some(_) => {
            let edit = edit_of(&label)?;
            let pending = lock(&edit).pending_insert.clone();
            pending.ok_or_else(|| "noSource".to_string())?
        }
        None => match pick_pdfs(&app, &label, false).await?.into_iter().next() {
            Some(path) => path,
            None => return Ok(None),
        },
    };
    let password = password.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = read_pdf(&path)?;
        let edit = edit_of(&label)?;
        let index = {
            let mut state = lock(&edit);
            state.pending_insert = None;
            let total: usize = state.sources.iter().map(|s| s.0.len()).sum();
            if total + bytes.len() > MAX_SOURCE_BYTES {
                return Err("sourceTooLarge".to_string());
            }
            let worker = live_worker(&app, &label, &state)?;
            let copy = bytes.clone();
            let index = match with_retry(&app, &label, &state, worker, |w| {
                add_source(w, copy.clone(), password.clone())
            }) {
                Ok(index) => index,
                Err(code) if code == "encrypted" || code == "wrongPassword" => {
                    state.pending_insert = Some(path);
                    return Err(if code == "encrypted" {
                        "sourceEncrypted"
                    } else {
                        "sourceWrongPassword"
                    }
                    .to_string());
                }
                Err(code) => return Err(code),
            };
            if index != state.sources.len() {
                return Err("protocol".to_string());
            }
            state.sources.push((Arc::new(bytes), password));
            index
        };
        change(
            &app,
            &label,
            Change::Push(Op::InsertPages { at, source: index }),
        )
        .map(Some)
    })
    .await
    .map_err(|e| format!("io:{e}"))?
}

/// "Extrair páginas" (R25): as páginas (posições do documento mostrado) num
/// PDF novo, pelo diálogo do sistema. A janela continua no documento dela.
/// Devolve o caminho gravado; `None` se a pessoa cancelar.
#[tauri::command]
pub async fn pdf_extract(
    webview: Webview,
    pages: Vec<usize>,
    protect: Option<Protect>,
) -> CmdResult<Option<String>> {
    let protect = protect.unwrap_or_default();
    let app = webview.app_handle().clone();
    if locked(&app) {
        return Err("locked".into());
    }
    let label = webview.label().to_string();
    check_pages(&current_pages(&label), &pages)?;
    let (path, title) = docs()
        .as_ref()
        .and_then(|m| m.get(&label))
        .map(|e| (e.path.clone(), e.title.clone()))
        .ok_or_else(|| "io:closed".to_string())?;
    let stem = Path::new(&title)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| title.clone());
    let suggested = format!("{stem} ({}).pdf", papeo_core::i18n::tr("páginas"));
    let Some(dst) = pick_target(&app, &label, suggested, path.as_deref()).await? else {
        return Ok(None);
    };
    // Por cima do arquivo da própria janela, as outras páginas se perderiam
    // (a janela continua no documento dela).
    if path
        .as_ref()
        .is_some_and(|p| canonical(p) == canonical(&dst))
    {
        return Err("extractOwnFile".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let edit = edit_of(&label)?;
        let state = lock(&edit);
        let worker = live_worker(&app, &label, &state)?;
        let bytes = with_retry(&app, &label, &state, worker, |w| {
            worker_file(
                w,
                Request::Extract {
                    pages: pages.clone(),
                    protect: protect.clone(),
                },
            )
        })?;
        if locked(&app) {
            return Err("locked".into());
        }
        let from_internet = docs()
            .as_ref()
            .and_then(|m| m.get(&label))
            .map(|e| e.from_internet)
            .ok_or_else(|| "io:closed".to_string())?;
        let mark = from_internet || crate::mailbox::is_marked_downloaded(&dst);
        write_file(&bytes, &dst).map_err(|e| format!("io:{e}"))?;
        if mark {
            crate::mailbox::mark_downloaded(&dst);
        }
        let canon = canonical(&dst);
        crate::docs::touch(&app, &canon);
        Ok(Some(canon.display().to_string()))
    })
    .await
    .map_err(|e| format!("io:{e}"))?
}

/// Páginas pedidas pela janela: alguma, todas no documento.
fn check_pages(pages: &Pages, list: &[usize]) -> CmdResult<()> {
    if list.is_empty() || list.len() > papeo_pdf::edit::MAX_PAGES {
        return Err("badEdit".into());
    }
    match list.iter().find(|&&p| p >= pages.len()) {
        Some(_) => Err("pageOutOfRange".into()),
        None => Ok(()),
    }
}

/// "Juntar PDFs…" à espera da senha de um dos arquivos (spec 46 R20).
struct MergeJob {
    paths: Vec<PathBuf>,
    /// Senha de cada arquivo (vazia: sem senha), só na memória.
    passwords: Vec<Password>,
    /// O arquivo que pediu a senha.
    asking: usize,
    /// Geração de `MERGE` em que o pedido começou.
    epoch: u64,
}

/// "Juntar PDFs…" à espera de senha. A geração muda a cada pedido novo,
/// cancelamento e bloqueio do app: um `merge_job` que termina depois disso
/// não guarda as senhas de volta.
struct MergeSlot {
    epoch: u64,
    job: Option<MergeJob>,
}

static MERGE: Mutex<MergeSlot> = Mutex::new(MergeSlot {
    epoch: 0,
    job: None,
});

/// Esquece o pedido à espera e abre uma geração nova (devolvida).
fn merge_reset() -> u64 {
    let mut slot = lock(&MERGE);
    slot.epoch += 1;
    let old = slot.job.take();
    let epoch = slot.epoch;
    drop(slot);
    drop(old);
    epoch
}

/// Guarda o pedido à espera da senha, se a geração dele ainda vale.
fn merge_park(job: MergeJob) {
    let mut slot = lock(&MERGE);
    if slot.epoch == job.epoch {
        slot.job = Some(job);
    }
}

/// Janela principal e tela Documentos: "Juntar PDFs…" (R26). A pessoa
/// escolhe os arquivos no diálogo do sistema; o resultado abre numa janela
/// nova, ainda sem arquivo, para ordenar as páginas nas miniaturas e
/// salvar. Nada acontece se ela cancelar. Arquivo cifrado (spec 46 R20):
/// erro `mergePassword:<nome>` (ou `mergeWrongPassword:<nome>`), e a
/// chamada seguinte com `password` continua com os mesmos arquivos;
/// `cancel` desiste e apaga as senhas dadas.
#[tauri::command]
pub async fn pdf_merge(
    app: AppHandle,
    password: Option<Password>,
    cancel: Option<bool>,
) -> CmdResult<()> {
    if cancel.unwrap_or(false) {
        merge_reset();
        return Ok(());
    }
    if locked(&app) {
        return Err("locked".into());
    }
    let job = match password {
        Some(password) => {
            // Sem pedido à espera (cancelado, bloqueio do app, outro
            // "Juntar"): a pessoa escolhe os arquivos de novo.
            let job = lock(&MERGE).job.take();
            let mut job = job.ok_or_else(|| "mergeExpired".to_string())?;
            if let Some(slot) = job.passwords.get_mut(job.asking) {
                *slot = password;
            }
            job
        }
        None => {
            let epoch = merge_reset();
            let paths = pick_pdfs(&app, crate::state::MAIN_WINDOW, true).await?;
            if paths.is_empty() {
                return Ok(());
            }
            if paths.len() < 2 {
                return Err("mergeFew".into());
            }
            if paths.len() > pdf_worker::MAX_SOURCES {
                return Err("mergeMany".into());
            }
            MergeJob {
                passwords: vec![Password::default(); paths.len()],
                paths,
                asking: 0,
                epoch,
            }
        }
    };
    tauri::async_runtime::spawn_blocking(move || merge_job(&app, job))
        .await
        .map_err(|e| format!("io:{e}"))?
}

/// Junta os arquivos num trabalhador próprio e abre o resultado (o
/// autoteste). Bloqueante.
#[cfg(feature = "selftest")]
pub(crate) fn merge_files(app: &AppHandle, paths: &[PathBuf]) -> CmdResult<()> {
    merge_job(
        app,
        MergeJob {
            paths: paths.to_vec(),
            passwords: vec![Password::default(); paths.len()],
            asking: 0,
            epoch: merge_reset(),
        },
    )
}

fn merge_job(app: &AppHandle, mut job: MergeJob) -> CmdResult<()> {
    let mut total = 0usize;
    let mut from_internet = false;
    let mut files = Vec::with_capacity(job.paths.len());
    for path in &job.paths {
        let bytes = read_pdf(path)?;
        total += bytes.len();
        if total > papeo_pdf::MAX_BYTES {
            return Err("pdfTooLarge".into());
        }
        from_internet |= crate::mailbox::is_marked_downloaded(path);
        files.push(bytes);
    }
    let label = format!("{PREFIX}merge-{}", SEQ.fetch_add(1, Ordering::SeqCst) + 1);
    let worker = Worker::spawn(app, &label)?;
    let mut asking = None;
    let result = (|| {
        for (i, bytes) in files.into_iter().enumerate() {
            let password = job.passwords.get(i).cloned().unwrap_or_default();
            match add_source(&worker, bytes, password) {
                Ok(index) if index == i => {}
                Ok(_) => return Err("protocol".to_string()),
                Err(code) if code == "encrypted" || code == "wrongPassword" => {
                    asking = Some(i);
                    let name = title_of(&job.paths[i]);
                    return Err(if code == "encrypted" {
                        format!("mergePassword:{name}")
                    } else {
                        format!("mergeWrongPassword:{name}")
                    });
                }
                Err(code) => return Err(open_error(&code)),
            }
        }
        worker_file(&worker, Request::Merge)
    })();
    worker.shutdown();
    let protected_sources = job.passwords.iter().any(|p| !p.is_empty());
    if let Some(i) = asking {
        // Espera a senha desse arquivo; as outras dadas ficam (R20), a não
        // ser que o pedido tenha sido cancelado ou o app bloqueado enquanto
        // juntava.
        job.asking = i;
        merge_park(job);
    } else {
        drop(job);
    }
    let bytes = result?;
    let title = format!("{}.pdf", papeo_core::i18n::tr("PDFs juntados"));
    start(
        app,
        bytes.clone(),
        None,
        None,
        Some(Arc::new(bytes)),
        title,
        Origin::Merged {
            from_internet,
            protected_sources,
        },
    )
}

/// A pessoa respondeu "Cancelar" à pergunta (ou o salvar não foi até o
/// fim): a saída do app em andamento para (R5).
#[tauri::command]
pub async fn pdf_cancel_close() -> CmdResult<()> {
    crate::sheets::stop_quit();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use papeo_pdf::edit::{Rect, Rgb};

    fn cover(page: usize) -> Op {
        Op::Cover {
            page,
            rect: Rect {
                x: 0.0,
                y: 0.0,
                w: 10.0,
                h: 10.0,
            },
            color: Rgb {
                r: 1.0,
                g: 1.0,
                b: 1.0,
            },
        }
    }

    #[test]
    fn edit_state_undo_redo_and_modified() {
        let mut s = EditState::new(None, "a.pdf");
        assert!(!s.modified());
        assert!(!s.undo() && !s.redo());
        s.push(cover(0));
        s.push(cover(1));
        assert!(s.modified());
        assert_eq!(s.applied().len(), 2);
        assert!(s.undo() && s.undo());
        // Desfazer tudo volta ao arquivo como foi aberto.
        assert!(!s.modified());
        assert!(!s.undo());
        assert!(s.redo());
        assert_eq!(s.applied(), &[cover(0)]);
        assert!(s.modified());
        // Uma operação nova descarta o que estava desfeito.
        s.push(cover(5));
        assert_eq!(s.applied(), &[cover(0), cover(5)]);
        assert!(!s.redo());
        assert_eq!(s.rev, 6);
    }

    #[test]
    fn edit_state_saved_point_survives_undo_until_a_new_branch() {
        let mut s = EditState::new(None, "a.pdf");
        s.push(cover(0));
        s.push(cover(1));
        s.mark_saved();
        assert!(!s.modified());
        assert!(s.undo());
        assert!(s.modified());
        assert!(s.redo());
        // Refazer volta ao ponto salvo.
        assert!(!s.modified());
        assert!(s.undo());
        // Outra coisa depois de desfazer: o ponto salvo deixa de existir.
        s.push(cover(2));
        assert_eq!(s.saved, None);
        assert!(s.modified());
        assert!(s.undo());
        assert!(s.modified());
        // Salvar abaixo do fim mantém o refazer, e o ponto salvo vale.
        s.mark_saved();
        assert!(!s.modified());
        assert!(s.redo());
        assert!(s.modified());
        assert!(s.undo());
        s.push(cover(3));
        assert!(s.modified());
    }

    /// Bloquear o app durante a senha de abertura (revisão do PR #18, M1):
    /// a entrada passa a dizer o que o trabalhador já fez, e a senha
    /// seguinte não cai no caminho de dono.
    #[test]
    fn unlocking_records_the_document_even_when_the_app_locked_meanwhile() {
        let mut doc = Doc {
            pages: Arc::new(Vec::new()),
            signed: false,
            form: false,
            locked_doc: true,
            password: None,
            protection: None,
        };
        assert_eq!(Doc::unlock_route(doc.locked_doc, false), Ok(()));
        assert_eq!(
            Doc::unlock_route(doc.locked_doc, true),
            Err("locked".to_string())
        );
        doc.opened(
            Opened {
                pages: Arc::new(vec![(612.0, 792.0); 2]),
                signed: true,
                form: false,
                protection: None,
            },
            Some(Password::from("abrir")),
        );
        assert!(!doc.locked_doc);
        assert_eq!(doc.pages.len(), 2);
        assert!(doc.signed);
        assert_eq!(doc.password.as_ref().map(Password::as_str), Some("abrir"));
        // Desbloqueado: a de abertura já não vale, a de dono sim.
        assert_eq!(
            Doc::unlock_route(doc.locked_doc, false),
            Err("notLocked".to_string())
        );
        assert_eq!(Doc::unlock_route(doc.locked_doc, true), Ok(()));
    }

    /// Bloqueio ou cancelamento durante um "Juntar" em andamento (revisão do
    /// PR #18, B4): o trabalho que termina depois não guarda as senhas.
    #[test]
    fn merge_job_of_an_old_generation_is_not_parked() {
        let job = |epoch| MergeJob {
            paths: vec![PathBuf::from("a.pdf"), PathBuf::from("b.pdf")],
            passwords: vec![Password::from("abrir"), Password::default()],
            asking: 1,
            epoch,
        };
        let epoch = merge_reset();
        merge_park(job(epoch));
        assert!(lock(&MERGE).job.is_some());
        // O pedido em andamento saiu da fila; o app bloqueou.
        let running = lock(&MERGE).job.take().unwrap();
        merge_reset();
        merge_park(running);
        assert!(lock(&MERGE).job.is_none());
    }

    #[test]
    fn stamp_changes_with_the_file() {
        let dir = std::env::temp_dir().join(format!("papeo-stamp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.pdf");
        std::fs::write(&file, b"um").unwrap();
        let first = Stamp::of(&file).unwrap();
        assert_eq!(Stamp::of(&file), Some(first));
        std::fs::write(&file, b"outro tamanho").unwrap();
        assert_ne!(Stamp::of(&file), Some(first));
        assert_eq!(Stamp::of(&dir.join("nao-existe.pdf")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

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
