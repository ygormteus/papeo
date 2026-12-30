//! Editor de e-mail em janela própria (spec 38, R4–R6): a mesma interface,
//! montando só o editor (`ComposeWindow.svelte`, `__PAPEO_VIEW =
//! "compose"`). O conteúdo inicial (com anexos) fica aqui até a janela
//! buscá-lo uma vez (`mail_compose_start`).
//!
//! O registro `rótulo → janela` tem lock próprio, nunca segurado junto do
//! `AppState::lock()` nem durante chamadas de janela.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use serde::Serialize;
use tauri::{
    AppHandle, Emitter, Manager, Webview, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};

use crate::state::AppState;
use papeo_core::i18n::{tr, trf};

/// Rótulo das janelas (e das webviews, capability `default`).
pub const PREFIX: &str = "mc-";
/// Pede à interface o "Fechar" do editor (salva antes).
pub(crate) const ASK_CLOSE: &str = "mail-compose-close";
/// Maior conteúdo inicial aceito (anexos em base64 inclusos).
const START_MAX: usize = 40 * 1024 * 1024;

struct Entry {
    /// Conta do editor.
    id: String,
    /// Conteúdo inicial, até a janela buscá-lo.
    start: Option<serde_json::Value>,
    /// Última vez que o fechar pediu o "Fechar" à interface.
    asked: Option<Instant>,
    /// Texto ainda não salvo no servidor (informado pela interface): o
    /// fechar nunca destrói a janela sem o "Fechar" do editor.
    dirty: bool,
}

static WINDOWS: Mutex<Option<HashMap<String, Entry>>> = Mutex::new(None);
static SEQ: AtomicU64 = AtomicU64::new(0);
/// Janelas escondidas pelo bloqueio.
static HIDDEN: AtomicBool = AtomicBool::new(false);

fn registry() -> MutexGuard<'static, Option<HashMap<String, Entry>>> {
    WINDOWS.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn labels() -> Vec<String> {
    registry()
        .as_ref()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default()
}

/// Editores abertos e se têm texto não salvo (saída do app, atualização).
pub fn labels_snapshot() -> Vec<(String, bool)> {
    registry()
        .as_ref()
        .map(|m| m.iter().map(|(l, e)| (l.clone(), e.dirty)).collect())
        .unwrap_or_default()
}

pub fn windows(app: &AppHandle) -> Vec<WebviewWindow> {
    labels()
        .iter()
        .filter_map(|l| app.get_webview_window(l))
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeOpening {
    pub id: String,
    pub start: serde_json::Value,
}

/// Abre o editor da conta `id` numa janela nova, começando por `start`
/// (o `ComposeStart` da interface).
#[tauri::command]
pub async fn mail_compose_window(
    app: AppHandle,
    id: String,
    start: serde_json::Value,
) -> Result<(), String> {
    if !start.is_object() {
        return Err(tr("Não deu para abrir o editor.").into());
    }
    let size = serde_json::to_vec(&start).map_or(usize::MAX, |v| v.len());
    if size > START_MAX {
        return Err(tr("E-mail grande demais para abrir em outra janela.").into());
    }
    let (name, protected, appearance) = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        if inner.locked {
            return Err(tr("O Papeo está bloqueado.").into());
        }
        let service = inner.service(&id).map_err(|e| e.to_string())?;
        if service.mail.is_none() || !inner.current_mode().allows(service.context) {
            return Err(tr("Não deu para abrir o editor.").into());
        }
        let owner: papeo_core::communication::Scope =
            serde_json::from_value(start["owner"].clone())
                .map_err(|_| tr("Conta inválida.").to_string())?;
        if !inner.reader(&id) || owner != papeo_core::communication::Scope::of(service) {
            return Err(tr("Conta inválida.").into());
        }
        (
            service.name.clone(),
            inner.config.settings.protect_screen,
            inner.config.settings.appearance,
        )
    };
    let label = format!("{PREFIX}{}", SEQ.fetch_add(1, Ordering::SeqCst) + 1);
    registry().get_or_insert_with(HashMap::new).insert(
        label.clone(),
        Entry {
            id,
            start: Some(start),
            asked: None,
            dirty: false,
        },
    );
    let built = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(Default::default()))
        .initialization_script(crate::lang::view_script("compose"))
        .title(trf("Escrever — {conta}", &[("conta", &name)]))
        .inner_size(760.0, 680.0)
        .min_inner_size(460.0, 380.0)
        .content_protected(protected)
        .theme(crate::window_theme(appearance))
        .visible(true)
        // Soltar arquivos no editor usa o do HTML (spec 64).
        .disable_drag_drop_handler()
        .build();
    let window = match built {
        Ok(w) => w,
        Err(e) => {
            if let Some(m) = registry().as_mut() {
                m.remove(&label);
            }
            return Err(e.to_string());
        }
    };
    let handle = app.clone();
    let l = label.clone();
    window.on_window_event(move |event| on_event(&handle, &l, event));
    // Bloqueado enquanto a janela nascia: `sync_lock` já passou sem ela.
    if HIDDEN.load(Ordering::SeqCst) || app.state::<AppState>().lock().locked {
        let _ = window.hide();
    } else {
        let _ = window.set_focus();
    }
    Ok(())
}

