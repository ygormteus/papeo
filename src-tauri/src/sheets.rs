//! Planilhas (spec 35, etapa 5): uma janela `sheet-<n>` por documento.
//!
//! O `Workbook` usa `Rc` e não passa entre threads: cada documento vive numa
//! thread própria, que executa em ordem as tarefas mandadas pelos comandos.
//! O registro `rótulo → canal` tem lock próprio, nunca segurado junto do
//! `AppState::lock()` nem durante chamadas de janela. Fechar a janela solta
//! o canal e a thread termina com o documento (R20).

use crate::state::{AppState, MAIN_WINDOW};
use papeo_core::i18n::{tr, trf};
use papeo_office::{
    blank_xlsx, csv_to_xlsx, offset_formula, parse_input, Blocked, CellValue, Error, FormatChange,
    HAlign, Input, Locale, SpillWhy, StructureWarning, VAlign, Workbook, MAX_CSV_BYTES,
    MAX_UNCOMPRESSED,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Mutex, MutexGuard};
use tauri::{
    AppHandle, DragDropEvent, Emitter, Manager, Webview, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_dialog::DialogExt;

/// Rótulo das janelas (e das webviews, capability `sheets`).
pub const PREFIX: &str = "sheet-";
/// Pede à interface a pergunta Salvar/Descartar/Cancelar (R15).
const ASK_CLOSE: &str = "sheet-ask-close";
/// Erro fora de um comando (abrir por arrastar): código para `sheetError`.
pub(crate) const SHEET_ERROR: &str = "sheet-error";
const MAX_ROW: u32 = 1_048_576;
const MAX_COL: u32 = 16_384;
/// Copiar/colar e limpar: no máximo 1 milhão de células por vez.
const MAX_CLIP_CELLS: u64 = 1_000_000;
/// Desfazer: ações guardadas por documento.
const MAX_HISTORY: usize = 1000;
/// Desfazer: nova base a cada tantas ações (limita o refazer na
/// reconstrução e permite cortar o histórico sem gravar).
const CHECKPOINT_EVERY: usize = 200;

type Job = Box<dyn FnOnce(&mut Session) + Send>;
type CmdResult<T> = Result<T, String>;
/// Conteúdo anterior de células: (aba, linha, coluna, entrada).
type Cells = Vec<(usize, u32, u32, Input)>;

struct Entry {
    tx: mpsc::Sender<Job>,
    modified: bool,
    path: Option<PathBuf>,
    /// Veio de um anexo (R2): "Esqueci o PIN" fecha a janela.
    attachment: bool,
    /// Última vez que o fechar pediu a pergunta à interface.
    asked: Option<std::time::Instant>,
}

static DOCS: Mutex<Option<HashMap<String, Entry>>> = Mutex::new(None);
static SEQ: AtomicU64 = AtomicU64::new(0);
/// Janelas escondidas pelo bloqueio (R23).
static HIDDEN: AtomicBool = AtomicBool::new(false);
/// Saída do app em andamento: pergunta nas planilhas uma por vez (R15).
static QUITTING: AtomicBool = AtomicBool::new(false);

fn docs() -> MutexGuard<'static, Option<HashMap<String, Entry>>> {
    DOCS.lock().unwrap_or_else(|e| e.into_inner())
}

