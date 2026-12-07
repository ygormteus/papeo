//! Documentos de texto (spec 50): uma janela `writer-<n>` por documento.
//!
//! O `Document` do `papeo-office` é `Send`: cada janela guarda o seu num
//! `Mutex` próprio. O registro `rótulo → sessão` tem lock próprio, nunca
//! segurado junto do `AppState::lock()`, do lock de uma sessão nem durante
//! chamadas de janela. O documento aberto fica imutável; a interface manda
//! a edição inteira (`writer_apply`) e salvar grava "original + edição".
//! Fechar a janela solta a sessão (R27).

use crate::state::{AppState, MAIN_WINDOW};
use papeo_core::i18n::tr;
use papeo_office::docx::layout::{to_pdf, FontBook, PdfOptions};
use papeo_office::docx::{
    self, Align, Block, BreakKind, Document, Edit, EditBlock, EditCell, EditInline, EditPara,
    EditRow, EditTable, Inline, KeptKind, LineRule, LinkTarget, ListRef, Lock, MarkKind, NoteKind,
    ParaFmt, RevKind, RunFmt, VMerge, VertAlign,
};
use papeo_office::{Error, MAX_UNCOMPRESSED};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Instant, SystemTime};
use tauri::{
    AppHandle, DragDropEvent, Emitter, Manager, Webview, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

/// Rótulo das janelas (e das webviews, capability `writer`).
pub const PREFIX: &str = "writer-";
/// Pede à interface a pergunta Salvar/Descartar/Cancelar (R16).
pub const ASK_CLOSE: &str = "writer-ask-close";

type CmdResult<T> = Result<T, String>;

/// Anexo aberto para ver (R19, Windows): o temporário fica com a janela.
struct Source {
    service_id: String,
    temp: PathBuf,
    name: String,
    saved: Option<PathBuf>,
}

struct Session {
    doc: Document,
    /// Edição atual (`None`: nada mudou desde a abertura).
    edit: Option<Edit>,
    /// Imagens inseridas na sessão (`new:<n>`).
    images: Vec<Vec<u8>>,
    modified: bool,
    path: Option<PathBuf>,
    /// Data do arquivo na abertura ou na última gravação (R17).
    mtime: Option<SystemTime>,
    title: String,
    /// Veio de um anexo: a cópia gravada é marcada como vinda da internet.
    internet: bool,
    /// Modo leitura (anexo no Windows, R19) até "Editar".
    read_only: bool,
    source: Option<Source>,
    /// Último PDF exportado (R18): o único que `writer_open_export` abre.
    exported: Option<PathBuf>,
}

struct Entry {
    session: Arc<Mutex<Session>>,
    modified: bool,
    path: Option<PathBuf>,
    /// Veio de um anexo: "Esqueci o PIN" fecha a janela.
    attachment: bool,
    /// Temporário do anexo visto (R19): some com a janela, sem precisar do
    /// lock da sessão na thread principal.
    temp: Option<PathBuf>,
    asked: Option<Instant>,
    shown_title: String,
}

static DOCS: Mutex<Option<HashMap<String, Entry>>> = Mutex::new(None);
/// Caminhos sendo abertos agora (duas aberturas do mesmo arquivo ao mesmo
/// tempo dariam duas janelas editando o mesmo arquivo).
static OPENING: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
static SEQ: AtomicU64 = AtomicU64::new(0);
/// Janelas escondidas pelo bloqueio (R24).
static HIDDEN: AtomicBool = AtomicBool::new(false);

fn docs() -> MutexGuard<'static, Option<HashMap<String, Entry>>> {
    DOCS.lock().unwrap_or_else(|e| e.into_inner())
}

fn lock_session(s: &Mutex<Session>) -> MutexGuard<'_, Session> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

fn labels() -> Vec<String> {
    let mut v: Vec<String> = docs()
        .as_ref()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Documentos abertos e se têm mudanças não salvas.
pub(crate) fn labels_snapshot() -> Vec<(String, bool)> {
    let mut v: Vec<(String, bool)> = docs()
        .as_ref()
        .map(|m| m.iter().map(|(l, e)| (l.clone(), e.modified)).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// Janelas de documento abertas (tema, proteção de tela, bloqueio).
pub fn windows(app: &AppHandle) -> Vec<WebviewWindow> {
    labels()
        .iter()
        .filter_map(|l| app.get_webview_window(l))
        .collect()
}

fn locked(app: &AppHandle) -> bool {
    app.state::<AppState>().lock().locked
}

fn session_of(label: &str) -> CmdResult<Arc<Mutex<Session>>> {
    docs()
        .as_ref()
        .and_then(|m| m.get(label))
        .map(|e| e.session.clone())
        .ok_or_else(|| "io:closed".to_string())
}

/// Código do erro para a interface (`sheetError` traduz).
fn code(e: &Error) -> String {
    match e {
        Error::NotDocx | Error::NotXlsx => "notDocx".into(),
        Error::OldWord => "oldWord".into(),
        Error::MacroEnabled => "macro".into(),
        Error::Encrypted => "encrypted".into(),
        Error::TooLarge => "tooLarge".into(),
        Error::Corrupt(_) => "corrupt".into(),
        Error::BadEdit(why) => format!("badEdit:{why}"),
        other => format!("io:{other}"),
    }
}

pub fn is_docx(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("docx"))
}

/// Nome escolhido no diálogo sem a extensão: acrescenta-a (`a.txt` vira
/// `a.txt.pdf`). O diálogo confirmou a troca do nome digitado, não deste;
/// se o novo já existe, recusa com `exists` em vez de sobrescrever.
fn with_extension(path: PathBuf, ext: &str) -> CmdResult<PathBuf> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
    {
        return Ok(path);
    }
    let mut s = path.into_os_string();
    s.push(".");
    s.push(ext);
    let path = PathBuf::from(s);
    if path.exists() {
        return Err("exists".into());
    }
    Ok(path)
}

fn title_of(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| tr("Documento1").to_string())
}

