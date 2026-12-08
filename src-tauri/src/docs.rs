//! Documentos recentes (spec 35 R29–R31): os arquivos abertos ou salvos no
//! editor, em `recent-docs.json` na pasta de configuração. Só neste
//! computador: fora da sincronização e dos backups. A lista tem lock
//! próprio, nunca segurado junto do `AppState::lock()`.

use crate::state::{now_secs, AppState, Area, MAIN_WINDOW};
use papeo_core::i18n::tr;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use tauri::webview::WebviewBuilder;
use tauri::{
    AppHandle, DragDropEvent, Emitter, LogicalPosition, LogicalSize, Manager, Webview,
    WebviewEvent, WebviewUrl,
};
use tauri_plugin_opener::OpenerExt;

const FILE: &str = "recent-docs.json";
const MAX: usize = 20;
/// A lista mudou: a tela Documentos e o cartão do Início releem.
const EVENT: &str = "papeo://docs";

#[derive(Clone, Serialize, Deserialize)]
struct Recent {
    path: String,
    /// Último uso, em segundos Unix.
    at: u64,
}

/// `None`: ainda não lida do disco.
static LIST: Mutex<Option<Vec<Recent>>> = Mutex::new(None);

fn file(app: &AppHandle) -> PathBuf {
    let state = app.state::<AppState>();
    state
        .store_path
        .parent()
        .map(|d| d.join(FILE))
        .unwrap_or_else(|| PathBuf::from(FILE))
}

/// A lista, lida do disco na primeira vez (ilegível: vazia).
fn list(app: &AppHandle) -> MutexGuard<'static, Option<Vec<Recent>>> {
    let mut guard = LIST.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let read = std::fs::read(file(app))
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<Recent>>(&b).ok())
            .unwrap_or_default();
        // Listas antigas podiam ter o prefixo `\\?\` do Windows.
        let mut items: Vec<Recent> = Vec::new();
        for mut r in read {
            r.path = crate::sheets::plain_path(PathBuf::from(r.path))
                .display()
                .to_string();
            if items.len() < MAX && !items.iter().any(|x| same(&x.path, &r.path)) {
                items.push(r);
            }
        }
        *guard = Some(items);
    }
    guard
}