fn docs_snapshot() -> Vec<(String, bool)> {
    let mut v: Vec<(String, bool)> = docs()
        .as_ref()
        .map(|m| m.iter().map(|(l, e)| (l.clone(), e.modified)).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Janelas de planilha abertas (tema, proteção de tela, bloqueio).
pub fn windows(app: &AppHandle) -> Vec<WebviewWindow> {
    docs_snapshot()
        .iter()
        .filter_map(|(l, _)| app.get_webview_window(l))
        .collect()
}

fn locked(app: &AppHandle) -> bool {
    app.state::<AppState>().lock().locked
}

fn locale() -> Locale {
    match papeo_core::i18n::lang() {
        papeo_core::i18n::Lang::Pt => Locale::PtBr,
        papeo_core::i18n::Lang::En => Locale::En,
    }
}

/// Código do erro para a interface (`sheetError` traduz).
fn code(e: &Error) -> String {
    match e {
        Error::NotXlsx => "notXlsx".into(),
        Error::Encrypted => "encrypted".into(),
        Error::TooLarge => "tooLarge".into(),
        Error::Corrupt(_) => "corrupt".into(),
        Error::NoSheet | Error::OutOfRange => "outOfRange".into(),
        Error::TooLong => "tooLong".into(),
        Error::EmptyFormula => "badFormula:1".into(),
        Error::BadFormula { pos } => format!("badFormula:{pos}"),
        Error::Blocked(b) => match b {
            Blocked::ArrayFormula => "blocked.array",
            Blocked::Table => "blocked.table",
            Blocked::DataAtEdge => "blocked.edge",
            Blocked::Merge => "blocked.merge",
            Blocked::LastSheet => "blocked.lastSheet",
            Blocked::Spill => "blocked.spill",
        }
        .into(),
        Error::BadSheetName => "badName".into(),
        Error::SheetNameTaken => "nameTaken".into(),
        other => format!("io:{other}"),
    }
}

// ---------------------------------------------------------------- ações

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum StructOp {
    InsertRows,
    DeleteRows,
    InsertCols,
    DeleteCols,
}

/// Uma célula colada, já resolvida (fórmula deslocada, formato pronto).
#[derive(Clone, Debug)]
struct Put {
    r: u32,
    c: u32,
    input: Input,
    format: Option<FormatChange>,
}

/// Ação da sessão, refeita igual ao reconstruir o documento (desfazer).
#[derive(Clone, Debug)]
enum Act {
    Puts(usize, Vec<Put>),
    Format(usize, (u32, u32, u32, u32), FormatChange),
    Struct(usize, StructOp, u32, u32),
    ColWidth(usize, u32, u32, Option<f64>),
    RowHeight(usize, u32, Option<f64>),
    Freeze(usize, Option<(u32, u32)>),
    Merge(usize, (u32, u32, u32, u32)),
    Unmerge(usize, (u32, u32, u32, u32)),
    AddTab(String),
    RenameTab(usize, String),
    MoveTab(usize, usize),
    DeleteTab(usize),
}

fn apply(wb: &mut Workbook, act: &Act) -> Result<(), Error> {
    match act {
        Act::Puts(sheet, puts) => {
            for p in puts {
                wb.set(*sheet, p.r, p.c, p.input.clone())?;
                if let Some(f) = &p.format {
                    wb.set_format(*sheet, p.r..=p.r, p.c..=p.c, f)?;
                }
            }
            Ok(())
        }
        Act::Format(sheet, (r1, c1, r2, c2), change) => {
            wb.set_format(*sheet, *r1..=*r2, *c1..=*c2, change)
        }
        Act::Struct(sheet, op, at, n) => match op {
            StructOp::InsertRows => wb.insert_rows(*sheet, *at, *n),
            StructOp::DeleteRows => wb.delete_rows(*sheet, *at, *n),
            StructOp::InsertCols => wb.insert_cols(*sheet, *at, *n),
            StructOp::DeleteCols => wb.delete_cols(*sheet, *at, *n),
        },
        Act::ColWidth(sheet, c1, c2, w) => wb.set_col_width(*sheet, *c1, *c2, *w),
        Act::RowHeight(sheet, r, h) => wb.set_row_height(*sheet, *r, *h),
        Act::Freeze(sheet, f) => wb.set_freeze(*sheet, *f),
        Act::Merge(sheet, a) => wb.merge(*sheet, *a),
        Act::Unmerge(sheet, a) => wb.unmerge(*sheet, *a),
        Act::AddTab(name) => wb.add_sheet(name).map(|_| ()),
        Act::RenameTab(sheet, name) => wb.rename_sheet(*sheet, name),
        Act::MoveTab(from, to) => wb.move_sheet(*from, *to),
        Act::DeleteTab(sheet) => wb.delete_sheet(*sheet),
    }
}

// --------------------------------------------------------------- sessão

/// Documento e histórico (sem nada do app: testável).
struct Doc {
    wb: Workbook,
    loc: Locale,
    /// Ações feitas; `cursor` delas valem (o resto é para refazer).
    history: Vec<Act>,
    /// Desfazer rápido: o conteúdo anterior das células (`None`: reconstruir).
    undo: Vec<Option<Cells>>,
    cursor: usize,
    /// Posição do cursor na última gravação (`None`: estado gravado perdido).
    saved_at: Option<usize>,
    /// Bases para reconstruir: a do início e a da última gravação.
    bases: Vec<(usize, Vec<u8>)>,
}

struct Session {
    app: AppHandle,
    label: String,
    /// Veio de um anexo: a cópia gravada é marcada como vinda da internet
    /// (spec 06 R2).
    internet: bool,
    path: Option<PathBuf>,
    title: String,
    shown_title: String,
    /// `.csv` que espera a pessoa confirmar a perda (R26): o próximo salvar
    /// com `csv_ok` grava nele.
    csv_pending: Option<PathBuf>,
    /// `.csv` já confirmado nesta janela: gravar nele de novo não pergunta.
    /// (e a aba gravada: outra aba pergunta de novo).
    csv_confirmed: Option<(PathBuf, usize)>,
    /// Data de modificação do arquivo ao abrir ou na última gravação:
    /// mudou no disco, salvar pergunta antes de sobrescrever.
    mtime: Option<std::time::SystemTime>,
    doc: Doc,
}

impl std::ops::Deref for Session {
    type Target = Doc;
    fn deref(&self) -> &Doc {
        &self.doc
    }
}

impl std::ops::DerefMut for Session {
    fn deref_mut(&mut self) -> &mut Doc {
        &mut self.doc
    }
}

fn open_workbook(bytes: Vec<u8>, loc: Locale) -> Result<Workbook, Error> {
    let mut wb = Workbook::open(bytes)?;
    wb.set_locale(loc);
    let offset = chrono::Local::now().offset().local_minus_utc() / 60;
    wb.set_utc_offset_minutes(offset);
    Ok(wb)
}

impl Doc {
    fn new(wb: Workbook, loc: Locale, bytes: Vec<u8>) -> Doc {
        Doc {
            wb,
            loc,
            history: Vec::new(),
            undo: Vec::new(),
            cursor: 0,
            saved_at: Some(0),
            bases: vec![(0, bytes)],
        }
    }

    fn modified(&self) -> bool {
        self.saved_at != Some(self.cursor)
    }

    fn sync_locale(&mut self) {
        let loc = locale();
        if loc != self.loc {
            self.loc = loc;
            self.wb.set_locale(loc);
        }
    }

    fn sheet(&self, sheet: usize) -> CmdResult<usize> {
        if sheet < self.wb.sheet_count() {
            Ok(sheet)
        } else {
            Err("outOfRange".into())
        }
    }

    /// Ação nova: descarta o que havia para refazer e aplica.
    fn act(&mut self, act: Act, undo: Option<Cells>) -> CmdResult<()> {
        self.history.truncate(self.cursor);
        self.undo.truncate(self.cursor);
        let cursor = self.cursor;
        self.bases.retain(|(p, _)| *p <= cursor);
        if self.saved_at.is_some_and(|s| s > cursor) {
            self.saved_at = None;
        }
        if let Err(e) = apply(&mut self.wb, &act) {
            // Várias células: uma falha no meio volta ao estado de antes.
            if matches!(act, Act::Puts(_, ref p) if p.len() > 1) {
                let _ = self.rebuild(cursor);
            }
            return Err(code(&e));
        }
        self.history.push(act);
        self.undo.push(undo);
        self.cursor += 1;
        let last = self.bases.last().map_or(0, |b| b.0);
        if self.cursor - last >= CHECKPOINT_EVERY {
            // O `save` do crate só monta o pacote: nada vai para o disco.
            if let Ok(bytes) = self.wb.save() {
                self.checkpoint(bytes);
            }
        }
        // Histórico longo: o que vem antes da segunda base sai, e ela passa
        // a ser a inicial (desfazer vai até ela).
        while self.history.len() > MAX_HISTORY && self.bases.len() > 1 {
            let p = self.bases[1].0;
            self.history.drain(..p);
            self.undo.drain(..p);
            self.bases.remove(0);
            for b in &mut self.bases {
                b.0 -= p;
            }
            self.cursor -= p;
            self.saved_at = self.saved_at.and_then(|s| s.checked_sub(p));
        }
        Ok(())
    }

    /// Reabre a base mais próxima e refaz as ações até `upto`.
    fn rebuild(&mut self, upto: usize) -> CmdResult<()> {
        let (pos, bytes) = self
            .bases
            .iter()
            .rev()
            .find(|(p, _)| *p <= upto)
            .cloned()
            .ok_or_else(|| "io:no base".to_string())?;
        let mut wb = open_workbook(bytes, self.loc).map_err(|e| code(&e))?;
        for act in &self.history[pos..upto] {
            apply(&mut wb, act).map_err(|e| code(&e))?;
        }
        self.wb = wb;
        Ok(())
    }

    fn undo(&mut self) -> CmdResult<bool> {
        if self.cursor == 0 {
            return Ok(false);
        }
        let k = self.cursor - 1;
        match self.undo[k].clone() {
            Some(cells) => {
                for (sheet, r, c, input) in cells.into_iter().rev() {
                    self.wb.set(sheet, r, c, input).map_err(|e| code(&e))?;
                }
            }
            None => self.rebuild(k)?,
        }
        self.cursor = k;
        Ok(true)
    }

    fn redo(&mut self) -> CmdResult<bool> {
        if self.cursor >= self.history.len() {
            return Ok(false);
        }
        let act = self.history[self.cursor].clone();
        apply(&mut self.wb, &act).map_err(|e| code(&e))?;
        self.cursor += 1;
        Ok(true)
    }

    /// Conteúdo atual das células, para o desfazer rápido.
    fn previous(&self, sheet: usize, cells: &[(u32, u32)]) -> Option<Cells> {
        cells
            .iter()
            .map(|&(r, c)| {
                // Célula derramada volta vazia: a origem restaurada derrama
                // de novo (spec 45, R12).
                let input = match self.wb.spill_origin(sheet, r, c) {
                    Some(_) => Some(Input::Clear),
                    None => self.wb.input_of(sheet, r, c),
                };
                input.map(|i| (sheet, r, c, i))
            })
            .collect()
    }

    fn puts(&mut self, sheet: usize, puts: Vec<Put>) -> CmdResult<()> {
        let undo = if puts.iter().all(|p| p.format.is_none()) {
            let cells: Vec<(u32, u32)> = puts.iter().map(|p| (p.r, p.c)).collect();
            self.previous(sheet, &cells)
        } else {
            None
        };
        self.act(Act::Puts(sheet, puts), undo)
    }

    /// Texto digitado → célula; data ou porcentagem numa célula em "Geral"
    /// ganha o formato (como o Excel).
    fn typed(&self, sheet: usize, r: u32, c: u32, text: &str) -> CmdResult<Put> {
        let typed = parse_input(text, self.loc, self.wb.date1904()).map_err(|e| code(&e))?;
        let general = self.wb.cell(sheet, r, c).is_none_or(|v| {
            let st = self.wb.style(v.style);
            st.num_fmt.is_none() && st.num_fmt_id == 0
        });
        let format = typed.format.filter(|_| general).map(|f| FormatChange {
            num_fmt: Some(f.to_string()),
            ..Default::default()
        });
        Ok(Put {
            r,
            c,
            input: typed.input,
            format,
        })
    }

    /// Gravou: esta é a nova base.
    fn saved(&mut self, bytes: Vec<u8>) {
        self.saved_at = Some(self.cursor);
        self.checkpoint(bytes);
    }

    /// Base para reconstruir no ponto atual (a do mesmo ponto é trocada).
    fn checkpoint(&mut self, bytes: Vec<u8>) {
        let cursor = self.cursor;
        self.bases.retain(|(p, _)| *p != cursor);
        self.bases.push((cursor, bytes));
    }
}

impl Session {
    /// Grava no caminho; num `.csv`, só os valores da aba `sheet` (R26) e o
    /// documento continua inteiro na memória.
    fn save_to(&mut self, path: &Path, sheet: usize) -> CmdResult<()> {
        let sheet = self.sheet(sheet)?;
        let csv = is_csv(path);
        let file = if csv {
            Some(self.wb.to_csv(sheet, self.loc).map_err(|e| code(&e))?)
        } else {
            None
        };
        let bytes = self.wb.save().map_err(|e| code(&e))?;
        papeo_core::write_atomic(path, file.as_deref().unwrap_or(&bytes))
            .map_err(|e| format!("io:{e}"))?;
        self.mtime = mtime_of(path);
        if csv {
            self.csv_confirmed = Some((path.to_path_buf(), sheet));
        }
        if self.internet {
            crate::mailbox::mark_downloaded(path);
        }
        let detached = crate::cloud_work::moved(&self.app, self.path.as_deref(), path);
        crate::cloud_work::saved(&self.app, path);
        crate::docs::touch(&self.app, &canonical(path));
        self.path = Some(path.to_path_buf());
        self.title = title_of(path);
        self.saved(bytes);
        if let Some(m) = docs().as_mut() {
            if let Some(e) = m.get_mut(&self.label) {
                e.path = Some(path.to_path_buf());
            }
        }
        if detached {
            crate::cloud_work::refresh_bars(&self.app);
        }
        Ok(())
    }

    /// Depois de cada tarefa: "modificado" no registro e título da janela.
    fn publish(&mut self) {
        let modified = self.modified();
        if let Some(m) = docs().as_mut() {
            if let Some(e) = m.get_mut(&self.label) {
                e.modified = modified;
            }
        }
        let title = if modified {
            format!("{} •", self.title)
        } else {
            self.title.clone()
        };
        if title != self.shown_title {
            if let Some(w) = self.app.get_webview_window(&self.label) {
                let _ = w.set_title(&title);
            }
            self.shown_title = title;
        }
    }
}

fn title_of(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| tr("Pasta1").to_string())
}

// ------------------------------------------------------- abrir e janelas

fn worker(rx: mpsc::Receiver<Job>, mut session: Session) {
    while let Ok(job) = rx.recv() {
        // Uma falha inesperada não leva o documento junto: o comando
        // recebe erro e a pessoa ainda pode salvar.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&mut session)));
        session.publish();
    }
}

/// Abre o documento numa thread nova e cria a janela (fora de qualquer
/// lock). Bloqueante: chamar fora da thread principal.
fn start(
    app: &AppHandle,
    bytes: Vec<u8>,
    path: Option<PathBuf>,
    title: String,
    internet: bool,
) -> CmdResult<()> {
    if locked(app) {
        return Err("locked".into());
    }
    let label = format!("{PREFIX}{}", SEQ.fetch_add(1, Ordering::SeqCst) + 1);
    let (tx, rx) = mpsc::channel::<Job>();
    let (ready_tx, ready_rx) = mpsc::channel::<CmdResult<()>>();
    let session_app = app.clone();
    let session_label = label.clone();
    let session_path = path.clone();
    let session_title = title.clone();
    let mtime = path.as_deref().and_then(mtime_of);
    std::thread::Builder::new()
        .name(label.clone())
        .stack_size(8 << 20)
        .spawn(move || {
            let loc = locale();
            let wb = match open_workbook(bytes.clone(), loc) {
                Ok(wb) => wb,
                Err(e) => {
                    let _ = ready_tx.send(Err(code(&e)));
                    return;
                }
            };
            let session = Session {
                app: session_app,
                label: session_label,
                internet,
                path: session_path,
                title: session_title.clone(),
                shown_title: session_title,
                csv_pending: None,
                csv_confirmed: None,
                mtime,
                doc: Doc::new(wb, loc, bytes),
            };
            let _ = ready_tx.send(Ok(()));
            worker(rx, session);
        })
        .map_err(|e| format!("io:{e}"))?;
    ready_rx.recv().map_err(|_| "io:worker".to_string())??;
    // Anexo que terminou de abrir com o app já bloqueado (e talvez depois de
    // "Esqueci o PIN"): descartado; soltar o canal encerra a thread.
    if internet && locked(app) {
        return Err("locked".into());
    }
    docs().get_or_insert_with(HashMap::new).insert(
        label.clone(),
        Entry {
            tx,
            modified: false,
            path,
            attachment: internet,
            asked: None,
        },
    );
    if let Err(e) = build_window(app, &label, &title) {
        // Soltar o canal encerra a thread do documento.
        if let Some(m) = docs().as_mut() {
            m.remove(&label);
        }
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
        .initialization_script(crate::lang::view_script("sheet"))
        .title(title)
        .inner_size(1100.0, 720.0)
        .min_inner_size(520.0, 360.0)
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
            QUITTING.store(false, Ordering::SeqCst);
            // A interface conclui a edição aberta na célula e decide entre
            // fechar e perguntar. Sem resposta (interface travada), o
            // segundo clique em poucos segundos fecha o que não mudou.
            let ask = {
                let mut docs = docs();
                match docs.as_mut().and_then(|m| m.get_mut(label)) {
                    Some(e) => {
                        let recent = e.asked.is_some_and(|t| t.elapsed().as_secs() < 5);
                        let ask = e.modified || !recent;
                        if ask {
                            e.asked = Some(std::time::Instant::now());
                        }
                        ask
                    }
                    None => false,
                }
            };
            if ask {
                api.prevent_close();
                let _ = app.emit_to(label, ASK_CLOSE, ());
            } else if path_of(label).is_some_and(|p| crate::cloud_work::unsent(app, &p)) {
                // Gravado aqui, mas não no Nextcloud (spec 51, R21).
                api.prevent_close();
                let _ = app.emit_to(label, crate::cloud_work::UNSENT_EVENT, ());
            }
        }
        WindowEvent::Destroyed => {
            let gone = docs().as_mut().and_then(|m| m.remove(label));
            if let Some(path) = gone.and_then(|e| e.path) {
                crate::cloud_work::closed(app, &path);
            }
            if QUITTING.load(Ordering::SeqCst) {
                continue_quit(app);
            }
        }
        // Editar a planilha é usar o Papeo: o bloqueio automático não conta.
        WindowEvent::Focused(focused) => {
            let state = app.state::<AppState>();
            let mut inner = state.lock();
            if *focused {
                inner.unfocused_since = None;
            } else if !inner.window_focused && inner.unfocused_since.is_none() {
                inner.unfocused_since = Some(std::time::Instant::now());
            }
        }
        // Arrastar um .xlsx ou .csv para o editor abre numa janela nova
        // (R2, R25).
        WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => {
            for path in paths.iter().filter(|p| is_sheet_file(p)).cloned() {
                let app = app.clone();
                let label = label.to_string();
                tauri::async_runtime::spawn_blocking(move || {
                    if let Err(e) = open_path(&app, path) {
                        let _ = app.emit_to(&label, SHEET_ERROR, e);
                    }
                });
            }
        }
        _ => {}
    }
}