fn mtime_of(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn canonical(path: &Path) -> PathBuf {
    crate::sheets::plain_path(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
}

/// Atualiza "modificado" e o título da janela pelo estado da sessão.
fn publish(app: &AppHandle, label: &str, (modified, path, title): (bool, Option<PathBuf>, String)) {
    let title = if modified {
        format!("{title} •")
    } else {
        title
    };
    let (changed, moved) = {
        let mut docs = docs();
        match docs.as_mut().and_then(|m| m.get_mut(label)) {
            Some(e) => {
                e.modified = modified;
                let moved = e.path != path;
                e.path = path;
                let changed = e.shown_title != title;
                e.shown_title = title.clone();
                (changed, moved)
            }
            None => (false, false),
        }
    };
    if moved {
        // Outro arquivo na janela: a faixa do Nextcloud relê (spec 51).
        crate::cloud_work::refresh_bars(app);
    }
    if changed {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.set_title(&title);
        }
    }
}

// ------------------------------------------------------- abrir e janelas

/// Abre o documento e cria a janela (fora de qualquer lock). Bloqueante:
/// chamar fora da thread principal.
fn start(app: &AppHandle, session: Session) -> CmdResult<()> {
    if locked(app) {
        return Err("locked".into());
    }
    let label = format!("{PREFIX}{}", SEQ.fetch_add(1, Ordering::SeqCst) + 1);
    let title = session.title.clone();
    let attachment = session.internet;
    let path = session.path.clone();
    let temp = session.source.as_ref().map(|s| s.temp.clone());
    // Anexo que terminou de abrir com o app já bloqueado: descartado.
    if attachment && locked(app) {
        return Err("locked".into());
    }
    docs().get_or_insert_with(HashMap::new).insert(
        label.clone(),
        Entry {
            session: Arc::new(Mutex::new(session)),
            modified: false,
            path,
            attachment,
            temp,
            asked: None,
            shown_title: title.clone(),
        },
    );
    if let Err(e) = build_window(app, &label, &title) {
        let gone = docs().as_mut().and_then(|m| m.remove(&label));
        drop(gone);
        return Err(format!("io:{e}"));
    }
    Ok(())
}

fn new_session(doc: Document, path: Option<PathBuf>, title: String, internet: bool) -> Session {
    Session {
        doc,
        edit: None,
        images: Vec::new(),
        modified: false,
        mtime: path.as_deref().and_then(mtime_of),
        path,
        title,
        internet,
        read_only: false,
        source: None,
        exported: None,
    }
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
        .initialization_script(crate::lang::view_script("writer"))
        .title(title)
        .inner_size(1000.0, 780.0)
        .min_inner_size(480.0, 360.0)
        .content_protected(protected)
        .theme(crate::window_theme(appearance))
        .visible(!HIDDEN.load(Ordering::SeqCst) && !locked(app))
        .build()?;
    let handle = app.clone();
    let label = label.to_string();
    window.on_window_event(move |event| on_event(&handle, &label, event));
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
            crate::sheets::stop_quit();
            // A interface manda a última edição e decide entre fechar e
            // perguntar. Sem resposta, o segundo clique em poucos segundos
            // fecha o que não mudou.
            let ask = {
                let mut docs = docs();
                match docs.as_mut().and_then(|m| m.get_mut(label)) {
                    Some(e) => {
                        let recent = e.asked.is_some_and(|t| t.elapsed().as_secs() < 5);
                        let ask = e.modified || !recent;
                        if ask {
                            e.asked = Some(Instant::now());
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
            if let Some(path) = gone.as_ref().and_then(|e| e.path.clone()) {
                crate::cloud_work::closed(app, &path);
            }
            // O temporário do anexo visto (R19) some com a janela.
            if let Some(t) = gone.and_then(|e| e.temp) {
                crate::attachment::remove_temp(app, &t);
            }
            crate::sheets::continue_quit_if_quitting(app);
        }
        WindowEvent::Focused(focused) => {
            let state = app.state::<AppState>();
            let mut inner = state.lock();
            if *focused {
                inner.unfocused_since = None;
            } else if !inner.window_focused && inner.unfocused_since.is_none() {
                inner.unfocused_since = Some(Instant::now());
            }
        }
        WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => {
            for path in paths.iter().cloned() {
                let app = app.clone();
                let label = label.to_string();
                tauri::async_runtime::spawn_blocking(move || {
                    if let Err(e) = crate::sheets::open_dropped(&app, path) {
                        let _ = app.emit_to(&label, crate::sheets::SHEET_ERROR, e);
                    }
                });
            }
        }
        _ => {}
    }
}

/// Abre o `.docx`; se já está aberto, traz a janela dele. Bloqueante.
pub(crate) fn open_path(app: &AppHandle, path: PathBuf) -> CmdResult<()> {
    if locked(app) {
        return Err("locked".into());
    }
    let canon = canonical(&path);
    let reserve = |set: &mut Option<HashSet<PathBuf>>| {
        set.get_or_insert_with(HashSet::new).insert(canon.clone())
    };
    if !reserve(&mut OPENING.lock().unwrap_or_else(|e| e.into_inner())) {
        // A mesma abertura já está em andamento: ela traz a janela.
        return Ok(());
    }
    let result = open_new(app, &path, &canon);
    if let Some(set) = OPENING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        set.remove(&canon);
    }
    result
}

fn open_new(app: &AppHandle, path: &Path, canon: &Path) -> CmdResult<()> {
    let canon = canon.to_path_buf();
    let paths: Vec<(String, PathBuf)> = docs()
        .as_ref()
        .map(|m| {
            m.iter()
                .filter_map(|(l, e)| e.path.clone().map(|p| (l.clone(), p)))
                .collect()
        })
        .unwrap_or_default();
    if let Some((label, _)) = paths.into_iter().find(|(_, p)| canonical(p) == canon) {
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
    if len > MAX_UNCOMPRESSED {
        return Err("tooLarge".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("io:{e}"))?;
    let doc = Document::open(bytes).map_err(|e| code(&e))?;
    let session = new_session(doc, Some(canon.clone()), title_of(path), false);
    start(app, session)?;
    crate::docs::touch(app, &canon);
    Ok(())
}

fn attachment_title(file_name: &str) -> String {
    Path::new(file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| tr("Documento1").to_string())
}

/// Anexo aberto para editar (R19): sem caminho (a primeira gravação pede o
/// local) e marcado como vindo da internet. Bloqueante.
pub(crate) fn open_attachment(app: &AppHandle, bytes: Vec<u8>, file_name: &str) -> CmdResult<()> {
    if bytes.len() as u64 > MAX_UNCOMPRESSED {
        return Err("tooLarge".into());
    }
    let doc = Document::open(bytes).map_err(|e| code(&e))?;
    let session = new_session(doc, None, attachment_title(file_name), true);
    start(app, session)
}

/// Anexo para ver (R19, Windows): modo leitura, com "Editar", "Salvar nos
/// downloads" e "Abrir no app". O temporário fica com a janela.
pub(crate) fn view_attachment(
    app: &AppHandle,
    service_id: &str,
    temp: PathBuf,
    file_name: &str,
) -> CmdResult<()> {
    let bytes = std::fs::read(&temp).map_err(|e| format!("io:{e}"))?;
    if bytes.len() as u64 > MAX_UNCOMPRESSED {
        return Err("tooLarge".into());
    }
    let doc = Document::open(bytes).map_err(|e| code(&e))?;
    let mut session = new_session(doc, None, attachment_title(file_name), true);
    session.read_only = true;
    session.source = Some(Source {
        service_id: service_id.to_string(),
        temp,
        name: file_name.to_string(),
        saved: None,
    });
    start(app, session)
}

/// Troca de idioma: textos da interface.
pub fn relabel(app: &AppHandle) {
    let script = crate::lang::set_script();
    for w in windows(app) {
        let _ = w.eval(&script);
    }
}

/// Bloqueio (R24): esconde as janelas e as mostra de volta.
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

/// Arquivo aberto na janela (sem caminho: documento novo ou anexo).
pub(crate) fn path_of(label: &str) -> Option<PathBuf> {
    docs().as_ref()?.get(label)?.path.clone()
}

/// "Esqueci o PIN": fecha, sem perguntar, os documentos vindos de anexos.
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

/// A janela principal sumiu: os documentos não seguram o app aberto.
pub fn close_all(app: &AppHandle) {
    for w in windows(app) {
        let _ = w.destroy();
    }
}

/// Roda `f` com a sessão da janela, fora do executor assíncrono.
async fn with<T: Send + 'static>(
    webview: &Webview,
    f: impl FnOnce(&AppHandle, &str, &mut Session) -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    let app = webview.app_handle().clone();
    let label = webview.label().to_string();
    let session = session_of(&label)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (out, shown) = {
            let mut s = lock_session(&session);
            let out = f(&app, &label, &mut s);
            (out, (s.modified, s.path.clone(), s.title.clone()))
        };
        // Método de janela (título) só depois de soltar a sessão.
        publish(&app, &label, shown);
        out
    })
    .await
    .map_err(|e| format!("io:{e}"))?
}

// ------------------------------------------------------------------ modelo

#[derive(Serialize, Deserialize, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct RunOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<u32>,
    #[serde(skip_serializing_if = "is_false")]
    bold: bool,
    #[serde(skip_serializing_if = "is_false")]
    italic: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    underline: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    strike: bool,
    #[serde(skip_serializing_if = "is_false")]
    dstrike: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    highlight: Option<String>,
    /// `0` normal, `1` sobrescrito, `2` subscrito.
    #[serde(skip_serializing_if = "is_zero")]
    vert: u8,
    #[serde(skip_serializing_if = "is_false")]
    caps: bool,
    #[serde(skip_serializing_if = "is_false")]
    small_caps: bool,
    #[serde(skip_serializing_if = "is_false")]
    hidden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    lang: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    style: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(v: &u8) -> bool {
    *v == 0
}

impl From<&RunFmt> for RunOut {
    fn from(f: &RunFmt) -> RunOut {
        RunOut {
            font: f.font.clone(),
            size: f.size,
            bold: f.bold,
            italic: f.italic,
            underline: f.underline.clone(),
            strike: f.strike,
            dstrike: f.double_strike,
            color: f.color.clone(),
            highlight: f.highlight.clone(),
            vert: match f.vert {
                VertAlign::Baseline => 0,
                VertAlign::Super => 1,
                VertAlign::Sub => 2,
            },
            caps: f.caps,
            small_caps: f.small_caps,
            hidden: f.hidden,
            lang: f.lang.clone(),
            style: f.style.clone(),
        }
    }
}

impl From<&RunOut> for RunFmt {
    fn from(f: &RunOut) -> RunFmt {
        RunFmt {
            font: f.font.clone(),
            size: f.size,
            bold: f.bold,
            italic: f.italic,
            underline: f.underline.clone(),
            strike: f.strike,
            double_strike: f.dstrike,
            color: f.color.clone(),
            highlight: f.highlight.clone(),
            vert: match f.vert {
                1 => VertAlign::Super,
                2 => VertAlign::Sub,
                _ => VertAlign::Baseline,
            },
            caps: f.caps,
            small_caps: f.small_caps,
            hidden: f.hidden,
            lang: f.lang.clone(),
            style: f.style.clone(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ParaOut {
    /// `0` esquerda, `1` centro, `2` direita, `3` justificado.
    align: u8,
    ind_left: i32,
    ind_right: i32,
    ind_first: i32,
    before: u32,
    after: u32,
    /// Altura e regra (`0` múltiplo de 240, `1` no mínimo, `2` exata).
    line: Option<(u32, u8)>,
    keep_next: bool,
    keep_lines: bool,
    page_break_before: bool,
    widow_control: bool,
    outline: Option<u8>,
    shading: Option<String>,
    bidi: bool,
}

impl From<&ParaFmt> for ParaOut {
    fn from(f: &ParaFmt) -> ParaOut {
        ParaOut {
            align: match f.align {
                Align::Left => 0,
                Align::Center => 1,
                Align::Right => 2,
                Align::Justify => 3,
            },
            ind_left: f.ind_left,
            ind_right: f.ind_right,
            ind_first: f.ind_first,
            before: f.space_before,
            after: f.space_after,
            line: f.line.map(|(v, r)| {
                (
                    v,
                    match r {
                        LineRule::Auto => 0,
                        LineRule::AtLeast => 1,
                        LineRule::Exact => 2,
                    },
                )
            }),
            keep_next: f.keep_next,
            keep_lines: f.keep_lines,
            page_break_before: f.page_break_before,
            widow_control: f.widow_control,
            outline: f.outline,
            shading: f.shading.clone(),
            bidi: f.bidi,
        }
    }
}

impl From<&ParaOut> for ParaFmt {
    fn from(f: &ParaOut) -> ParaFmt {
        ParaFmt {
            align: match f.align {
                1 => Align::Center,
                2 => Align::Right,
                3 => Align::Justify,
                _ => Align::Left,
            },
            ind_left: f.ind_left,
            ind_right: f.ind_right,
            ind_first: f.ind_first,
            space_before: f.before,
            space_after: f.after,
            line: f.line.map(|(v, r)| {
                (
                    v,
                    match r {
                        1 => LineRule::AtLeast,
                        2 => LineRule::Exact,
                        _ => LineRule::Auto,
                    },
                )
            }),
            keep_next: f.keep_next,
            keep_lines: f.keep_lines,
            page_break_before: f.page_break_before,
            widow_control: f.widow_control,
            outline: f.outline,
            shading: f.shading.clone(),
            bidi: f.bidi,
        }
    }
}

type Src = [usize; 2];

fn src(s: &std::ops::Range<usize>) -> Src {
    [s.start, s.end]
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "t")]
pub enum InlineOut {
    Text {
        text: String,
        f: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        link: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        rev: Option<RevOut>,
        src: Src,
    },
    Tab {
        f: usize,
        src: Src,
    },
    Br {
        kind: &'static str,
        src: Src,
    },
    Img {
        part: String,
        w: u64,
        h: u64,
        floating: bool,
        alt: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        link: Option<u32>,
        src: Src,
    },
    Note {
        foot: bool,
        id: i64,
        number: u32,
        f: usize,
        src: Src,
    },
    Comment {
        id: i64,
        src: Src,
    },
    Mark {
        kind: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<i64>,
        /// Nome do início de marcador, alvo dos links internos (R21).
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        src: Src,
    },
    Kept {
        kind: String,
        text: String,
        f: usize,
        src: Src,
    },
}

#[derive(Serialize)]
pub struct RevOut {
    insert: bool,
    author: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListOut {
    num_id: u32,
    level: u8,
    label: String,
    bullet: bool,
    f: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BorderOut {
    style: String,
    size: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BordersOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    top: Option<BorderOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    left: Option<BorderOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bottom: Option<BorderOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    right: Option<BorderOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    inside_h: Option<BorderOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    inside_v: Option<BorderOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CellOut {
    src: Src,
    span: u32,
    /// `0` sem mescla, `1` começa, `2` continua.
    v_merge: u8,
    row_span: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shading: Option<String>,
    borders: BordersOut,
    /// `0` em cima, `1` no meio, `2` embaixo.
    v_align: u8,
    blocks: Vec<BlockOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RowOut {
    src: Src,
    header: bool,
    cant_split: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    height: Option<(u32, bool)>,
    grid_before: u32,
    cells: Vec<CellOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "t")]
pub enum BlockOut {
    P {
        id: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        style: Option<String>,
        fmt: Box<ParaOut>,
        mark: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        list: Option<ListOut>,
        items: Vec<InlineOut>,
        #[serde(skip_serializing_if = "Option::is_none")]
        lock: Option<&'static str>,
        /// Termina uma seção (a quebra aparece como linha marcada).
        section: bool,
    },
    Table {
        id: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        style: Option<String>,
        grid: Vec<u32>,
        borders: Box<BordersOut>,
        align: u8,
        indent: i32,
        rows: Vec<RowOut>,
        #[serde(skip_serializing_if = "Option::is_none")]
        lock: Option<&'static str>,
    },
    Kept {
        id: u32,
        kind: String,
        blocks: Vec<BlockOut>,
    },
}

/// Formatações de trecho sem repetição: os itens apontam pelo índice.
#[derive(Default)]
struct Fmts {
    list: Vec<RunOut>,
    index: HashMap<String, usize>,
}

impl Fmts {
    fn id(&mut self, f: &RunFmt) -> usize {
        let out = RunOut::from(f);
        let key = serde_json::to_string(&out).unwrap_or_default();
        if let Some(i) = self.index.get(&key) {
            return *i;
        }
        self.list.push(out);
        self.index.insert(key, self.list.len() - 1);
        self.list.len() - 1
    }
}

fn kept_name(k: &KeptKind) -> String {
    match k {
        KeptKind::Field(instr) => format!("field:{instr}"),
        KeptKind::ContentControl => "contentControl".into(),
        KeptKind::TextBox => "textBox".into(),
        KeptKind::Shape => "shape".into(),
        KeptKind::Chart => "chart".into(),
        KeptKind::SmartArt => "smartArt".into(),
        KeptKind::Equation => "equation".into(),
        KeptKind::Object => "object".into(),
        KeptKind::LinkedImage => "linkedImage".into(),
        KeptKind::Embedded => "embedded".into(),
        KeptKind::SubDocument => "subDocument".into(),
        KeptKind::Unknown(n) => format!("unknown:{n}"),
        KeptKind::Hidden(n) => format!("hidden:{n}"),
    }
}

fn lock_name(l: Option<Lock>) -> Option<&'static str> {
    l.map(|l| match l {
        Lock::Revision => "revision",
        Lock::Field => "field",
    })
}

fn border_out(b: &Option<docx::Border>) -> Option<BorderOut> {
    b.as_ref().map(|b| BorderOut {
        style: b.style.clone(),
        size: b.size,
        color: b.color.clone(),
    })
}

fn borders_out(b: &docx::Borders) -> BordersOut {
    BordersOut {
        top: border_out(&b.top),
        left: border_out(&b.left),
        bottom: border_out(&b.bottom),
        right: border_out(&b.right),
        inside_h: border_out(&b.inside_h),
        inside_v: border_out(&b.inside_v),
    }
}

fn blocks_out(blocks: &[Block], f: &mut Fmts) -> Vec<BlockOut> {
    blocks.iter().map(|b| block_out(b, f)).collect()
}

fn block_out(b: &Block, f: &mut Fmts) -> BlockOut {
    match b {
        Block::Paragraph(p) => BlockOut::P {
            id: p.id,
            style: p.style.clone(),
            fmt: Box::new(ParaOut::from(&p.fmt)),
            mark: f.id(&p.mark_fmt),
            list: p.list.as_ref().map(|l| ListOut {
                num_id: l.num_id,
                level: l.level,
                label: l.label.clone(),
                bullet: l.bullet,
                f: f.id(&l.fmt),
            }),
            items: p.items.iter().map(|i| inline_out(i, f)).collect(),
            lock: lock_name(p.lock),
            section: p.section_end.is_some(),
        },
        Block::Table(t) => BlockOut::Table {
            id: t.id,
            style: t.style.clone(),
            grid: t.grid.clone(),
            borders: Box::new(borders_out(&t.borders)),
            align: ParaOut::from(&ParaFmt {
                align: t.align,
                ..ParaFmt::default()
            })
            .align,
            indent: t.indent,
            lock: lock_name(t.lock),
            rows: t
                .rows
                .iter()
                .map(|r| RowOut {
                    src: src(&r.src),
                    header: r.header,
                    cant_split: r.cant_split,
                    height: r.height,
                    grid_before: r.grid_before,
                    cells: r
                        .cells
                        .iter()
                        .map(|c| CellOut {
                            src: src(&c.src),
                            span: c.grid_span,
                            v_merge: match c.v_merge {
                                VMerge::None => 0,
                                VMerge::Restart => 1,
                                VMerge::Continue => 2,
                            },
                            row_span: c.row_span,
                            width: c.width,
                            shading: c.shading.clone(),
                            borders: borders_out(&c.borders),
                            v_align: match c.v_align {
                                docx::CellAlign::Top => 0,
                                docx::CellAlign::Center => 1,
                                docx::CellAlign::Bottom => 2,
                            },
                            blocks: blocks_out(&c.blocks, f),
                        })
                        .collect(),
                })
                .collect(),
        },
        Block::Kept(k) => BlockOut::Kept {
            id: k.id,
            kind: kept_name(&k.kind),
            blocks: blocks_out(&k.blocks, f),
        },
    }
}

fn inline_out(i: &Inline, f: &mut Fmts) -> InlineOut {
    match i {
        Inline::Text {
            text,
            fmt,
            link,
            rev,
            src: s,
        } => InlineOut::Text {
            text: text.clone(),
            f: f.id(fmt),
            link: *link,
            rev: rev.as_ref().map(|r| RevOut {
                insert: r.kind == RevKind::Insert,
                author: r.author.clone(),
            }),
            src: src(s),
        },
        Inline::Tab { fmt, src: s } => InlineOut::Tab {
            f: f.id(fmt),
            src: src(s),
        },
        Inline::Break { kind, src: s } => InlineOut::Br {
            kind: match kind {
                BreakKind::Line => "line",
                BreakKind::Page => "page",
                BreakKind::Column => "column",
            },
            src: src(s),
        },
        Inline::Image {
            image,
            link,
            src: s,
        } => InlineOut::Img {
            part: image.part.clone(),
            w: image.width_emu,
            h: image.height_emu,
            floating: image.floating,
            alt: image.alt.clone(),
            link: *link,
            src: src(s),
        },
        Inline::NoteRef {
            kind,
            id,
            number,
            fmt,
            src: s,
        } => InlineOut::Note {
            foot: *kind == NoteKind::Footnote,
            id: *id,
            number: *number,
            f: f.id(fmt),
            src: src(s),
        },
        Inline::CommentRef { id, src: s } => InlineOut::Comment {
            id: *id,
            src: src(s),
        },
        Inline::Mark {
            kind,
            id,
            name,
            src: s,
        } => InlineOut::Mark {
            kind: match kind {
                MarkKind::BookmarkStart => "bookmarkStart",
                MarkKind::BookmarkEnd => "bookmarkEnd",
                MarkKind::CommentStart => "commentStart",
                MarkKind::CommentEnd => "commentEnd",
                MarkKind::Other => "other",
            },
            id: *id,
            name: name.clone(),
            src: src(s),
        },
        Inline::Kept {
            kind,
            text,
            fmt,
            src: s,
        } => InlineOut::Kept {
            kind: kept_name(kind),
            text: text.clone(),
            f: f.id(fmt),
            src: src(s),
        },
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteOut {
    foot: bool,
    id: i64,
    blocks: Vec<BlockOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommentOut {
    id: i64,
    author: String,
    initials: String,
    date: Option<String>,
    blocks: Vec<BlockOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StyleOut {
    id: String,
    name: String,
    /// `p`, `c`, `t` ou `n`.
    kind: &'static str,
    priority: Option<u32>,
    hidden: bool,
    quick: bool,
    /// Estilo do parágrafo seguinte (Enter no fim, R4).
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<String>,
}

/// Formatação que um parágrafo sem formatação direta tem com o estilo
/// (para a tela trocar de estilo, R6); `run` aponta para `fmts`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LookOut {
    fmt: ParaOut,
    run: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionOut {
    width: u32,
    height: u32,
    margins: [i32; 4],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkOut {
    /// Endereço externo (só texto; abrir passa por `writer_open_link`).
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    anchor: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocOut {
    fmts: Vec<RunOut>,
    body: Vec<BlockOut>,
    header: Vec<BlockOut>,
    footer: Vec<BlockOut>,
    notes: Vec<NoteOut>,
    comments: Vec<CommentOut>,
    styles: Vec<StyleOut>,
    links: Vec<LinkOut>,
    sections: Vec<SectionOut>,
    track_revisions: bool,
    default_tab: u32,
    /// Por estilo de parágrafo (`""`: o padrão), inclusive os embutidos que
    /// o Papeo acrescenta ao gravar (Título, Título 1–3, Citação…).
    looks: HashMap<String, LookOut>,
}

/// Estilos embutidos que a tela oferece mesmo sem estarem no arquivo.
const BUILTIN_STYLES: [&str; 7] = [
    "Normal", "Title", "Subtitle", "Heading1", "Heading2", "Heading3", "Quote",
];

fn looks_out(doc: &Document, f: &mut Fmts) -> HashMap<String, LookOut> {
    let mut ids: Vec<Option<&str>> = vec![None];
    ids.extend(
        doc.styles()
            .iter()
            .filter(|s| s.kind == docx::StyleKind::Paragraph)
            .map(|s| Some(s.id.as_str())),
    );
    ids.extend(BUILTIN_STYLES.iter().map(|s| Some(*s)));
    let mut out = HashMap::new();
    for id in ids {
        let key = id.unwrap_or_default().to_string();
        if out.contains_key(&key) {
            continue;
        }
        let (p, r) = doc.style_format(id);
        out.insert(
            key,
            LookOut {
                fmt: ParaOut::from(&p),
                run: f.id(&r),
            },
        );
    }
    out
}

fn doc_out(doc: &Document) -> DocOut {
    let mut f = Fmts::default();
    let body = blocks_out(doc.body(), &mut f);
    let first = doc.sections().first();
    let story = |part: Option<&String>, f: &mut Fmts| -> Vec<BlockOut> {
        part.and_then(|p| doc.story(p))
            .map(|b| blocks_out(b, f))
            .unwrap_or_default()
    };
    let header = story(first.and_then(|s| s.headers.default.as_ref()), &mut f);
    let footer = story(first.and_then(|s| s.footers.default.as_ref()), &mut f);
    let notes = doc
        .notes()
        .iter()
        .map(|n| NoteOut {
            foot: n.kind == NoteKind::Footnote,
            id: n.id,
            blocks: blocks_out(&n.blocks, &mut f),
        })
        .collect();
    let comments = doc
        .comments()
        .iter()
        .map(|c| CommentOut {
            id: c.id,
            author: c.author.clone(),
            initials: c.initials.clone(),
            date: c.date.clone(),
            blocks: blocks_out(&c.blocks, &mut f),
        })
        .collect();
    DocOut {
        body,
        header,
        footer,
        notes,
        comments,
        styles: doc
            .styles()
            .iter()
            .map(|s| StyleOut {
                id: s.id.clone(),
                name: s.name.clone(),
                kind: match s.kind {
                    docx::StyleKind::Paragraph => "p",
                    docx::StyleKind::Character => "c",
                    docx::StyleKind::Table => "t",
                    docx::StyleKind::Numbering => "n",
                },
                priority: s.priority,
                hidden: s.hidden,
                quick: s.quick,
                next: s.next.clone(),
            })
            .collect(),
        links: doc
            .links()
            .iter()
            .map(|l| match l {
                LinkTarget::Url(u) => LinkOut {
                    url: Some(u.clone()),
                    anchor: None,
                },
                LinkTarget::Anchor(a) => LinkOut {
                    url: None,
                    anchor: Some(a.clone()),
                },
            })
            .collect(),
        sections: doc
            .sections()
            .iter()
            .map(|s| SectionOut {
                width: s.page_width,
                height: s.page_height,
                margins: [
                    s.margin_top,
                    s.margin_right as i32,
                    s.margin_bottom,
                    s.margin_left as i32,
                ],
            })
            .collect(),
        track_revisions: doc.track_revisions(),
        default_tab: doc.default_tab(),
        looks: looks_out(doc, &mut f),
        fmts: f.list,
    }
}

// ------------------------------------------------------------- edição (in)

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "t")]
pub enum BlockIn {
    Keep {
        id: u32,
    },
    P {
        from: Option<u32>,
        style: Option<String>,
        fmt: Option<ParaOut>,
        list: Option<ListIn>,
        #[serde(default)]
        items: Vec<InlineIn>,
    },
    Table {
        from: Option<u32>,
        grid: Vec<u32>,
        rows: Vec<RowIn>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "t")]
pub enum ListIn {
    Num {
        num_id: u32,
        level: u8,
    },
    New {
        key: u32,
        bullet: bool,
        level: u8,
        restart_of: Option<u32>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "t")]
pub enum InlineIn {
    Text {
        text: String,
        f: Option<RunOut>,
        link: Option<u32>,
        from: Option<Src>,
    },
    Tab {
        f: Option<RunOut>,
        from: Option<Src>,
    },
    Br {
        kind: String,
    },
    Keep {
        src: Src,
    },
    Img {
        src: Option<Src>,
        part: String,
        w: u64,
        h: u64,
        #[serde(default)]
        alt: String,
        link: Option<u32>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "t")]
pub enum RowIn {
    Keep {
        src: Src,
    },
    New {
        like: Option<Src>,
        #[serde(default)]
        grid_before: u32,
        cells: Vec<CellIn>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "t")]
pub enum CellIn {
    Keep {
        src: Src,
    },
    New {
        like: Option<Src>,
        width: Option<u32>,
        span: u32,
        #[serde(default)]
        v_merge: u8,
        blocks: Vec<BlockIn>,
    },
}

fn range(s: Src) -> std::ops::Range<usize> {
    s[0]..s[1]
}

fn block_in(b: BlockIn) -> EditBlock {
    match b {
        BlockIn::Keep { id } => EditBlock::Keep(id),
        BlockIn::P {
            from,
            style,
            fmt,
            list,
            items,
        } => EditBlock::Paragraph(EditPara {
            from,
            style,
            fmt: fmt.as_ref().map(ParaFmt::from),
            list: list.map(|l| match l {
                ListIn::Num { num_id, level } => ListRef::Num { num_id, level },
                ListIn::New {
                    key,
                    bullet,
                    level,
                    restart_of,
                } => ListRef::New {
                    key,
                    bullet,
                    level,
                    restart_of,
                },
            }),
            items: items.into_iter().map(inline_in).collect(),
        }),
        BlockIn::Table { from, grid, rows } => EditBlock::Table(EditTable {
            from,
            grid,
            rows: rows
                .into_iter()
                .map(|r| match r {
                    RowIn::Keep { src } => EditRow::Keep(range(src)),
                    RowIn::New {
                        like,
                        grid_before,
                        cells,
                    } => EditRow::New {
                        like: like.map(range),
                        grid_before,
                        cells: cells
                            .into_iter()
                            .map(|c| match c {
                                CellIn::Keep { src } => EditCell::Keep(range(src)),
                                CellIn::New {
                                    like,
                                    width,
                                    span,
                                    v_merge,
                                    blocks,
                                } => EditCell::New {
                                    like: like.map(range),
                                    width,
                                    grid_span: span,
                                    v_merge: match v_merge {
                                        1 => VMerge::Restart,
                                        2 => VMerge::Continue,
                                        _ => VMerge::None,
                                    },
                                    blocks: blocks.into_iter().map(block_in).collect(),
                                },
                            })
                            .collect(),
                    },
                })
                .collect(),
        }),
    }
}

fn inline_in(i: InlineIn) -> EditInline {
    match i {
        InlineIn::Text {
            text,
            f,
            link,
            from,
        } => EditInline::Text {
            text,
            fmt: f.as_ref().map(RunFmt::from),
            link,
            from: from.map(range),
        },
        InlineIn::Tab { f, from } => EditInline::Tab {
            fmt: f.as_ref().map(RunFmt::from),
            from: from.map(range),
        },
        InlineIn::Br { kind } => EditInline::Break(match kind.as_str() {
            "page" => BreakKind::Page,
            "column" => BreakKind::Column,
            _ => BreakKind::Line,
        }),
        InlineIn::Keep { src } => EditInline::Keep(range(src)),
        InlineIn::Img {
            src,
            part,
            w,
            h,
            alt,
            link,
        } => EditInline::Image {
            src: src.map(range),
            part,
            width_emu: w,
            height_emu: h,
            alt,
            link,
        },
    }
}

// --------------------------------------------------------------- comandos

/// Janela principal: documento novo (R1).
#[tauri::command]
pub async fn writer_new(app: AppHandle) -> CmdResult<()> {
    if locked(&app) {
        return Err("locked".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let lang = match papeo_core::i18n::lang() {
            papeo_core::i18n::Lang::Pt => "pt-BR",
            papeo_core::i18n::Lang::En => "en-US",
        };
        let doc = Document::blank(lang).map_err(|e| code(&e))?;
        let session = new_session(doc, None, tr("Documento1").to_string(), false);
        start(&app, session)
    })
    .await
    .map_err(|e| format!("io:{e}"))?
}

/// Janela principal: abrir (R2). Sem caminho, pergunta num diálogo.
#[tauri::command]
pub async fn writer_open(app: AppHandle, path: Option<String>) -> CmdResult<()> {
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
                    .add_filter(tr("Documento do Word"), &["docx"]);
                if let Some(main) = app.get_webview_window(MAIN_WINDOW) {
                    dialog = dialog.set_parent(&main);
                }
                match dialog.blocking_pick_file().and_then(|p| p.into_path().ok()) {
                    Some(p) => p,
                    None => return Ok(()),
                }
            }
        };
        if !is_docx(&path) {
            return Err("notDocx".into());
        }
        open_path(&app, path)
    })
    .await
    .map_err(|e| format!("io:{e}"))?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaOut {
    title: String,
    path: Option<String>,
    modified: bool,
    read_only: bool,
    /// Anexo visto (R19): "Salvar nos downloads" e "Abrir no app".
    attachment: bool,
    track_revisions: bool,
    lang: &'static str,
}

#[tauri::command]
pub async fn writer_meta(webview: Webview) -> CmdResult<MetaOut> {
    with(&webview, |_, _, s| {
        Ok(MetaOut {
            title: s.title.clone(),
            path: s.path.as_ref().map(|p| p.display().to_string()),
            modified: s.modified,
            read_only: s.read_only,
            attachment: s.source.is_some(),
            track_revisions: s.doc.track_revisions(),
            lang: match papeo_core::i18n::lang() {
                papeo_core::i18n::Lang::Pt => "pt-BR",
                papeo_core::i18n::Lang::En => "en-US",
            },
        })
    })
    .await
}

/// O documento como foi aberto (o modelo da tela).
#[tauri::command]
pub async fn writer_doc(webview: Webview) -> CmdResult<DocOut> {
    with(&webview, |_, _, s| Ok(doc_out(&s.doc))).await
}

/// Bytes de uma imagem do documento ou inserida na sessão (`new:<n>`).
#[tauri::command]
pub async fn writer_image(webview: Webview, part: String) -> CmdResult<tauri::ipc::Response> {
    let bytes = with(&webview, move |_, _, s| {
        if let Some(n) = part.strip_prefix("new:") {
            let i: usize = n.parse().map_err(|_| "badImage".to_string())?;
            return s.images.get(i).cloned().ok_or_else(|| "badImage".into());
        }
        s.doc.image(&part).map_err(|e| code(&e))
    })
    .await?;
    Ok(tauri::ipc::Response::new(bytes))
}

/// Abre um link do documento no navegador do sistema: só `http`, `https`
/// e `mailto` (R21).
#[tauri::command]
pub async fn writer_open_link(webview: Webview, index: usize) -> CmdResult<()> {
    let app = webview.app_handle().clone();
    if locked(&app) {
        return Err("locked".into());
    }
    let url = with(&webview, move |_, _, s| {
        Ok(match s.doc.links().get(index) {
            Some(LinkTarget::Url(u)) => Some(u.clone()),
            _ => None,
        })
    })
    .await?
    .and_then(|u| tauri::Url::parse(&u).ok())
    .filter(|u| matches!(u.scheme(), "http" | "https" | "mailto"))
    .ok_or_else(|| "badLink".to_string())?;
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|e| format!("io:{e}"))
}

/// Sai do modo leitura (R19).
#[tauri::command]
pub async fn writer_edit(webview: Webview) -> CmdResult<()> {
    with(&webview, |_, _, s| {
        s.read_only = false;
        Ok(())
    })
    .await
}

/// Anexo visto: copia para a pasta de downloads (uma vez).
fn save_source(app: &AppHandle, s: &mut Session) -> CmdResult<PathBuf> {
    let src = s
        .source
        .as_mut()
        .ok_or_else(|| "io:noAttachment".to_string())?;
    if let Some(p) = src.saved.clone().filter(|p| p.is_file()) {
        return Ok(p);
    }
    let path = crate::attachment::save_to_downloads(app, &src.service_id, &src.temp, &src.name)?;
    src.saved = Some(path.clone());
    Ok(path)
}

#[tauri::command]
pub async fn writer_save_download(webview: Webview) -> CmdResult<String> {
    with(&webview, |app, _, s| {
        if locked(app) {
            return Err("locked".into());
        }
        save_source(app, s).map(|p| p.display().to_string())
    })
    .await
}

/// Anexo visto: salva nos downloads e abre no programa do sistema.
#[tauri::command]
pub async fn writer_open_app(webview: Webview) -> CmdResult<()> {
    let label = webview.label().to_string();
    let app = webview.app_handle().clone();
    let path = with(&webview, |app, _, s| {
        if locked(app) {
            return Err("locked".into());
        }
        save_source(app, s)
    })
    .await?;
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| format!("io:{e}"))?;
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.destroy();
    }
    Ok(())
}

/// Guarda a edição atual (R10: a interface manda a cada pausa e antes de
/// salvar, fechar ou exportar). Inválida: recusada, nada muda.
#[tauri::command]
pub async fn writer_apply(webview: Webview, body: Vec<BlockIn>) -> CmdResult<()> {
    let body: Vec<EditBlock> = body.into_iter().map(block_in).collect();
    with(&webview, move |_, _, s| {
        if s.read_only {
            return Err("readOnly".into());
        }
        // Valida gravando na memória (o mesmo caminho do salvar). As
        // imagens vão emprestadas, sem cópia, e a edição guardada fica sem.
        let mut edit = Edit {
            body,
            images: std::mem::take(&mut s.images),
        };
        let checked = s.doc.save(&edit);
        s.images = std::mem::take(&mut edit.images);
        checked.map_err(|e| code(&e))?;
        let new = (edit != Edit::unchanged(s.doc.body())).then_some(edit);
        if new != s.edit {
            s.modified = true;
            s.edit = new;
        }
        Ok(())
    })
    .await
}

/// Famílias de fontes instaladas (R5), lidas uma vez por execução.
static FONTS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

#[tauri::command]
pub async fn writer_fonts() -> CmdResult<Vec<String>> {
    if let Some(v) = FONTS.get() {
        return Ok(v.clone());
    }
    tauri::async_runtime::spawn_blocking(|| {
        FONTS
            .get_or_init(|| papeo_office::fonts::families(&papeo_office::fonts::system_font_dirs()))
            .clone()
    })
    .await
    .map_err(|e| format!("io:{e}"))
}

/// Lê uma imagem do disco para inserir (R9): PNG, JPEG ou GIF até 20 MB.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedImage {
    part: String,
    width: u32,
    height: u32,
}

#[tauri::command]
pub async fn writer_pick_image(webview: Webview) -> CmdResult<Option<PickedImage>> {
    let app = webview.app_handle().clone();
    let label = webview.label().to_string();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = app
            .dialog()
            .file()
            .add_filter(tr("Imagens"), &["png", "jpg", "jpeg", "gif"]);
        if let Some(w) = app.get_webview_window(&label) {
            dialog = dialog.set_parent(&w);
        }
        dialog.blocking_pick_file().and_then(|p| p.into_path().ok())
    })
    .await
    .map_err(|e| format!("io:{e}"))?;
    let Some(path) = picked else {
        return Ok(None);
    };
    with(&webview, move |_, _, s| {
        let len = std::fs::metadata(&path)
            .map_err(|e| format!("io:{e}"))?
            .len();
        if len as usize > docx::MAX_IMAGE {
            return Err("imageTooLarge".into());
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("io:{e}"))?;
        let info = docx::image_info(&bytes).ok_or_else(|| "notImage".to_string())?;
        s.images.push(bytes);
        Ok(Some(PickedImage {
            part: format!("new:{}", s.images.len() - 1),
            width: info.width,
            height: info.height,
        }))
    })
    .await
}

/// Grava no caminho (por temporário e troca) e marca como salvo.
fn save_to(app: &AppHandle, s: &mut Session, path: &Path) -> CmdResult<()> {
    let mut edit = s
        .edit
        .clone()
        .unwrap_or_else(|| Edit::unchanged(s.doc.body()));
    edit.images = std::mem::take(&mut s.images);
    let bytes = s.doc.save(&edit);
    s.images = std::mem::take(&mut edit.images);
    let bytes = bytes.map_err(|e| code(&e))?;
    // A troca por temporário perde a marca de baixado da internet do
    // arquivo: volta se o arquivo (ou o aberto) a tinha.
    let marked = s.internet
        || crate::mailbox::is_marked_downloaded(path)
        || s.path
            .as_deref()
            .is_some_and(crate::mailbox::is_marked_downloaded);
    papeo_core::write_atomic(path, &bytes).map_err(|e| format!("io:{e}"))?;
    if marked {
        crate::mailbox::mark_downloaded(path);
    }
    // A faixa do Nextcloud relê em `publish`, quando o caminho muda.
    let _ = crate::cloud_work::moved(app, s.path.as_deref(), path);
    crate::cloud_work::saved(app, path);
    let canon = canonical(path);
    crate::docs::touch(app, &canon);
    s.mtime = mtime_of(path);
    s.title = title_of(path);
    s.path = Some(canon);
    s.modified = false;
    Ok(())
}

async fn save_impl(webview: Webview, ask: bool, force: bool) -> CmdResult<Option<String>> {
    let app = webview.app_handle().clone();
    if locked(&app) {
        return Err("locked".into());
    }
    let label = webview.label().to_string();
    let (path, title) = with(&webview, |_, _, s| {
        if s.read_only {
            return Err("readOnly".to_string());
        }
        Ok((s.path.clone(), s.title.clone()))
    })
    .await?;
    let target = match path.clone().filter(|_| !ask) {
        Some(p) => p,
        None => {
            // "Salvar como" de um arquivo: a pasta dele; o resto, Downloads.
            let dir = path
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_path_buf)
                .unwrap_or_else(|| crate::downloads::downloads_dir(&app));
            let picker = app.clone();
            let picked = tauri::async_runtime::spawn_blocking(move || {
                let mut dialog = picker
                    .dialog()
                    .file()
                    .add_filter(tr("Documento do Word"), &["docx"])
                    .set_file_name(format!("{title}.docx"))
                    .set_directory(dir);
                if let Some(w) = picker.get_webview_window(&label) {
                    dialog = dialog.set_parent(&w);
                }
                dialog.blocking_save_file().and_then(|p| p.into_path().ok())
            })
            .await
            .map_err(|e| format!("io:{e}"))?;
            match picked {
                Some(p) => with_extension(p, "docx")?,
                None => {
                    crate::sheets::stop_quit();
                    return Ok(None);
                }
            }
        }
    };
    with(&webview, move |app, _, s| {
        // Mudou no disco desde a abertura ou a última gravação (R17).
        let same = s
            .path
            .as_deref()
            .is_some_and(|p| canonical(p) == canonical(&target));
        if same && !force {
            if let (Some(before), Some(now)) = (s.mtime, mtime_of(&target)) {
                if before != now {
                    return Err("changedOnDisk".into());
                }
            }
        }
        save_to(app, s, &target)?;
        Ok(Some(target.display().to_string()))
    })
    .await
}