fn same(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Muda a lista e a grava sob o lock dela (gravações em ordem); avisa a
/// interface depois.
fn update(app: &AppHandle, f: impl FnOnce(&mut Vec<Recent>)) {
    {
        let mut guard = list(app);
        let items = guard.get_or_insert_with(Vec::new);
        f(items);
        if let Ok(body) = serde_json::to_vec_pretty(items) {
            let _ = papeo_core::write_atomic(&file(app), &body);
        }
    }
    // Para a interface e para a camada da tela Documentos.
    let _ = app.emit(EVENT, ());
}

/// Arquivo aberto ou salvo no editor: vai para o topo (R30).
pub fn touch(app: &AppHandle, path: &Path) {
    let path = path.display().to_string();
    update(app, |items| {
        items.retain(|r| !same(&r.path, &path));
        items.insert(
            0,
            Recent {
                path,
                at: now_secs(),
            },
        );
        items.truncate(MAX);
    });
}

fn ensure_unlocked(app: &AppHandle) -> Result<(), String> {
    if app.state::<AppState>().lock().locked {
        Err(tr("Desbloqueie o Papeo primeiro.").into())
    } else {
        Ok(())
    }
}

/// "Esqueci o PIN": a lista e o arquivo somem.
pub fn forget_all(app: &AppHandle) -> Result<(), String> {
    let result = {
        let mut guard = LIST.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(Vec::new());
        match std::fs::remove_file(file(app)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    };
    // A tela Documentos e o cartão do Início esvaziam já.
    let _ = app.emit(EVENT, ());
    result
}

#[derive(Serialize)]
pub struct RecentDoc {
    path: String,
    name: String,
    dir: String,
    at: u64,
    exists: bool,
    /// `pdf` (abre no leitor), `docx` (no editor de texto) ou `sheet`
    /// (no de planilhas).
    kind: &'static str,
}

#[tauri::command]
pub async fn docs_recent(app: AppHandle) -> Result<Vec<RecentDoc>, String> {
    ensure_unlocked(&app)?;
    let items = list(&app).clone().unwrap_or_default();
    // `exists` consulta o disco: fora do lock.
    tauri::async_runtime::spawn_blocking(move || {
        items
            .into_iter()
            .map(|r| {
                let p = Path::new(&r.path);
                RecentDoc {
                    name: p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| r.path.clone()),
                    dir: p
                        .parent()
                        .map(|d| d.display().to_string())
                        .unwrap_or_default(),
                    exists: p.is_file(),
                    kind: if crate::pdf::is_pdf_file(p) {
                        "pdf"
                    } else if crate::writer::is_docx(p) {
                        "docx"
                    } else {
                        "sheet"
                    },
                    at: r.at,
                    path: r.path,
                }
            })
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn docs_forget(app: AppHandle, path: String) -> Result<(), String> {
    ensure_unlocked(&app)?;
    update(&app, |items| items.retain(|r| !same(&r.path, &path)));
    Ok(())
}

#[tauri::command]
pub async fn docs_clear(app: AppHandle) -> Result<(), String> {
    ensure_unlocked(&app)?;
    update(&app, Vec::clear);
    Ok(())
}

/// "Abrir do computador…" da tela Documentos: um diálogo para os quatro
/// tipos; o editor sai da extensão, como no soltar (`open_dropped`).
#[tauri::command]
pub async fn docs_open(app: AppHandle) -> Result<(), String> {
    if app.state::<AppState>().lock().locked {
        return Err("locked".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        use tauri_plugin_dialog::DialogExt;
        let mut dialog = app
            .dialog()
            .file()
            .add_filter(tr("Documentos"), &["xlsx", "csv", "docx", "pdf"])
            .add_filter(tr("Planilhas"), &["xlsx", "csv"])
            .add_filter(tr("Documento do Word"), &["docx"])
            .add_filter(tr("Documento PDF"), &["pdf"]);
        if let Some(main) = app.get_webview_window(MAIN_WINDOW) {
            dialog = dialog.set_parent(&main);
        }
        let Some(path) = dialog.blocking_pick_file().and_then(|p| p.into_path().ok()) else {
            return Ok(());
        };
        crate::sheets::open_dropped(&app, path)
    })
    .await
    .map_err(|e| format!("io:{e}"))?
}

/// Mostra na pasta; só caminhos que estão na lista.
#[tauri::command]
pub async fn docs_reveal(app: AppHandle, path: String) -> Result<(), String> {
    ensure_unlocked(&app)?;
    let known = list(&app)
        .as_ref()
        .and_then(|items| items.iter().find(|r| same(&r.path, &path)).cloned());
    let Some(known) = known else {
        return Err(tr("O arquivo não está mais nessa pasta.").into());
    };
    app.opener()
        .reveal_item_in_dir(&known.path)
        .map_err(|_| tr("O arquivo não está mais nessa pasta.").to_owned())
}

// ------------------------------------------------- camada da tela Documentos

/// Webview local `docs-<n>` por cima da área de conteúdo enquanto a tela
/// Documentos está aberta (capability `docs`). Ela tem o soltar de arquivos
/// nativo, que a interface (`ui`) não pode ter sem perder o arrastar do
/// HTML: soltar um `.xlsx` abre a planilha ligada ao arquivo (R2, R29).
const VIEW_PREFIX: &str = "docs-";
/// Arquivo sendo arrastado por cima (`true`) ou não: a camada realça.
const DRAG_EVENT: &str = "papeo://docs-drag";

struct View {
    label: String,
    /// Tema da interface (`light`, `dark`, `oled`), aplicado na camada.
    theme: &'static str,
    /// A página montou e leu a lista: só então a camada aparece.
    ready: bool,
    /// A tela Documentos está aberta. Fora dela, a camada fica escondida e
    /// montada por um tempo (voltar à tela não pisca) e depois é fechada.
    open: bool,
    /// Muda a cada saída da tela: o fechamento adiado confere.
    left: u64,
}

/// Tempo que a camada escondida fica montada depois de sair da tela.
const KEEP_SECS: u64 = 300;

/// Nunca segurado durante chamadas de janela nem junto do `AppState`.
static VIEW: Mutex<Option<View>> = Mutex::new(None);
static SEQ: AtomicU64 = AtomicU64::new(0);

fn view() -> MutexGuard<'static, Option<View>> {
    VIEW.lock().unwrap_or_else(|e| e.into_inner())
}

/// Só os temas da interface (o valor vai para um script da camada).
fn theme_of(theme: &str) -> &'static str {
    match theme {
        "dark" => "dark",
        "oled" => "oled",
        _ => "light",
    }
}

fn theme_script(theme: &str) -> String {
    format!("window.__PAPEO_THEME = '{theme}'; document.documentElement.dataset.theme = '{theme}';")
}

/// A interface abriu (`true`) ou saiu (`false`) da tela Documentos, com o
/// tema dela (a camada usa o mesmo).
#[tauri::command]
pub async fn docs_view(app: AppHandle, open: bool, theme: String) -> Result<(), String> {
    let theme = theme_of(&theme);
    // Tema e estado da camada que já existe (aberta ou escondida). Sem
    // camada, abrir reserva o lugar na mesma seção: chamadas paralelas
    // (sair logo, trocar o tema) veem a reserva e não criam outra.
    let (existing, reserved) = {
        let mut v = view();
        match v.as_mut() {
            Some(x) => {
                let changed = x.theme != theme;
                x.theme = theme;
                x.open = open;
                if !open {
                    x.left += 1;
                }
                (Some((x.label.clone(), changed, x.left)), None)
            }
            None if open => {
                let label = format!("{VIEW_PREFIX}{}", SEQ.fetch_add(1, Ordering::SeqCst) + 1);
                *v = Some(View {
                    label: label.clone(),
                    theme,
                    ready: false,
                    open: true,
                    left: 0,
                });
                (None, Some(label))
            }
            None => (None, None),
        }
    };
    if let Some((label, changed, left)) = existing {
        if changed {
            if let Some(w) = app.get_webview(&label) {
                let _ = w.eval(theme_script(theme));
            }
        }
        crate::webviews::apply_layout(&app);
        if !open {
            close_later(app, label, left);
        }
        return Ok(());
    }
    let Some(label) = reserved else {
        return Ok(());
    };
    let drop_reservation = || {
        let mut v = view();
        if v.as_ref().is_some_and(|x| x.label == label) {
            *v = None;
        }
    };
    let (area, locked) = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        (inner.area, inner.locked)
    };
    if locked {
        drop_reservation();
        return Ok(());
    }
    if let Err(e) = build_view(&app, &label, area, theme) {
        drop_reservation();
        return Err(e.to_string());
    }
    // O tema pode ter mudado enquanto a camada nascia (o `eval` daquela
    // chamada não a achou).
    let now = view()
        .as_ref()
        .filter(|x| x.label == label)
        .map(|x| x.theme);
    if let Some(t) = now.filter(|t| *t != theme) {
        if let Some(w) = app.get_webview(&label) {
            let _ = w.eval(theme_script(t));
        }
    }
    Ok(())
}

/// Fecha a camada escondida se a pessoa não voltar à tela a tempo (R20:
/// nada fica montado à toa).
fn close_later(app: AppHandle, label: String, left: u64) {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(KEEP_SECS));
        let stale = {
            let mut v = view();
            let stale = v
                .as_ref()
                .is_some_and(|x| x.label == label && !x.open && x.left == left);
            if stale {
                *v = None;
            }
            stale
        };
        if stale {
            if let Some(w) = app.get_webview(&label) {
                let _ = w.close();
            }
        }
    });
}