fn is_xlsx(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xlsx"))
}

fn is_csv(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("csv"))
}

/// O que o editor abre: `.xlsx` e `.csv` (R25).
pub fn is_sheet_file(path: &Path) -> bool {
    is_xlsx(path) || is_csv(path)
}

/// O que o Papeo abre como documento: planilha, PDF (spec 36 R10, R11) ou
/// documento do Word (spec 50 R2).
pub fn is_document(path: &Path) -> bool {
    is_sheet_file(path) || crate::pdf::is_pdf_file(path) || crate::writer::is_docx(path)
}

/// Abre um documento pela extensão: PDF no leitor, `.docx` no editor de
/// texto, o resto no de planilhas. Bloqueante: chamar fora da thread
/// principal.
pub(crate) fn open_document(app: &AppHandle, path: PathBuf) -> CmdResult<()> {
    if crate::pdf::is_pdf_file(&path) {
        crate::pdf::open_path(app, path)
    } else if crate::writer::is_docx(&path) {
        crate::writer::open_path(app, path)
    } else {
        open_path(app, path)
    }
}

/// Arquivo solto numa janela (planilha, documento ou tela Documentos):
/// `.xlsx`, `.csv`, `.docx` ou `.pdf`.
pub(crate) fn open_dropped(app: &AppHandle, path: PathBuf) -> CmdResult<()> {
    if !is_document(&path) {
        return Err("notDocument".into());
    }
    open_document(app, path)
}

/// Nome de aba que o Excel aceita, tirado do nome do arquivo (como ele faz
/// ao abrir um `.csv`).
fn sheet_name_of(title: &str) -> String {
    let name: String = title
        .chars()
        .map(|c| if "[]:*?/\\".contains(c) { '_' } else { c })
        .take(31)
        .collect();
    let name = name.trim().trim_matches('\'').to_string();
    if name.is_empty() || name.eq_ignore_ascii_case("history") {
        tr("Planilha1").to_string()
    } else {
        name
    }
}

/// Anexo aberto para editar (R2): planilha sem caminho (a primeira
/// gravação pede o local) e marcada como vinda da internet. Bloqueante.
pub(crate) fn open_attachment(app: &AppHandle, bytes: Vec<u8>, file_name: &str) -> CmdResult<()> {
    if bytes.len() as u64 > MAX_UNCOMPRESSED {
        return Err("tooLarge".into());
    }
    let title = Path::new(file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| tr("Pasta1").to_string());
    start(app, bytes, None, title, true)
}

/// Troca de idioma (R24): textos e título das janelas e a grade relida na
/// forma do idioma novo (números, datas, fórmulas).
pub fn relabel(app: &AppHandle) {
    let script = format!(
        "{} window.__papeoSheetRefresh?.();",
        crate::lang::set_script()
    );
    for w in windows(app) {
        let _ = w.eval(&script);
    }
}

/// Caminho absoluto sem o prefixo `\\?\` que o `canonicalize` do Windows
/// põe (ele aparece para a pessoa e confunde o diálogo de salvar).
pub(crate) fn plain_path(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path
    }
}

