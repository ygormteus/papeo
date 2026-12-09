//! Mensagem de e-mail em janela própria (spec 55): a mesma interface,
//! montando só a mensagem (`MailWindow.svelte`, `__PAPEO_VIEW =
//! "mailview"`). A mensagem já lida pelo leitor fica aqui até a janela
//! buscá-la uma vez (`mail_view_start`); nada vai para o disco.
//!
//! O registro `rótulo → janela` tem lock próprio, nunca segurado junto do
//! `AppState::lock()` nem durante chamadas de janela.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use tauri::{
    AppHandle, Manager, Webview, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

use crate::state::AppState;
use papeo_core::i18n::{tr, trf};

/// Rótulo das janelas (e das webviews, capability `default`).
pub const PREFIX: &str = "mv-";
/// Maior mensagem aceita (imagens embutidas em base64 inclusas, R7).
const OPENING_MAX: usize = 40 * 1024 * 1024;
/// Assunto no título da janela.
const TITLE_MAX: usize = 80;

/// Janelas abertas e o que cada uma ainda não buscou.
static WINDOWS: Mutex<Option<HashMap<String, Option<serde_json::Value>>>> = Mutex::new(None);
static SEQ: AtomicU64 = AtomicU64::new(0);
/// Janelas escondidas pelo bloqueio.
static HIDDEN: AtomicBool = AtomicBool::new(false);

fn registry() -> MutexGuard<'static, Option<HashMap<String, Option<serde_json::Value>>>> {
    WINDOWS.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn windows(app: &AppHandle) -> Vec<WebviewWindow> {
    let labels: Vec<String> = registry()
        .as_ref()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    labels
        .iter()
        .filter_map(|l| app.get_webview_window(l))
        .collect()
}

/// Título da janela: o assunto (encurtado) e a conta. Com "proteger a
/// tela" (`private`), o assunto não vai para a barra de tarefas.
fn title(opening: &serde_json::Value, account: &str, private: bool) -> String {
    let subject = if private {
        tr("E-mail").to_owned()
    } else {
        opening
            .pointer("/message/subject")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| papeo_core::clip(s, TITLE_MAX))
            .unwrap_or_else(|| tr("(sem assunto)").to_owned())
    };
    trf(
        "{assunto} — {conta}",
        &[("assunto", &subject), ("conta", &account)],
    )
}

/// Abre a mensagem da conta `id` numa janela nova. `opening` é o que a
/// janela precisa (pasta, geração, a mensagem já lida, se mostra imagens e
/// se imprime ao abrir), montado pela interface.
#[tauri::command]
pub async fn mail_view_window(
    app: AppHandle,
    id: String,
    mut opening: serde_json::Value,
) -> Result<(), String> {
    let failed = || tr("Não deu para abrir a mensagem.").to_owned();
    if !opening.get("message").is_some_and(|m| m.is_object()) {
        return Err(failed());
    }
    let size = serde_json::to_vec(&opening).map_or(usize::MAX, |v| v.len());
    if size > OPENING_MAX {
        return Err(tr("E-mail grande demais para abrir em outra janela.").into());
    }
    let (name, protected, appearance) = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        if inner.locked {
            return Err(tr("O Papeo está bloqueado.").into());
        }
        let service = inner.service(&id).map_err(|e| e.to_string())?;
        if service.mail.is_none() {
            return Err(failed());
        }
        (
            service.name.clone(),
            inner.config.settings.protect_screen,
            inner.config.settings.appearance,
        )
    };
    let window_title = title(&opening, &name, protected);
    // A conta é a que o backend conferiu, não a que veio no pacote.
    opening["id"] = serde_json::Value::String(id);
    let label = format!("{PREFIX}{}", SEQ.fetch_add(1, Ordering::SeqCst) + 1);
    registry()
        .get_or_insert_with(HashMap::new)
        .insert(label.clone(), Some(opening));
    let built = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(Default::default()))
        .initialization_script(crate::lang::view_script("mailview"))
        .title(window_title)
        .inner_size(900.0, 760.0)
        .min_inner_size(460.0, 380.0)
        .content_protected(protected)
        .theme(crate::window_theme(appearance))
        .visible(true)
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
    window.on_window_event(move |event| match event {
        WindowEvent::Destroyed => {
            if let Some(m) = registry().as_mut() {
                m.remove(&l);
            }
        }
        // Ler é usar o Papeo: o bloqueio automático não conta.
        WindowEvent::Focused(focused) => crate::compose_window::focus_changed(&handle, *focused),
        _ => {}
    });
    // Bloqueado enquanto a janela nascia: `sync_lock` já passou sem ela.
    if HIDDEN.load(Ordering::SeqCst) || app.state::<AppState>().lock().locked {
        let _ = window.hide();
    } else {
        let _ = window.set_focus();
    }
    Ok(())
}

/// O que a janela que pede deve mostrar (uma vez só).
#[tauri::command]
pub async fn mail_view_start(webview: Webview) -> Result<serde_json::Value, String> {
    if webview.app_handle().state::<AppState>().lock().locked {
        return Err(tr("O Papeo está bloqueado.").into());
    }
    registry()
        .as_mut()
        .and_then(|m| m.get_mut(webview.label()))
        .and_then(Option::take)
        .ok_or_else(|| tr("Não deu para abrir a mensagem.").to_owned())
}

/// Imprime a janela da mensagem que pede (R4). No macOS o WKWebView não
/// tem `print()` pelo JavaScript; a interface já montou a página.
#[tauri::command]
pub async fn mail_view_print(webview: Webview) -> Result<(), String> {
    let app = webview.app_handle().clone();
    let label = webview.label().to_owned();
    if !label.starts_with(PREFIX) {
        return Err("not allowed".into());
    }
    if app.state::<AppState>().lock().locked {
        return Err(tr("O Papeo está bloqueado.").into());
    }
    let window = app
        .get_webview_window(&label)
        .ok_or_else(|| tr("Não deu para imprimir.").to_owned())?;
    window.print().map_err(|e| e.to_string())
}

/// "Proteger a tela" ligado com janelas abertas: o assunto sai do título
/// delas (R9).
pub fn hide_subjects(app: &AppHandle) {
    for w in windows(app) {
        let _ = w.set_title(tr("E-mail"));
    }
}

/// Bloqueio: esconde as janelas de mensagem e as mostra de volta.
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

/// Apagar os dados ou restaurar um backup: as mensagens somem com a conta.
pub fn close_all(app: &AppHandle) {
    for w in windows(app) {
        let _ = w.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::{title, TITLE_MAX};
    use serde_json::json;

    #[test]
    fn window_title_is_the_subject_and_the_account() {
        let opening = json!({"message": {"subject": "  Nota fiscal  "}});
        assert_eq!(title(&opening, "Trabalho", false), "Nota fiscal — Trabalho");
        // "Proteger a tela": o assunto não aparece na barra de tarefas.
        assert_eq!(title(&opening, "Trabalho", true), "E-mail — Trabalho");
        // Sem assunto (ou pacote sem o campo): o texto do leitor.
        for empty in [
            json!({"message": {"subject": "  "}}),
            json!({"message": {}}),
        ] {
            assert_eq!(title(&empty, "Trabalho", false), "(sem assunto) — Trabalho");
        }
        let long = json!({"message": {"subject": "a".repeat(500)}});
        // Assunto cortado, reticências e " — T".
        assert_eq!(title(&long, "T", false).chars().count(), TITLE_MAX + 1 + 4);
    }
}