fn build_view(app: &AppHandle, label: &str, area: Area, theme: &str) -> tauri::Result<()> {
    let Some(window) = app.get_window(MAIN_WINDOW) else {
        return Ok(());
    };
    let webview = window.add_child(
        WebviewBuilder::new(label, WebviewUrl::App(Default::default())).initialization_script(
            format!(
                "{} window.__PAPEO_THEME = '{theme}';",
                crate::lang::view_script("documents")
            ),
        ),
        LogicalPosition::new(area.x, area.y),
        LogicalSize::new(area.width.max(1.0), area.height.max(1.0)),
    )?;
    // Fica escondida até a página montar (`docs_ready`).
    let _ = webview.hide();
    let handle = app.clone();
    let target = label.to_string();
    webview.on_webview_event(move |event| on_view_event(&handle, &target, event));
    Ok(())
}

fn on_view_event(app: &AppHandle, label: &str, event: &WebviewEvent) {
    let WebviewEvent::DragDrop(drop) = event else {
        return;
    };
    match drop {
        DragDropEvent::Enter { .. } | DragDropEvent::Over { .. } => {
            let _ = app.emit_to(label, DRAG_EVENT, true);
        }
        DragDropEvent::Leave => {
            let _ = app.emit_to(label, DRAG_EVENT, false);
        }
        DragDropEvent::Drop { paths, .. } => {
            let _ = app.emit_to(label, DRAG_EVENT, false);
            for path in paths.clone() {
                let app = app.clone();
                let label = label.to_string();
                tauri::async_runtime::spawn_blocking(move || {
                    if let Err(code) = crate::sheets::open_dropped(&app, path) {
                        let _ = app.emit_to(&label, crate::sheets::SHEET_ERROR, code);
                    }
                });
            }
        }
        _ => {}
    }
}

/// A página da camada montou: pode aparecer.
#[tauri::command]
pub async fn docs_ready(app: AppHandle, webview: Webview) -> Result<(), String> {
    {
        let mut v = view();
        match v.as_mut() {
            Some(x) if x.label == webview.label() => x.ready = true,
            _ => return Ok(()),
        }
    }
    crate::webviews::apply_layout(&app);
    Ok(())
}

/// Chamado por `apply_layout`: a camada ocupa `area` (ou some com `None`:
/// conta aberta, diálogo por cima ou app bloqueado).
pub fn sync_view(app: &AppHandle, area: Option<Area>) {
    let label = match view().as_ref() {
        Some(v) if v.ready => (v.label.clone(), v.open),
        _ => return,
    };
    let (label, open) = label;
    let area = area.filter(|_| open);
    let Some(webview) = app.get_webview(&label) else {
        return;
    };
    match area {
        Some(a) => {
            let _ = webview.set_position(LogicalPosition::new(a.x, a.y));
            let _ = webview.set_size(LogicalSize::new(a.width, a.height));
            let _ = webview.show();
        }
        None => {
            let _ = webview.hide();
        }
    }
}

/// Troca de idioma com a camada aberta (spec 20).
pub fn relabel(app: &AppHandle) {
    let label = view().as_ref().map(|v| v.label.clone());
    if let Some(w) = label.and_then(|l| app.get_webview(&l)) {
        let _ = w.eval(crate::lang::set_script());
    }
}