fn canonical(path: &Path) -> PathBuf {
    plain_path(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
}

fn mtime_of(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Caminhos sendo abertos agora: o caminho só entra no registro depois de
/// a planilha carregar, e duas aberturas no meio dariam duas janelas
/// editando o mesmo arquivo.
static OPENING: Mutex<Option<std::collections::HashSet<PathBuf>>> = Mutex::new(None);

/// Abre o arquivo; se ele já está aberto, traz a janela dele.
fn open_path(app: &AppHandle, path: PathBuf) -> CmdResult<()> {
    if locked(app) {
        return Err("locked".into());
    }
    let canon = canonical(&path);
    let reserved = OPENING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(Default::default)
        .insert(canon.clone());
    if !reserved {
        // A mesma abertura já está em andamento: ela traz a janela.
        return Ok(());
    }
    let result = open_new(app, &path, canon.clone());
    if let Some(set) = OPENING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        set.remove(&canon);
    }
    result
}

fn open_new(app: &AppHandle, path: &Path, canon: PathBuf) -> CmdResult<()> {
    // Os caminhos saem do registro e são comparados fora do lock (disco de
    // rede lento não trava os outros comandos).
    let paths: Vec<(String, PathBuf)> = docs()
        .as_ref()
        .map(|m| {
            m.iter()
                .filter_map(|(l, e)| e.path.clone().map(|p| (l.clone(), p)))
                .collect()
        })
        .unwrap_or_default();
    let open = paths
        .into_iter()
        .find(|(_, p)| canonical(p) == canon)
        .map(|(l, _)| l);
    if let Some(label) = open {
        if let Some(w) = app.get_webview_window(&label) {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
        crate::docs::touch(app, &canon);
        return Ok(());
    }
    let len = std::fs::metadata(path)
        .map_err(|e| format!("io:{e}"))?
        .len();
    let csv = is_csv(path);
    if len > if csv { MAX_CSV_BYTES } else { MAX_UNCOMPRESSED } {
        return Err("tooLarge".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("io:{e}"))?;
    let title = title_of(path);
    // CSV (R25): vira uma pasta de uma aba; gravar de novo no mesmo caminho
    // escreve CSV.
    let bytes = if csv {
        csv_to_xlsx(&bytes, locale(), &sheet_name_of(&title)).map_err(|e| code(&e))?
    } else {
        bytes
    };
    start(app, bytes, Some(canon.clone()), title, false)?;
    crate::docs::touch(app, &canon);
    Ok(())
}

// ------------------------------------------- pedidos do sistema (R27, R28)

/// Arquivos pedidos pelo sistema com o app bloqueado: abrem no desbloqueio
/// (R28). Lock próprio, nunca junto do `AppState`.
static WAITING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn waiting() -> MutexGuard<'static, Vec<PathBuf>> {
    WAITING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Argumentos de uma execução (o primeiro é o programa) → documentos
/// (planilhas e PDFs) a abrir. Opções (`-…`) ficam de fora; caminho relativo vale a partir de
/// `cwd` (a pasta de quem executou).
pub fn files_in_args<A: AsRef<std::ffi::OsStr>>(args: &[A], cwd: &Path) -> Vec<PathBuf> {
    args.iter()
        .skip(1)
        .filter(|a| !a.as_ref().to_string_lossy().starts_with('-'))
        .map(|a| cwd.join(a.as_ref()))
        .filter(|p| is_document(p))
        .collect()
}

/// O sistema pediu para abrir arquivos (duplo clique, "Abrir com", segunda
/// execução, `RunEvent::Opened`). Bloqueado: esperam o desbloqueio e a
/// janela principal aparece com a tela de bloqueio. Não bloqueia.
pub fn open_requested(app: &AppHandle, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    if locked(app) {
        let mut list = waiting();
        for p in paths {
            if !list.contains(&p) {
                list.push(p);
            }
        }
        drop(list);
        // Desbloqueou entre a conferência e a lista: abre já.
        if !locked(app) {
            let list = std::mem::take(&mut *waiting());
            open_requested(app, list);
            return;
        }
        crate::tray::show_main(app);
        return;
    }
    for path in paths {
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || match open_document(&app, path.clone()) {
            Ok(()) => {}
            // Bloqueou no meio: espera também.
            Err(e) if e == "locked" => open_requested(&app, vec![path]),
            Err(e) => open_failed(&app, &path, &e),
        });
    }
}

/// Erro de um pedido do sistema: não há janela de documento para mostrá-lo,
/// então vai num diálogo do sistema.
fn open_failed(app: &AppHandle, path: &Path, code: &str) {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let why = match code.split(':').next().unwrap_or_default() {
        "notSheet" | "notXlsx" => tr("O arquivo não é uma planilha .xlsx ou .csv."),
        "notPdf" => tr("O arquivo não é um PDF."),
        "notDocument" => tr("O Papeo abre planilhas .xlsx ou .csv, documentos .docx e PDFs."),
        "notDocx" => tr("Este arquivo não é um documento .docx."),
        "oldWord" => tr("Formato antigo do Word: salve como .docx no Word para abrir no Papeo."),
        "macro" => {
            tr("Documentos com macros (.docm, .dotm) não abrem no Papeo, para sua segurança.")
        }
        "tooLarge" => tr("O arquivo é grande demais."),
        "pdfTooLarge" => tr("O PDF passa de 500 MB ou pede memória demais para abrir."),
        "corrupt" => tr("O arquivo está corrompido ou não pôde ser lido."),
        "encrypted" => tr("O arquivo é protegido por senha."),
        _ => tr("Não foi possível ler o arquivo."),
    };
    let text = trf(
        "Não foi possível abrir {arquivo}. {motivo}",
        &[("arquivo", &name), ("motivo", &why)],
    );
    let mut dialog = app.dialog().message(text).title("Papeo");
    if let Some(main) = app.get_webview_window(MAIN_WINDOW) {
        dialog = dialog.parent(&main);
    }
    dialog.show(|_| {});
}

/// Bloqueio (R23): esconde as janelas de planilha e as mostra de volta.
pub fn sync_lock(app: &AppHandle) {
    let locked = locked(app);
    // Desbloqueado: os arquivos pedidos no bloqueio abrem agora (R28),
    // mesmo que as janelas nunca tenham sido escondidas (o app abriu
    // bloqueado e desbloqueou antes do primeiro ajuste).
    if !locked {
        let list = std::mem::take(&mut *waiting());
        open_requested(app, list);
    }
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

/// Alguma planilha ou PDF com mudanças não salvas (atualizar o app as
/// perderia; spec 37 R5).
pub fn any_modified() -> bool {
    docs_snapshot().iter().any(|(_, m)| *m)
        || !crate::pdf::modified_labels().is_empty()
        || crate::writer::labels_snapshot().iter().any(|(_, m)| *m)
        || crate::compose_window::labels_snapshot()
            .iter()
            .any(|(_, d)| *d)
}

/// Documentos abertos (planilhas, PDFs e editores de e-mail em janela,
/// spec 38) e se pedem a pergunta antes de fechar: mudanças não salvas ou
/// gravação que não chegou ao Nextcloud (spec 51, R21).
fn all_documents(app: &AppHandle) -> Vec<(String, bool)> {
    unsaved_documents()
        .into_iter()
        .map(|(l, m)| {
            let ask = m || crate::cloud_work::label_unsent(app, &l);
            (l, ask)
        })
        .collect()
}

fn unsaved_documents() -> Vec<(String, bool)> {
    let pdfs = crate::pdf::modified_labels();
    let mut all = docs_snapshot();
    all.extend(crate::pdf::labels_snapshot().into_iter().map(|l| {
        let modified = pdfs.contains(&l);
        (l, modified)
    }));
    all.extend(crate::compose_window::labels_snapshot());
    all.extend(crate::writer::labels_snapshot());
    all
}

/// A pessoa fechou um documento pela própria janela ou cancelou a pergunta:
/// a saída do app em andamento para.
pub(crate) fn stop_quit() {
    QUITTING.store(false, Ordering::SeqCst);
}

/// Uma janela de documento (planilha ou PDF) foi destruída: com a saída em
/// andamento, pergunta no próximo documento ou sai.
pub(crate) fn continue_quit_if_quitting(app: &AppHandle) {
    if QUITTING.load(Ordering::SeqCst) {
        continue_quit(app);
    }
}

/// Arquivo aberto na janela (sem caminho: planilha nova ou anexo).
pub(crate) fn path_of(label: &str) -> Option<PathBuf> {
    docs().as_ref()?.get(label)?.path.clone()
}

/// "Esqueci o PIN": fecha, sem perguntar, as planilhas abertas de anexos
/// (dados das contas, que a recuperação apaga), como os PDFs de anexo.
pub fn close_attachments(app: &AppHandle) {
    // Anexos e cópias de trabalho do Nextcloud (spec 51, R29); o caminho é
    // conferido fora do lock.
    let open: Vec<(String, bool, Option<PathBuf>)> = docs()
        .as_ref()
        .map(|m| {
            m.iter()
                .map(|(l, e)| (l.clone(), e.attachment, e.path.clone()))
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

/// A janela principal sumiu: as planilhas (já sem mudanças, ver
/// [`request_quit`]) não seguram o app aberto.
pub fn close_all(app: &AppHandle) {
    for w in windows(app) {
        let _ = w.destroy();
    }
}

/// Sair do app (bandeja, fechar a principal, ⌘Q): `true` se pode sair já;
/// senão fecha as planilhas sem mudanças e pergunta nas outras (R15).
pub fn request_quit(app: &AppHandle) -> bool {
    let all = all_documents(app);
    if all.iter().all(|(_, m)| !m) {
        return true;
    }
    if locked(app) {
        crate::tray::show_main(app);
        return false;
    }
    QUITTING.store(true, Ordering::SeqCst);
    for (label, modified) in &all {
        if !modified {
            if let Some(w) = app.get_webview_window(label) {
                let _ = w.destroy();
            }
        }
    }
    continue_quit(app);
    false
}

fn continue_quit(app: &AppHandle) {
    let next = all_documents(app).into_iter().find(|(_, m)| *m);
    match next {
        None => app.exit(0),
        Some((label, _)) => {
            if let Some(w) = app.get_webview_window(&label) {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
            let unsaved = unsaved_documents()
                .into_iter()
                .any(|(l, m)| m && l == label);
            let event = if !unsaved {
                // Salvo no computador, mas não no Nextcloud.
                crate::cloud_work::UNSENT_EVENT
            } else if label.starts_with(crate::pdf::PREFIX) {
                crate::pdf::ASK_CLOSE
            } else if label.starts_with(crate::compose_window::PREFIX) {
                crate::compose_window::ASK_CLOSE
            } else if label.starts_with(crate::writer::PREFIX) {
                crate::writer::ASK_CLOSE
            } else {
                ASK_CLOSE
            };
            let _ = app.emit_to(&label, event, ());
        }
    }
}

/// Manda a tarefa para a thread do documento da janela e espera a resposta.
async fn run<T: Send + 'static>(
    webview: &Webview,
    f: impl FnOnce(&mut Session) -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    let label = webview.label().to_string();
    let tx = docs()
        .as_ref()
        .and_then(|m| m.get(&label))
        .map(|e| e.tx.clone())
        .ok_or_else(|| "io:closed".to_string())?;
    let (otx, orx) = mpsc::channel();
    tx.send(Box::new(move |s: &mut Session| {
        s.sync_locale();
        let result = f(s);
        // "Modificado" no registro antes da resposta: fechar logo depois de
        // uma edição já a vê.
        s.publish();
        let _ = otx.send(result);
    }))
    .map_err(|_| "io:closed".to_string())?;
    tauri::async_runtime::spawn_blocking(move || orx.recv())
        .await
        .map_err(|e| format!("io:{e}"))?
        .map_err(|_| "io:internal".to_string())?
}

// --------------------------------------------------------------- tipos

#[derive(Serialize, Default)]
struct StyleOut {
    #[serde(skip_serializing_if = "is_false")]
    b: bool,
    #[serde(skip_serializing_if = "is_false")]
    i: bool,
    #[serde(skip_serializing_if = "is_false")]
    u: bool,
    #[serde(skip_serializing_if = "is_false")]
    s: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fill: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    h: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    v: Option<&'static str>,
    #[serde(skip_serializing_if = "is_false")]
    wrap: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    font: Option<String>,
    #[serde(rename = "numFmt", skip_serializing_if = "Option::is_none")]
    num_fmt: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn hex(c: u32) -> String {
    format!("#{:06x}", c & 0xff_ffff)
}

fn unhex(s: &str) -> CmdResult<u32> {
    let h = s.strip_prefix('#').unwrap_or(s);
    if h.len() != 6 {
        return Err("outOfRange".into());
    }
    u32::from_str_radix(h, 16).map_err(|_| "outOfRange".to_string())
}

fn style_out(wb: &Workbook, style: u32) -> StyleOut {
    let st = wb.style(style);
    StyleOut {
        b: st.bold,
        i: st.italic,
        u: st.underline,
        s: st.strike,
        color: st.color.map(hex),
        fill: st.fill.map(hex),
        h: st.horizontal.map(HAlign::name),
        v: st.vertical.map(VAlign::name),
        wrap: st.wrap,
        size: st.size,
        font: st.font,
        num_fmt: st.num_fmt,
    }
}

#[derive(Serialize)]
struct CellOut {
    r: u32,
    c: u32,
    text: String,
    style: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    num: bool,
    #[serde(skip_serializing_if = "is_false")]
    center: bool,
    #[serde(skip_serializing_if = "is_false")]
    uncalc: bool,
    #[serde(skip_serializing_if = "is_false")]
    circular: bool,
    #[serde(skip_serializing_if = "is_false")]
    formula: bool,
    /// `#SPILL!`: o que impede a área (spec 45, R6, R8): `[linha, coluna]`
    /// da célula (0-based) com o tipo `cell` ou `merge`, ou `edge`/`size`.
    #[serde(skip_serializing_if = "Option::is_none")]
    spill: Option<SpillOut>,
}

#[derive(Serialize)]
struct SpillOut {
    why: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    at: Option<[u32; 2]>,
}

fn spill_out(w: SpillWhy) -> SpillOut {
    match w {
        SpillWhy::Cell(r, c) => SpillOut {
            why: "cell",
            at: Some([r - 1, c - 1]),
        },
        SpillWhy::Merge(r, c) => SpillOut {
            why: "merge",
            at: Some([r - 1, c - 1]),
        },
        SpillWhy::Edge => SpillOut {
            why: "edge",
            at: None,
        },
        SpillWhy::Size => SpillOut {
            why: "size",
            at: None,
        },
    }
}

#[derive(Serialize)]
struct ColW {
    c: u32,
    w: f64,
}

#[derive(Serialize)]
struct RowH {
    r: u32,
    h: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewOut {
    cells: Vec<CellOut>,
    styles: BTreeMap<u32, StyleOut>,
    cols: Vec<ColW>,
    rows: Vec<RowH>,
    merges: Vec<[u32; 4]>,
    /// Áreas derramadas que cruzam a vista (0-based, origem no canto
    /// superior esquerdo; spec 45, R13). As outras células delas são só
    /// de leitura.
    spills: Vec<[u32; 4]>,
    freeze: Option<[u32; 2]>,
    default_col_width: f64,
    default_row_height: f64,
    last_row: u32,
    last_col: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaOut {
    title: String,
    path: Option<String>,
    modified: bool,
    sheets: Vec<String>,
    can_undo: bool,
    can_redo: bool,
    lang: &'static str,
}

/// `null` vira `Some(None)`; ausente, `None`.
fn some<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
pub struct FormatIn {
    b: Option<bool>,
    i: Option<bool>,
    u: Option<bool>,
    s: Option<bool>,
    #[serde(default, deserialize_with = "some")]
    color: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    fill: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    h: Option<Option<String>>,
    #[serde(default, deserialize_with = "some")]
    v: Option<Option<String>>,
    wrap: Option<bool>,
    #[serde(rename = "numFmt")]
    num_fmt: Option<String>,
}

fn color_in(c: Option<Option<String>>) -> CmdResult<Option<Option<u32>>> {
    c.map(|c| c.map(|s| unhex(&s)).transpose()).transpose()
}

impl FormatIn {
    fn change(self) -> CmdResult<FormatChange> {
        let h = match self.h {
            None => None,
            Some(None) => Some(None),
            Some(Some(s)) => Some(Some(HAlign::parse(&s).ok_or("outOfRange")?)),
        };
        let v = match self.v {
            None => None,
            Some(None) => Some(None),
            Some(Some(s)) => Some(Some(VAlign::parse(&s).ok_or("outOfRange")?)),
        };
        if self.num_fmt.as_ref().is_some_and(|f| f.len() > 255) {
            return Err("tooLong".into());
        }
        Ok(FormatChange {
            bold: self.b,
            italic: self.i,
            underline: self.u,
            strike: self.s,
            color: color_in(self.color)?,
            fill: color_in(self.fill)?,
            horizontal: h,
            vertical: v,
            wrap: self.wrap,
            num_fmt: self.num_fmt,
        })
    }
}

/// Formato completo de uma célula copiada (colar dentro do Papeo).
fn full_change(st: &StyleOut) -> FormatChange {
    FormatChange {
        bold: Some(st.b),
        italic: Some(st.i),
        underline: Some(st.u),
        strike: Some(st.s),
        color: Some(st.color.as_deref().and_then(|c| unhex(c).ok())),
        fill: Some(st.fill.as_deref().and_then(|c| unhex(c).ok())),
        horizontal: Some(st.h.and_then(HAlign::parse)),
        vertical: Some(st.v.and_then(VAlign::parse)),
        wrap: Some(st.wrap),
        num_fmt: Some(st.num_fmt.clone().unwrap_or_else(|| "General".into())),
    }
}

/// Dados internos da área de transferência (R7).
#[derive(Serialize, Deserialize)]
struct Clip {
    papeo: u32,
    origin: [u32; 2],
    size: [u32; 2],
    cells: Vec<ClipCell>,
}

#[derive(Serialize, Deserialize)]
struct ClipCell {
    r: u32,
    c: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    f: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    n: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    t: Option<String>,
    /// Lógico ou erro escrito: o texto mostrado, interpretado ao colar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    x: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    st: Option<ClipStyle>,
}

#[derive(Serialize, Deserialize, Default)]
struct ClipStyle {
    #[serde(default)]
    b: bool,
    #[serde(default)]
    i: bool,
    #[serde(default)]
    u: bool,
    #[serde(default)]
    s: bool,
    color: Option<String>,
    fill: Option<String>,
    h: Option<String>,
    v: Option<String>,
    #[serde(default)]
    wrap: bool,
    #[serde(rename = "numFmt")]
    num_fmt: Option<String>,
}

impl From<StyleOut> for ClipStyle {
    fn from(s: StyleOut) -> ClipStyle {
        ClipStyle {
            b: s.b,
            i: s.i,
            u: s.u,
            s: s.s,
            color: s.color,
            fill: s.fill,
            h: s.h.map(str::to_string),
            v: s.v.map(str::to_string),
            wrap: s.wrap,
            num_fmt: s.num_fmt,
        }
    }
}

impl ClipStyle {
    fn change(&self) -> FormatChange {
        full_change(&StyleOut {
            b: self.b,
            i: self.i,
            u: self.u,
            s: self.s,
            color: self.color.clone(),
            fill: self.fill.clone(),
            h: self.h.as_deref().and_then(HAlign::parse).map(HAlign::name),
            v: self.v.as_deref().and_then(VAlign::parse).map(VAlign::name),
            wrap: self.wrap,
            size: None,
            font: None,
            num_fmt: self.num_fmt.clone(),
        })
    }
}

/// Campo do texto separado por tabulação, com aspas como o Excel.
fn tsv_field(text: &str) -> String {
    if text.contains(['\t', '\n', '\r', '"']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

/// Lê o texto separado por tabulação (aspas do Excel e do Google).
fn parse_tsv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut at_start = true;
    while let Some(ch) = chars.next() {
        if at_start && ch == '"' {
            // Campo entre aspas: vai até a aspa sozinha.
            at_start = false;
            let mut closed = false;
            let mut quoted = String::new();
            while let Some(q) = chars.next() {
                if q == '"' {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        quoted.push('"');
                    } else {
                        closed = true;
                        break;
                    }
                } else {
                    quoted.push(q);
                }
            }
            if closed {
                field.push_str(&quoted);
            } else {
                field.push('"');
                field.push_str(&quoted);
            }
            continue;
        }
        at_start = false;
        match ch {
            '\t' => {
                row.push(std::mem::take(&mut field));
                at_start = true;
            }
            '\r' | '\n' => {
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                at_start = true;
            }
            _ => field.push(ch),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// A interface conta linhas e colunas a partir de 0; o crate, de 1 (como
/// o Excel). A conversão fica toda aqui, na entrada e na saída.
fn one(x: u32) -> CmdResult<u32> {
    x.checked_add(1).ok_or_else(|| "outOfRange".to_string())
}

/// Retângulo da interface (a partir de 0) → do crate, conferido.
fn check_range(range: [u32; 4]) -> CmdResult<(u32, u32, u32, u32)> {
    let [r1, c1, r2, c2] = [
        one(range[0])?,
        one(range[1])?,
        one(range[2])?,
        one(range[3])?,
    ];
    if r1 == 0 || c1 == 0 || r1 > r2 || c1 > c2 || r2 > MAX_ROW || c2 > MAX_COL {
        return Err("outOfRange".into());
    }
    Ok((r1, c1, r2, c2))
}

/// Linha ou coluna inteira: só até onde há células (formatar, copiar).
fn clamp_to_extent(
    wb: &Workbook,
    sheet: usize,
    (r1, c1, r2, c2): (u32, u32, u32, u32),
) -> (u32, u32, u32, u32) {
    let (er, ec) = wb.extent(sheet);
    let r2 = if r2 == MAX_ROW { er.max(r1) } else { r2 };
    let c2 = if c2 == MAX_COL { ec.max(c1) } else { c2 };
    (r1, c1, r2, c2)
}

fn cells_of(r1: u32, c1: u32, r2: u32, c2: u32) -> u64 {
    u64::from(r2 - r1 + 1) * u64::from(c2 - c1 + 1)
}

// ------------------------------------------------------------ comandos

/// Janela principal: planilha nova (R1).
#[tauri::command]
pub async fn sheet_new(app: AppHandle) -> CmdResult<()> {
    let bytes = blank_xlsx(tr("Planilha1"));
    let title = tr("Pasta1").to_string();
    tauri::async_runtime::spawn_blocking(move || start(&app, bytes, None, title, false))
        .await
        .map_err(|e| format!("io:{e}"))?
}

/// Janela principal: abrir (R2). Sem caminho, pergunta num diálogo.
#[tauri::command]
pub async fn sheet_open(app: AppHandle, path: Option<String>) -> CmdResult<()> {
    if locked(&app) {
        return Err("locked".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let path = match path {
            Some(p) => PathBuf::from(p),
            None => {
                let mut dialog = app
                    .dialog()
                    .file()
                    .add_filter(tr("Planilhas"), &["xlsx", "csv"])
                    .add_filter(tr("Planilha do Excel"), &["xlsx"])
                    .add_filter(
                        tr("CSV (separado por vírgula ou ponto e vírgula)"),
                        &["csv"],
                    );
                if let Some(main) = app.get_webview_window(MAIN_WINDOW) {
                    dialog = dialog.set_parent(&main);
                }
                match dialog.blocking_pick_file().and_then(|p| p.into_path().ok()) {
                    Some(p) => p,
                    None => return Ok(()),
                }
            }
        };
        if !is_sheet_file(&path) {
            return Err("notSheet".into());
        }
        open_path(&app, path)
    })
    .await
    .map_err(|e| format!("io:{e}"))?
}

#[tauri::command]
pub async fn sheet_meta(webview: Webview) -> CmdResult<MetaOut> {
    run(&webview, |s| {
        let sheets = (0..s.wb.sheet_count())
            .map(|i| s.wb.sheet_name(i).unwrap_or_default().to_string())
            .collect();
        Ok(MetaOut {
            title: s.title.clone(),
            path: s.path.as_ref().map(|p| p.display().to_string()),
            modified: s.modified(),
            sheets,
            can_undo: s.cursor > 0,
            can_redo: s.cursor < s.history.len(),
            lang: if s.loc == Locale::PtBr { "pt" } else { "en" },
        })
    })
    .await
}

#[tauri::command]
pub async fn sheet_view(webview: Webview, sheet: usize, range: [u32; 4]) -> CmdResult<ViewOut> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        let (r1, c1, r2, c2) = check_range(range)?;
        let wb = &s.wb;
        let mut styles = BTreeMap::new();
        let mut cells = Vec::new();
        for (r, c, v) in wb.cells_in(sheet, r1..=r2, c1..=c2) {
            styles
                .entry(v.style)
                .or_insert_with(|| style_out(wb, v.style));
            let shown = wb.shown(sheet, r, c, s.loc);
            let (text, color, num, center) = match shown {
                Some(sh) => (sh.text, sh.color.map(hex), sh.number, sh.centered),
                None => (String::new(), None, false, false),
            };
            cells.push(CellOut {
                r: r - 1,
                c: c - 1,
                text,
                style: v.style,
                color,
                num,
                center,
                uncalc: v.uncalculated,
                circular: v.circular,
                formula: v.formula.is_some(),
                spill: v
                    .formula
                    .and_then(|_| wb.spill_blocked(sheet, r, c))
                    .map(spill_out),
            });
        }
        let spills = wb
            .spills_in(sheet, r1..=r2, c1..=c2)
            .into_iter()
            .map(|(a, b, c, d)| [a - 1, b - 1, c - 1, d - 1])
            .collect();
        let layout = wb.sheet_layout(sheet);
        let mut cols = Vec::new();
        let mut rows = Vec::new();
        let mut merges = Vec::new();
        let mut freeze = None;
        let (mut dw, mut dh) = (8.43, 15.0);
        if let Some(l) = layout {
            for cr in &l.cols {
                if cr.max < c1 || cr.min > c2 {
                    continue;
                }
                let w = if cr.hidden() { Some(0.0) } else { cr.width() };
                if let Some(w) = w {
                    for c in cr.min.max(c1)..=cr.max.min(c2) {
                        cols.push(ColW { c: c - 1, w });
                    }
                }
            }
            for (&r, info) in l.rows.range(r1..=r2) {
                let h = if info.hidden { Some(0.0) } else { info.height };
                if let Some(h) = h {
                    rows.push(RowH { r: r - 1, h });
                }
            }
            for &(mr1, mc1, mr2, mc2) in &l.merges {
                if mr2 >= r1 && mr1 <= r2 && mc2 >= c1 && mc1 <= c2 {
                    merges.push([mr1 - 1, mc1 - 1, mr2 - 1, mc2 - 1]);
                }
            }
            freeze = l.freeze.map(|(r, c)| [r, c]);
            dw = l.default_col_width.unwrap_or(dw);
            dh = l.default_row_height.unwrap_or(dh);
        }
        let (last_row, last_col) = wb.extent(sheet);
        Ok(ViewOut {
            cells,
            styles,
            cols,
            rows,
            merges,
            spills,
            freeze,
            default_col_width: dw,
            default_row_height: dh,
            last_row: last_row.saturating_sub(1),
            last_col: last_col.saturating_sub(1),
        })
    })
    .await
}

#[tauri::command]
pub async fn sheet_input(webview: Webview, sheet: usize, r: u32, c: u32) -> CmdResult<String> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        let (r, c, _, _) = check_range([r, c, r, c])?;
        Ok(s.wb.editor_text(sheet, r, c, s.loc))
    })
    .await
}

#[tauri::command]
pub async fn sheet_set(
    webview: Webview,
    sheet: usize,
    r: u32,
    c: u32,
    text: String,
) -> CmdResult<()> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        let (r, c, _, _) = check_range([r, c, r, c])?;
        let put = s.typed(sheet, r, c, &text)?;
        s.puts(sheet, vec![put])
    })
    .await
}

#[tauri::command]
pub async fn sheet_clear(webview: Webview, sheet: usize, range: [u32; 4]) -> CmdResult<()> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        let (r1, c1, r2, c2) = check_range(range)?;
        // Células derramadas não se apagam sozinhas: saem com a origem (spec
        // 45, R11, R12).
        let puts: Vec<Put> =
            s.wb.cells_in(sheet, r1..=r2, c1..=c2)
                .into_iter()
                .filter(|(r, c, _)| s.wb.spill_origin(sheet, *r, *c).is_none())
                .filter(|(_, _, v)| v.formula.is_some() || v.value != CellValue::Empty)
                .map(|(r, c, _)| Put {
                    r,
                    c,
                    input: Input::Clear,
                    format: None,
                })
                .collect();
        if puts.is_empty() {
            return Ok(());
        }
        if puts.len() as u64 > MAX_CLIP_CELLS {
            return Err("tooLarge".into());
        }
        s.puts(sheet, puts)
    })
    .await
}