#[tauri::command]
pub async fn writer_save(webview: Webview, force: Option<bool>) -> CmdResult<Option<String>> {
    save_impl(webview, false, force.unwrap_or(false)).await
}

#[tauri::command]
pub async fn writer_save_as(webview: Webview) -> CmdResult<Option<String>> {
    save_impl(webview, true, true).await
}

// --------------------------------------------------------------- PDF (R18)

/// Fontes do PDF: as do sistema e a de reserva do papeo-pdf, varridas uma
/// vez por execução.
static BOOK: std::sync::OnceLock<Option<FontBook>> = std::sync::OnceLock::new();

/// Nome do conteúdo travado sem resultado gravado (R12), no idioma do app.
fn kept_label(k: &KeptKind) -> String {
    match k {
        KeptKind::Field(instr) => format!(
            "{} {}",
            tr("campo"),
            instr.split_whitespace().next().unwrap_or("")
        ),
        KeptKind::ContentControl => tr("controle de conteúdo").into(),
        KeptKind::TextBox => tr("caixa de texto").into(),
        KeptKind::Shape => tr("forma").into(),
        KeptKind::Chart => tr("gráfico").into(),
        KeptKind::SmartArt => "SmartArt".into(),
        KeptKind::Equation => tr("equação").into(),
        KeptKind::Object => tr("objeto incorporado").into(),
        KeptKind::LinkedImage => tr("imagem vinculada").into(),
        KeptKind::Embedded => tr("conteúdo incorporado").into(),
        KeptKind::SubDocument => tr("subdocumento").into(),
        KeptKind::Unknown(_) | KeptKind::Hidden(_) => tr("conteúdo não editável").into(),
    }
}