/// A janela separada pode acessar apenas modelos da conta que a abriu.
pub fn can_switch(id: &str) -> Result<(), String> {
    if registry()
        .as_ref()
        .is_some_and(|m| m.values().any(|e| e.id == id))
    {
        return Err(tr("Feche os rascunhos desta conta antes de trocar o e-mail.").into());
    }
    Ok(())
}

pub fn owns(label: &str, id: &str) -> bool {
    label.starts_with(PREFIX)
        && registry()
            .as_ref()
            .and_then(|m| m.get(label))
            .is_some_and(|e| e.id == id)
}

/// Conteúdo inicial da janela que pede (uma vez só).
#[tauri::command]
pub async fn mail_compose_start(webview: Webview) -> Result<ComposeOpening, String> {
    let label = webview.label().to_owned();
    let mut reg = registry();
    let entry = reg
        .as_mut()
        .and_then(|m| m.get_mut(&label))
        .ok_or_else(|| tr("Não deu para abrir o editor.").to_owned())?;
    Ok(ComposeOpening {
        id: entry.id.clone(),
        start: entry.start.take().unwrap_or_else(|| serde_json::json!({})),
    })
}

/// O editor da janela tem (ou não) texto ainda não salvo no servidor.
/// `stop_quit`: o "Fechar" pedido pela saída do app não fechou (erro ao
/// salvar); a saída para, senão fecharia o app mais tarde, de repente.
#[tauri::command]
pub async fn mail_compose_dirty(
    webview: Webview,
    dirty: bool,
    stop_quit: Option<bool>,
) -> Result<(), String> {
    if let Some(e) = registry().as_mut().and_then(|m| m.get_mut(webview.label())) {
        e.dirty = dirty;
    }
    if stop_quit == Some(true) {
        crate::sheets::stop_quit();
    }
    Ok(())
}

/// O editor da janela terminou (fechado, enviado ou descartado).
#[tauri::command]
pub async fn mail_compose_close(webview: Webview) -> Result<(), String> {
    let label = webview.label().to_owned();
    if !label.starts_with(PREFIX) {
        return Err("not allowed".into());
    }
    if let Some(window) = webview.app_handle().get_webview_window(&label) {
        let _ = window.destroy();
    }
    Ok(())
}

fn on_event(app: &AppHandle, label: &str, event: &WindowEvent) {
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            // Fechar pela própria janela interrompe uma saída em andamento.
            crate::sheets::stop_quit();
            // A interface salva e fecha. Com texto não salvo, sempre por
            // ela (com erro, a janela fica); sem, o segundo clique em
            // poucos segundos fecha (interface travada).
            let ask = {
                let mut reg = registry();
                match reg.as_mut().and_then(|m| m.get_mut(label)) {
                    Some(e) => {
                        let recent = e.asked.is_some_and(|t| t.elapsed().as_secs() < 5);
                        let ask = e.dirty || !recent;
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
            }
        }
        WindowEvent::Destroyed => {
            if let Some(m) = registry().as_mut() {
                m.remove(label);
            }
            crate::sheets::continue_quit_if_quitting(app);
        }
        // Escrever é usar o Papeo: o bloqueio automático não conta.
        WindowEvent::Focused(focused) => focus_changed(app, *focused),
        _ => {}
    }
}

/// Uma janela de e-mail (editor ou mensagem, spec 55) ganhou ou perdeu o
/// foco: com ela em foco, o Papeo está em uso.
pub(crate) fn focus_changed(app: &AppHandle, focused: bool) {
    let state = app.state::<AppState>();
    let mut inner = state.lock();
    if focused {
        inner.unfocused_since = None;
    } else if !inner.window_focused && inner.unfocused_since.is_none() {
        inner.unfocused_since = Some(Instant::now());
    }
}

/// Bloqueio: esconde as janelas do editor e as mostra de volta.
pub fn sync_lock(app: &AppHandle) {
    let locked = app.state::<AppState>().lock().locked;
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

/// Apagar os dados ou restaurar um backup: fecha os editores sem salvar.
pub fn close_all(app: &AppHandle) {
    for w in windows(app) {
        let _ = w.destroy();
    }
}