#[tauri::command]
pub async fn sheet_format(
    webview: Webview,
    sheet: usize,
    range: [u32; 4],
    change: FormatIn,
) -> CmdResult<()> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        let area = clamp_to_extent(&s.wb, sheet, check_range(range)?);
        let change = change.change()?;
        s.act(Act::Format(sheet, area, change), None)
    })
    .await
}

fn warning_text(w: &StructureWarning) -> String {
    match w {
        StructureWarning::PivotTable => {
            tr("Tabela dinâmica nesta aba: a origem e o lugar dela não são ajustados.").into()
        }
        StructureWarning::Extensions => tr(
            "Recursos do Excel 2010 em diante (minigráficos, segmentações, formatação condicional e validação novas) não são ajustados.",
        )
        .into(),
        StructureWarning::ThreadedComments => {
            tr("Comentários encadeados não acompanham as células.").into()
        }
        StructureWarning::ExternalLinks => {
            tr("Vínculos com outras pastas de trabalho não são ajustados.").into()
        }
        StructureWarning::UnparsedFormulas(n) => trf(
            "{n} fórmulas que o Papeo não entende ficam como estão.",
            &[("n", n)],
        ),
        StructureWarning::OtherRanges => tr(
            "Ordenação, quebras de página, intervalos protegidos, erros ignorados ou filtros por coluna não são ajustados.",
        )
        .into(),
    }
}