/// O documento como está na tela, em PDF: título e se veio da internet.
/// Bloqueante (fora da thread principal); a paginação roda sem o lock da
/// sessão.
pub(crate) fn render_pdf(label: &str) -> CmdResult<(Vec<u8>, String, bool)> {
    let session = session_of(label)?;
    let (docx, title, internet) = {
        let mut s = lock_session(&session);
        let mut edit = s
            .edit
            .clone()
            .unwrap_or_else(|| Edit::unchanged(s.doc.body()));
        edit.images = std::mem::take(&mut s.images);
        let bytes = s.doc.save(&edit);
        s.images = std::mem::take(&mut edit.images);
        let internet = s.internet
            || s.path
                .as_deref()
                .is_some_and(crate::mailbox::is_marked_downloaded);
        (bytes.map_err(|e| code(&e))?, s.title.clone(), internet)
    };
    let doc = Document::open(docx).map_err(|e| code(&e))?;
    let book = BOOK
        .get_or_init(|| {
            FontBook::new(
                &papeo_office::fonts::system_font_dirs(),
                papeo_pdf::edit::sans_font(),
            )
            .ok()
        })
        .as_ref()
        .ok_or_else(|| "pdfFont".to_string())?;
    let lang = match papeo_core::i18n::lang() {
        papeo_core::i18n::Lang::Pt => "pt-BR",
        papeo_core::i18n::Lang::En => "en-US",
    };
    let pdf = to_pdf(
        &doc,
        book,
        &PdfOptions {
            title: &title,
            lang,
            label: &kept_label,
        },
    )
    .map_err(|e| format!("pdfFont:{}", e.font))?;
    Ok((pdf, title, internet))
}