#[tauri::command]
pub async fn sheet_warnings(webview: Webview, sheet: usize) -> CmdResult<Vec<String>> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        let list = s.wb.structure_warnings(sheet).map_err(|e| code(&e))?;
        Ok(list.iter().map(warning_text).collect())
    })
    .await
}

#[tauri::command]
pub async fn sheet_structure(
    webview: Webview,
    sheet: usize,
    op: StructOp,
    at: u32,
    n: u32,
) -> CmdResult<()> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        let max = match op {
            StructOp::InsertRows | StructOp::DeleteRows => MAX_ROW,
            StructOp::InsertCols | StructOp::DeleteCols => MAX_COL,
        };
        if n == 0 || n > max {
            return Err("outOfRange".into());
        }
        s.act(Act::Struct(sheet, op, one(at)?, n), None)
    })
    .await
}

#[tauri::command]
pub async fn sheet_col_width(
    webview: Webview,
    sheet: usize,
    c1: u32,
    c2: u32,
    width: Option<f64>,
) -> CmdResult<()> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        s.act(Act::ColWidth(sheet, one(c1)?, one(c2)?, width), None)
    })
    .await
}

#[tauri::command]
pub async fn sheet_row_height(
    webview: Webview,
    sheet: usize,
    r: u32,
    height: Option<f64>,
) -> CmdResult<()> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        s.act(Act::RowHeight(sheet, one(r)?, height), None)
    })
    .await
}

#[tauri::command]
pub async fn sheet_freeze(webview: Webview, sheet: usize, rows: u32, cols: u32) -> CmdResult<()> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        let f = (rows > 0 || cols > 0).then_some((rows, cols));
        s.act(Act::Freeze(sheet, f), None)
    })
    .await
}

#[tauri::command]
pub async fn sheet_merge(webview: Webview, sheet: usize, range: [u32; 4]) -> CmdResult<()> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        let (r1, c1, r2, c2) = check_range(range)?;
        s.act(Act::Merge(sheet, (r1, c1, r2, c2)), None)
    })
    .await
}

#[tauri::command]
pub async fn sheet_unmerge(webview: Webview, sheet: usize, range: [u32; 4]) -> CmdResult<()> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        let (r1, c1, r2, c2) = check_range(range)?;
        s.act(Act::Unmerge(sheet, (r1, c1, r2, c2)), None)
    })
    .await
}

#[tauri::command]
pub async fn sheet_add_tab(webview: Webview, name: String) -> CmdResult<usize> {
    run(&webview, move |s| {
        s.act(Act::AddTab(name), None)?;
        Ok(s.wb.sheet_count() - 1)
    })
    .await
}

#[tauri::command]
pub async fn sheet_rename_tab(webview: Webview, sheet: usize, name: String) -> CmdResult<()> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        if s.wb.sheet_name(sheet) == Some(name.as_str()) {
            return Ok(());
        }
        s.act(Act::RenameTab(sheet, name), None)
    })
    .await
}

#[tauri::command]
pub async fn sheet_move_tab(webview: Webview, from: usize, to: usize) -> CmdResult<()> {
    run(&webview, move |s| {
        let from = s.sheet(from)?;
        let to = s.sheet(to)?;
        if from == to {
            return Ok(());
        }
        s.act(Act::MoveTab(from, to), None)
    })
    .await
}

#[tauri::command]
pub async fn sheet_delete_tab(webview: Webview, sheet: usize) -> CmdResult<()> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        s.act(Act::DeleteTab(sheet), None)
    })
    .await
}

#[tauri::command]
pub async fn sheet_undo(webview: Webview) -> CmdResult<bool> {
    run(&webview, |s| s.undo()).await
}

#[tauri::command]
pub async fn sheet_redo(webview: Webview) -> CmdResult<bool> {
    run(&webview, |s| s.redo()).await
}

#[derive(Serialize)]
pub struct CopyOut {
    tsv: String,
    data: String,
}

#[tauri::command]
pub async fn sheet_copy(webview: Webview, sheet: usize, range: [u32; 4]) -> CmdResult<CopyOut> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        let (r1, c1, r2, c2) = clamp_to_extent(&s.wb, sheet, check_range(range)?);
        if cells_of(r1, c1, r2, c2) > MAX_CLIP_CELLS {
            return Err("tooLarge".into());
        }
        let wb = &s.wb;
        let mut texts: HashMap<(u32, u32), String> = HashMap::new();
        let mut cells = Vec::new();
        for (r, c, v) in wb.cells_in(sheet, r1..=r2, c1..=c2) {
            let text = wb
                .shown(sheet, r, c, s.loc)
                .map(|sh| sh.text)
                .unwrap_or_default();
            // Derramada com a origem na cópia: a fórmula colada derrama de
            // novo; o texto (TSV) leva o valor mostrado (spec 45, R21).
            let inside = |(or, oc): (u32, u32)| (r1..=r2).contains(&or) && (c1..=c2).contains(&oc);
            if wb.spill_origin(sheet, r, c).is_some_and(inside) {
                texts.insert((r, c), text);
                continue;
            }
            let mut cell = ClipCell {
                r: r - r1,
                c: c - c1,
                f: None,
                n: None,
                t: None,
                x: None,
                st: (v.style != 0).then(|| style_out(wb, v.style).into()),
            };
            match wb.input_of(sheet, r, c) {
                Some(Input::Formula(f)) => cell.f = Some(f),
                Some(Input::Number(n)) => cell.n = Some(n),
                Some(Input::Text(t)) => cell.t = Some(t),
                Some(Input::Clear) => {}
                None => cell.x = Some(text.clone()),
            }
            texts.insert((r, c), text);
            cells.push(cell);
        }
        let mut tsv = String::new();
        for r in r1..=r2 {
            let line: Vec<String> = (c1..=c2)
                .map(|c| texts.get(&(r, c)).map(|t| tsv_field(t)).unwrap_or_default())
                .collect();
            tsv.push_str(&line.join("\t"));
            tsv.push_str("\r\n");
        }
        let clip = Clip {
            papeo: 1,
            origin: [r1, c1],
            size: [r2 - r1 + 1, c2 - c1 + 1],
            cells,
        };
        let data = serde_json::to_string(&clip).map_err(|e| format!("io:{e}"))?;
        Ok(CopyOut { tsv, data })
    })
    .await
}

#[tauri::command]
pub async fn sheet_paste(
    webview: Webview,
    sheet: usize,
    r: u32,
    c: u32,
    tsv: String,
    data: Option<String>,
) -> CmdResult<[u32; 4]> {
    run(&webview, move |s| {
        let sheet = s.sheet(sheet)?;
        let (r, c, _, _) = check_range([r, c, r, c])?;
        let clip = data
            .as_deref()
            .and_then(|d| serde_json::from_str::<Clip>(d).ok())
            .filter(|c| c.papeo == 1 && c.size[0] > 0 && c.size[1] > 0);
        let mut puts = Vec::new();
        let (h, w) = match clip {
            Some(clip) => {
                let [h, w] = clip.size;
                if u64::from(h) * u64::from(w) > MAX_CLIP_CELLS
                    || r + h - 1 > MAX_ROW
                    || c + w - 1 > MAX_COL
                {
                    return Err("tooLarge".into());
                }
                let (dr, dc) = (
                    i64::from(r) - i64::from(clip.origin[0]),
                    i64::from(c) - i64::from(clip.origin[1]),
                );
                let mut filled = std::collections::HashSet::new();
                for cell in clip.cells {
                    if cell.r >= h || cell.c >= w {
                        continue;
                    }
                    let (tr_, tc) = (r + cell.r, c + cell.c);
                    filled.insert((tr_, tc));
                    let input = if let Some(f) = cell.f {
                        match offset_formula(&f, dr, dc) {
                            Some(f) => Input::Formula(f),
                            None => Input::Text(f),
                        }
                    } else if let Some(n) = cell.n {
                        Input::Number(n)
                    } else if let Some(t) = cell.t {
                        Input::Text(t)
                    } else if let Some(x) = cell.x {
                        parse_input(&x, s.loc, s.wb.date1904())
                            .map(|t| t.input)
                            .unwrap_or(Input::Text(x))
                    } else {
                        Input::Clear
                    };
                    let format = Some(cell.st.unwrap_or_default().change());
                    puts.push(Put {
                        r: tr_,
                        c: tc,
                        input,
                        format,
                    });
                }
                // O que estava vazio na origem também fica vazio no destino.
                for (er, ec, v) in s.wb.cells_in(sheet, r..=r + h - 1, c..=c + w - 1) {
                    if !filled.contains(&(er, ec))
                        && (v.formula.is_some() || v.value != CellValue::Empty || v.style != 0)
                    {
                        puts.push(Put {
                            r: er,
                            c: ec,
                            input: Input::Clear,
                            format: (v.style != 0).then(|| ClipStyle::default().change()),
                        });
                    }
                }
                (h, w)
            }
            None => {
                let rows = parse_tsv(&tsv);
                let h = rows.len() as u32;
                let w = rows.iter().map(Vec::len).max().unwrap_or(0) as u32;
                if h == 0 || w == 0 {
                    return Ok([r - 1, c - 1, r - 1, c - 1]);
                }
                if u64::from(h) * u64::from(w) > MAX_CLIP_CELLS
                    || r + h - 1 > MAX_ROW
                    || c + w - 1 > MAX_COL
                {
                    return Err("tooLarge".into());
                }
                for (i, row) in rows.iter().enumerate() {
                    for (j, field) in row.iter().enumerate() {
                        let (pr, pc) = (r + i as u32, c + j as u32);
                        let put = match s.typed(sheet, pr, pc, field) {
                            Ok(p) => p,
                            // Fórmula que não analisa: entra como texto.
                            Err(_) => Put {
                                r: pr,
                                c: pc,
                                input: Input::Text(field.clone()),
                                format: None,
                            },
                        };
                        puts.push(put);
                    }
                }
                (h, w)
            }
        };
        s.puts(sheet, puts)?;
        Ok([r - 1, c - 1, r + h - 2, c + w - 2])
    })
    .await
}

/// Caminho para gravar: o do documento ou o escolhido no diálogo (padrão:
/// Downloads; R8). `None`: a pessoa cancelou. Num `.csv` ainda não
/// confirmado nesta janela, devolve o erro `csvConfirm` e guarda o caminho:
/// a interface avisa da perda e chama de novo com `csv_ok` (R26).
async fn save_impl(
    webview: Webview,
    ask: bool,
    sheet: usize,
    csv_ok: bool,
    force: bool,
) -> CmdResult<Option<String>> {
    let (path, title, pending) = run(&webview, move |s| {
        // Um salvar sem confirmação esquece o aviso deixado sem resposta.
        let pending = s.csv_pending.take().filter(|_| csv_ok);
        Ok((s.path.clone(), s.title.clone(), pending))
    })
    .await?;
    let app = webview.app_handle().clone();
    if locked(&app) {
        return Err("locked".into());
    }
    let current_csv = path.as_deref().is_some_and(is_csv);
    let target = match pending.or(path.filter(|_| !ask)) {
        Some(p) => p,
        None => {
            let label = webview.label().to_string();
            let dir = path_dir(&app, &webview, ask).await;
            let app = app.clone();
            let picked = tauri::async_runtime::spawn_blocking(move || {
                let xlsx = (tr("Planilha do Excel"), "xlsx");
                let csv = (tr("CSV UTF-8 (só os valores da aba atual)"), "csv");
                // O formato atual vem primeiro (é o filtro escolhido).
                let (first, second) = if current_csv {
                    (csv, xlsx)
                } else {
                    (xlsx, csv)
                };
                let mut dialog = app
                    .dialog()
                    .file()
                    .add_filter(first.0, &[first.1])
                    .add_filter(second.0, &[second.1])
                    .set_file_name(format!("{title}.{}", first.1))
                    .set_directory(dir);
                if let Some(w) = app.get_webview_window(&label) {
                    dialog = dialog.set_parent(&w);
                }
                dialog.blocking_save_file().and_then(|p| p.into_path().ok())
            })
            .await
            .map_err(|e| format!("io:{e}"))?;
            let Some(mut p) = picked else {
                return Ok(None);
            };
            if !is_sheet_file(&p) {
                let mut s = p.into_os_string();
                s.push(if current_csv { ".csv" } else { ".xlsx" });
                p = PathBuf::from(s);
                // O diálogo só confirmou o nome digitado; o completado que
                // já existe não é sobrescrito sem perguntar.
                if p.exists() {
                    return Err("exists".into());
                }
            }
            p
        }
    };
    // O app pode ter sido bloqueado com o diálogo aberto.
    if locked(&app) {
        return Err("locked".into());
    }
    let shown = target.display().to_string();
    run(&webview, move |s| {
        // Mudou no disco desde a abertura ou a última gravação. No "Salvar
        // como" o diálogo já confirmou a troca do arquivo escolhido.
        let same = !ask
            && s.path
                .as_deref()
                .is_some_and(|p| canonical(p) == canonical(&target));
        if same && !force {
            if let (Some(before), Some(now)) = (s.mtime, mtime_of(&target)) {
                if before != now {
                    return Err("changedOnDisk".into());
                }
            }
        }
        if is_csv(&target) && !csv_ok && s.csv_confirmed != Some((target.clone(), sheet)) {
            s.csv_pending = Some(target);
            return Err("csvConfirm".into());
        }
        s.save_to(&target, sheet)
    })
    .await?;
    Ok(Some(shown))
}

/// Pasta do diálogo: a do arquivo (Salvar como) ou Downloads.
async fn path_dir(app: &AppHandle, webview: &Webview, ask: bool) -> PathBuf {
    if ask {
        if let Ok(Some(p)) = run(webview, |s| Ok(s.path.clone())).await {
            if let Some(dir) = p.parent() {
                return dir.to_path_buf();
            }
        }
    }
    crate::downloads::downloads_dir(app)
}

#[tauri::command]
/// `force`: grava mesmo que o arquivo tenha mudado no disco desde a
/// abertura (senão, erro `changedOnDisk`).
pub async fn sheet_save(
    webview: Webview,
    sheet: usize,
    csv_ok: bool,
    force: Option<bool>,
) -> CmdResult<Option<String>> {
    save_impl(webview, false, sheet, csv_ok, force.unwrap_or(false)).await
}

#[tauri::command]
pub async fn sheet_save_as(webview: Webview, sheet: usize) -> CmdResult<Option<String>> {
    save_impl(webview, true, sheet, false, false).await
}

/// A pessoa respondeu "Cancelar" à pergunta (ou o salvar não foi até o
/// fim): a saída do app em andamento para (R15).
#[tauri::command]
pub async fn sheet_cancel_close(webview: Webview) -> CmdResult<()> {
    QUITTING.store(false, Ordering::SeqCst);
    // A interface respondeu: o próximo X volta a passar por ela.
    if let Some(e) = docs().as_mut().and_then(|m| m.get_mut(webview.label())) {
        e.asked = None;
    }
    Ok(())
}