/// "Exportar PDF…" (R18): grava onde a pessoa escolher (por temporário e
/// troca). `None` se ela cancelar.
#[tauri::command]
pub async fn writer_export_pdf(webview: Webview) -> CmdResult<Option<String>> {
    let app = webview.app_handle().clone();
    if locked(&app) {
        return Err("locked".into());
    }
    let label = webview.label().to_string();
    let (path, title) = with(&webview, |_, _, s| Ok((s.path.clone(), s.title.clone()))).await?;
    let dir = path
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| crate::downloads::downloads_dir(&app));
    let picker = app.clone();
    let parent = label.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = picker
            .dialog()
            .file()
            .add_filter(tr("Documento PDF"), &["pdf"])
            .set_file_name(format!("{title}.pdf"))
            .set_directory(dir);
        if let Some(w) = picker.get_webview_window(&parent) {
            dialog = dialog.set_parent(&w);
        }
        dialog.blocking_save_file().and_then(|p| p.into_path().ok())
    })
    .await
    .map_err(|e| format!("io:{e}"))?;
    let Some(target) = picked else {
        return Ok(None);
    };
    let target = with_extension(target, "pdf")?;
    let out = target.clone();
    let lbl = label.clone();
    tauri::async_runtime::spawn_blocking(move || -> CmdResult<()> {
        let (pdf, _, internet) = render_pdf(&lbl)?;
        papeo_core::write_atomic(&out, &pdf).map_err(|e| format!("io:{e}"))?;
        if internet {
            crate::mailbox::mark_downloaded(&out);
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("io:{e}"))??;
    let shown = target.display().to_string();
    with(&webview, move |_, _, s| {
        s.exported = Some(target);
        Ok(())
    })
    .await?;
    Ok(Some(shown))
}

/// Abre no leitor o último PDF exportado desta janela (R18).
#[tauri::command]
pub async fn writer_open_export(webview: Webview) -> CmdResult<()> {
    let exported = with(&webview, |_, _, s| Ok(s.exported.clone())).await?;
    let path = exported.ok_or_else(|| "io:none".to_string())?;
    let app = webview.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || crate::pdf::open_path(&app, path))
        .await
        .map_err(|e| format!("io:{e}"))?
}

/// "Imprimir" (R18): o mesmo PDF, aberto no leitor (só na memória), de
/// onde vai à impressão.
#[tauri::command]
pub async fn writer_print(webview: Webview) -> CmdResult<()> {
    let app = webview.app_handle().clone();
    if locked(&app) {
        return Err("locked".into());
    }
    let label = webview.label().to_string();
    tauri::async_runtime::spawn_blocking(move || {
        let (pdf, title, internet) = render_pdf(&label)?;
        crate::pdf::open_generated(&app, pdf, format!("{title}.pdf"), internet)
    })
    .await
    .map_err(|e| format!("io:{e}"))?
}

/// Fecha a janela. Com mudanças e sem `discard`, pergunta de novo.
#[tauri::command]
pub async fn writer_close(webview: Webview, discard: Option<bool>) -> CmdResult<()> {
    let app = webview.app_handle().clone();
    let modified = with(&webview, |_, _, s| Ok(s.modified)).await?;
    if modified && !discard.unwrap_or(false) {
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

/// A pessoa respondeu "Cancelar": a saída do app em andamento para.
#[tauri::command]
pub async fn writer_cancel_close() -> CmdResult<()> {
    crate::sheets::stop_quit();
    Ok(())
}