/// Fecha a janela; sem `discard`, só fecha se não houver mudanças (senão
/// pergunta de novo).
#[tauri::command]
pub async fn sheet_close(webview: Webview, discard: bool) -> CmdResult<()> {
    let label = webview.label().to_string();
    let app = webview.app_handle().clone();
    let modified = docs()
        .as_ref()
        .and_then(|m| m.get(&label))
        .is_some_and(|e| e.modified);
    if modified && !discard {
        let _ = app.emit_to(&label, ASK_CLOSE, ());
        return Ok(());
    }
    // Gravação fora do Nextcloud: pergunta antes, mesmo descartando o resto
    // (spec 51, R21).
    if crate::cloud_work::label_unsent(&app, &label) {
        let _ = app.emit_to(&label, crate::cloud_work::UNSENT_EVENT, ());
        return Ok(());
    }
    if let Some(w) = app.get_webview_window(&label) {
        w.destroy().map_err(|e| format!("io:{e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_round_trip() {
        let rows = parse_tsv("a\tb\r\n\"x\ty\"\t\"he said \"\"hi\"\"\"\r\n\"line1\nline2\"\t3\r\n");
        assert_eq!(
            rows,
            vec![
                vec!["a".to_string(), "b".into()],
                vec!["x\ty".into(), "he said \"hi\"".into()],
                vec!["line1\nline2".into(), "3".into()],
            ]
        );
        assert_eq!(tsv_field("x\ty"), "\"x\ty\"");
        assert_eq!(tsv_field("plain"), "plain");
        assert_eq!(parse_tsv("1\t2"), vec![vec!["1".to_string(), "2".into()]]);
        assert_eq!(
            parse_tsv("a\t\tb\n"),
            vec![vec!["a".to_string(), "".into(), "b".into()]]
        );
    }

    #[test]
    fn format_in_reads_nulls() {
        let f: FormatIn = serde_json::from_str(
            r##"{"b":true,"color":null,"fill":"#ff0000","h":"center","numFmt":"0%"}"##,
        )
        .unwrap();
        let c = f.change().unwrap();
        assert_eq!(c.bold, Some(true));
        assert_eq!(c.color, Some(None));
        assert_eq!(c.fill, Some(Some(0xff0000)));
        assert_eq!(c.horizontal, Some(Some(HAlign::Center)));
        assert_eq!(c.vertical, None);
        assert_eq!(c.num_fmt.as_deref(), Some("0%"));
    }

    fn put(r: u32, c: u32, input: Input) -> Vec<Put> {
        vec![Put {
            r,
            c,
            input,
            format: None,
        }]
    }

    /// Desfazer rápido e por reconstrução, refazer e o ponto da gravação.
    #[test]
    fn undo_redo_and_saved_point() {
        let bytes = blank_xlsx("Planilha1");
        let wb = Workbook::open(bytes.clone()).unwrap();
        let mut d = Doc::new(wb, Locale::PtBr, bytes);
        assert!(!d.modified());
        d.puts(0, put(1, 1, Input::Number(2.0))).unwrap();
        d.puts(0, put(2, 1, Input::Formula("A1*3".into()))).unwrap();
        assert!(d.undo[1].is_some(), "valor e fórmula desfazem na hora");
        d.act(Act::Struct(0, StructOp::InsertRows, 1, 1), None)
            .unwrap();
        assert_eq!(d.wb.input_of(0, 3, 1), Some(Input::Formula("A2*3".into())));
        let saved = d.wb.save().unwrap();
        d.saved(saved);
        assert!(!d.modified());
        d.act(Act::AddTab("Dados".into()), None).unwrap();
        assert!(d.modified());
        // Desfaz a aba (reconstrução a partir da gravação) e a inserção
        // (reconstrução a partir do início).
        assert!(d.undo().unwrap());
        assert!(!d.modified());
        assert_eq!(d.wb.sheet_count(), 1);
        assert!(d.undo().unwrap());
        assert_eq!(d.wb.input_of(0, 2, 1), Some(Input::Formula("A1*3".into())));
        assert!(d.undo().unwrap());
        assert_eq!(d.wb.input_of(0, 2, 1), Some(Input::Clear));
        assert_eq!(
            d.wb.cell(0, 1, 1).map(|v| v.value),
            Some(CellValue::Number(2.0))
        );
        // Refaz tudo.
        while d.redo().unwrap() {}
        assert_eq!(d.wb.sheet_count(), 2);
        assert_eq!(d.wb.input_of(0, 3, 1), Some(Input::Formula("A2*3".into())));
        // Ação nova depois de desfazer abaixo da gravação: o estado gravado
        // some do histórico.
        d.undo().unwrap();
        d.undo().unwrap();
        d.puts(0, put(5, 5, Input::Text("x".into()))).unwrap();
        assert!(d.modified());
        assert_eq!(d.bases.len(), 1);
        assert!(!d.redo().unwrap());
    }

    /// Spec 45, R11 e R12: derramada recusa; apagar a origem e desfazer e
    /// refazer restauram a fórmula e a área.
    #[test]
    fn spilled_area_follows_undo_and_redo() {
        let bytes = blank_xlsx("Planilha1");
        let wb = Workbook::open(bytes.clone()).unwrap();
        let mut d = Doc::new(wb, Locale::PtBr, bytes);
        d.puts(0, put(1, 1, Input::Formula("_xlfn.SEQUENCE(3)".into())))
            .unwrap();
        fn shown(d: &Doc, r: u32) -> Option<f64> {
            match d.wb.cell(0, r, 1).map(|v| v.value) {
                Some(CellValue::Number(n)) => Some(n),
                _ => None,
            }
        }
        assert_eq!(shown(&d, 3), Some(3.0));
        assert_eq!(
            d.puts(0, put(2, 1, Input::Number(9.0))),
            Err("blocked.spill".to_string())
        );
        assert_eq!(shown(&d, 2), Some(2.0));
        d.puts(0, put(1, 1, Input::Clear)).unwrap();
        assert_eq!(shown(&d, 3), None);
        assert!(d.undo().unwrap());
        assert_eq!(shown(&d, 3), Some(3.0));
        assert!(d.redo().unwrap());
        assert_eq!(shown(&d, 2), None);
        // Colar por cima da origem e da área (a área sai antes) e desfazer.
        assert!(d.undo().unwrap());
        let puts = vec![
            Put {
                r: 1,
                c: 1,
                input: Input::Number(7.0),
                format: None,
            },
            Put {
                r: 2,
                c: 1,
                input: Input::Clear,
                format: None,
            },
        ];
        d.puts(0, puts).unwrap();
        assert_eq!(shown(&d, 3), None);
        assert!(d.undo().unwrap());
        assert_eq!(shown(&d, 2), Some(2.0));
        assert_eq!(shown(&d, 3), Some(3.0));
    }

    #[test]
    fn failed_paste_leaves_nothing_behind() {
        let bytes = blank_xlsx("Planilha1");
        let wb = Workbook::open(bytes.clone()).unwrap();
        let mut d = Doc::new(wb, Locale::En, bytes);
        let mut puts = put(1, 1, Input::Number(1.0));
        puts.push(Put {
            r: 1,
            c: 2,
            input: Input::Text("y".repeat(40_000)),
            format: None,
        });
        assert_eq!(d.puts(0, puts), Err("tooLong".to_string()));
        assert_eq!(d.wb.input_of(0, 1, 1), Some(Input::Clear));
        assert_eq!(d.cursor, 0);
    }

    #[test]
    fn long_history_keeps_undo_down_to_the_last_save() {
        let bytes = blank_xlsx("Planilha1");
        let wb = Workbook::open(bytes.clone()).unwrap();
        let mut d = Doc::new(wb, Locale::En, bytes);
        d.act(Act::AddTab("B".into()), None).unwrap();
        let saved = d.wb.save().unwrap();
        d.saved(saved);
        for i in 0..MAX_HISTORY as u32 {
            d.puts(0, put(1, 1, Input::Number(f64::from(i)))).unwrap();
        }
        assert_eq!(d.history.len(), MAX_HISTORY);
        assert!(d.bases.len() <= MAX_HISTORY / CHECKPOINT_EVERY + 2);
        while d.undo().unwrap() {}
        assert!(!d.modified());
        assert_eq!(d.wb.sheet_count(), 2);
        assert_eq!(d.wb.input_of(0, 1, 1), Some(Input::Clear));
    }
}

#[cfg(test)]
mod path_tests {
    use super::{files_in_args, is_csv, is_sheet_file, plain_path, sheet_name_of};
    use std::path::{Path, PathBuf};

    #[test]
    fn files_from_the_command_line() {
        let cwd = Path::new("pasta");
        let args: Vec<String> = [
            "papeo.exe",
            "--hidden",
            "a.xlsx",
            "b.txt",
            "sub/c.CSV",
            "-x.csv",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            files_in_args(&args, cwd),
            vec![cwd.join("a.xlsx"), cwd.join("sub/c.CSV")]
        );
        // Só o programa: nada; caminho absoluto fica como está.
        assert!(files_in_args(&args[..1], cwd).is_empty());
        let abs = std::env::temp_dir().join("x.xlsx");
        let args = vec!["papeo".to_string(), abs.display().to_string()];
        assert_eq!(files_in_args(&args, cwd), vec![abs]);
    }

    #[test]
    fn csv_files_and_sheet_names() {
        assert!(is_csv(Path::new("a.CSV")) && is_sheet_file(Path::new("a.csv")));
        assert!(is_sheet_file(Path::new("a.xlsx")) && !is_sheet_file(Path::new("a.xls")));
        assert!(!is_sheet_file(Path::new("csv")));
        assert_eq!(sheet_name_of("vendas: 2026/11"), "vendas_ 2026_11");
        assert_eq!(sheet_name_of(&"x".repeat(40)).len(), 31);
        assert_eq!(sheet_name_of("'a'"), "a");
        assert_eq!(sheet_name_of("History"), "Planilha1");
        assert_eq!(sheet_name_of("  "), "Planilha1");
    }

    #[test]
    fn verbatim_prefix_is_removed() {
        let p = |s: &str| plain_path(PathBuf::from(s)).display().to_string();
        assert_eq!(p(r"\\?\C:\Users\Ana\a.xlsx"), r"C:\Users\Ana\a.xlsx");
        assert_eq!(p(r"\\?\UNC\srv\share\a.xlsx"), r"\\srv\share\a.xlsx");
        assert_eq!(p(r"C:\a.xlsx"), r"C:\a.xlsx");
    }
}
