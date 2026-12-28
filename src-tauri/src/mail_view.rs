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
use papeo_core::communication::{MailPermit, Scope};
use papeo_core::i18n::{tr, trf};

/// Rótulo das janelas (e das webviews, capability `default`).
pub const PREFIX: &str = "mv-";
/// Maior mensagem aceita (imagens embutidas em base64 inclusas, R7).
const OPENING_MAX: usize = 40 * 1024 * 1024;
/// Assunto no título da janela.
const TITLE_MAX: usize = 80;

/// Janelas abertas e o que cada uma ainda não buscou.
struct Entry {
    owner: Scope,
    identity: MailPermit,
    /// A impressão é uma ação da conta de origem. Uma pausa dela invalida
    /// o pedido, mesmo que o acesso volte antes da entrega da mensagem.
    print_access: MailPermit,
    print_seq: u32,
    pending_print: Option<MailPermit>,
    opening: Option<serde_json::Value>,
}

impl Entry {
    /// Cada clique ganha uma autorização. As imagens podem terminar de
    /// carregar depois de uma pausa que a janela nem chegou a observar.
    fn prepare_print(&mut self, seq: u32, automatic: bool, access: MailPermit) -> bool {
        if seq <= self.print_seq
            || !self.identity.active()
            || self.opening.is_some()
            || !access.active()
            || (automatic && !self.print_access.active())
        {
            return false;
        }
        self.print_seq = seq;
        self.pending_print = Some(access);
        true
    }

    fn take_print(&mut self, seq: u32) -> Option<MailPermit> {
        if self.print_seq != seq || !self.identity.active() {
            return None;
        }
        self.pending_print.take().filter(MailPermit::active)
    }

    fn take_opening(&mut self, access: Option<MailPermit>) -> Result<serde_json::Value, String> {
        let missing = || tr("Não deu para abrir a mensagem.").to_owned();
        if !self.identity.active() || self.opening.is_none() {
            return Err(missing());
        }
        if !access.is_some_and(|permit| permit.active()) {
            // Só o identificador local. Nenhum dado da mensagem, do login
            // ou do servidor sai durante a pausa. Não consome o pacote.
            return Ok(serde_json::json!({ "waitingFor": self.owner.id }));
        }
        let mut opening = self.opening.take().ok_or_else(missing)?;
        if !self.print_access.active() {
            opening["print"] = serde_json::Value::Bool(false);
        }
        Ok(opening)
    }
}

static WINDOWS: Mutex<Option<HashMap<String, Entry>>> = Mutex::new(None);
static SEQ: AtomicU64 = AtomicU64::new(0);
/// Janelas escondidas pelo bloqueio.
static HIDDEN: AtomicBool = AtomicBool::new(false);

fn registry() -> MutexGuard<'static, Option<HashMap<String, Entry>>> {
    WINDOWS.lock().unwrap_or_else(|e| e.into_inner())
}

/// O registro mantém só a identidade após a leitura única da mensagem.
/// Solte o registro antes de conferir o modo, o PIN e o login atual.
fn window_owner(webview: &Webview) -> Result<Scope, String> {
    if !webview.label().starts_with(PREFIX) {
        return Err("not allowed".into());
    }
    registry()
        .as_ref()
        .and_then(|map| map.get(webview.label()))
        .filter(|entry| entry.identity.active())
        .map(|entry| entry.owner.clone())
        .ok_or_else(|| tr("Não deu para abrir a mensagem.").to_owned())
}

pub(crate) fn labels() -> Vec<String> {
    registry()
        .as_ref()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default()
}

pub fn windows(app: &AppHandle) -> Vec<WebviewWindow> {
    labels()
        .iter()
        .filter_map(|l| app.get_webview_window(l))
        .collect()
}

fn discard(window: &WebviewWindow) {
    if let Some(entries) = registry().as_mut() {
        entries.remove(window.label());
    }
    let _ = window.hide();
    let _ = window.set_title(tr("E-mail"));
    let _ = window.destroy();
}

/// A barra nativa pode manter o título anterior mesmo depois que o DOM
/// mudou. Uma pausa oculta o assunto. Outro login encerra a janela e tira
/// também o pacote ainda não consumido do registro.
pub(crate) fn sync_access(app: &AppHandle) {
    let entries: Vec<_> = registry()
        .as_ref()
        .map(|m| {
            m.iter()
                .map(|(label, e)| (label.clone(), e.owner.clone(), e.identity.clone()))
                .collect()
        })
        .unwrap_or_default();
    if entries.is_empty() {
        return;
    }
    let state = app.state::<AppState>();
    let changes: Vec<_> = {
        let inner = state.lock();
        let mode = inner.current_mode();
        entries
            .into_iter()
            .filter_map(|(label, owner, identity)| {
                let live = identity.active()
                    && inner
                        .service(&owner.id)
                        .is_ok_and(|service| service.mail.is_some() && owner == Scope::of(service));
                let hide = inner.locked
                    || !inner.reader(&owner.id)
                    || !inner
                        .service(&owner.id)
                        .is_ok_and(|s| mode.allows(s.context));
                (!live || hide).then_some((label, live))
            })
            .collect()
    };
    for (label, live) in changes {
        if let Some(window) = app.get_webview_window(&label) {
            if live {
                let _ = window.set_title(tr("E-mail"));
            } else {
                discard(&window);
            }
        }
    }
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
    scope: Scope,
    mut opening: serde_json::Value,
) -> Result<(), String> {
    let failed = || tr("Não deu para abrir a mensagem.").to_owned();
    if opening.get("waitingFor").is_some() || !opening.get("message").is_some_and(|m| m.is_object())
    {
        return Err(failed());
    }
    let size = serde_json::to_vec(&opening).map_or(usize::MAX, |v| v.len());
    if size > OPENING_MAX {
        return Err(tr("E-mail grande demais para abrir em outra janela.").into());
    }
    let (name, protected, appearance, identity, print_access) = {
        let state = app.state::<AppState>();
        let mut inner = state.lock();
        if inner.locked {
            return Err(tr("O Papeo está bloqueado.").into());
        }
        let service = inner.service(&scope.id).map_err(|e| e.to_string())?;
        if service.mail.is_none()
            || !inner.reader(&scope.id)
            || !scope.permits(
                service,
                inner.locked,
                inner.current_mode().allows(service.context),
            )
        {
            return Err(failed());
        }
        (
            service.name.clone(),
            inner.config.settings.protect_screen,
            inner.config.settings.appearance,
            inner.mail_windows.grant(&scope),
            inner.mail_permit(&scope)?,
        )
    };
    let window_title = title(&opening, &name, protected);
    // A conta é a que o backend conferiu, não a que veio no pacote.
    opening["id"] = serde_json::Value::String(scope.id.clone());
    opening["owner"] = serde_json::to_value(&scope).map_err(|_| failed())?;
    let label = format!("{PREFIX}{}", SEQ.fetch_add(1, Ordering::SeqCst) + 1);
    registry().get_or_insert_with(HashMap::new).insert(
        label.clone(),
        Entry {
            owner: scope.clone(),
            identity: identity.clone(),
            print_access,
            print_seq: 0,
            pending_print: None,
            opening: Some(opening),
        },
    );
    let built = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(Default::default()))
        .initialization_script(crate::lang::view_script("mailview"))
        .title(tr("E-mail"))
        .inner_size(900.0, 760.0)
        .min_inner_size(460.0, 380.0)
        .content_protected(protected)
        .theme(crate::window_theme(appearance))
        .visible(false)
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
    // A criação da janela pode ter atravessado uma troca. O título
    // começa genérico e a janela ainda está invisível nessa conferência.
    if !identity.active() {
        discard(&window);
        return Err(failed());
    }
    // A conta pode ter pausado durante a criação. A abertura continua
    // pendente e o assunto fica oculto até a entrega no leitor.
    if crate::mailbox::scoped_account(&app, &scope).is_ok()
        && !app
            .state::<AppState>()
            .lock()
            .config
            .settings
            .protect_screen
    {
        let _ = window.set_title(&window_title);
    }
    if !HIDDEN.load(Ordering::SeqCst) && !app.state::<AppState>().lock().locked {
        let _ = window.show();
        let _ = window.set_focus();
    }
    sync_access(&app);
    Ok(())
}

/// O que a janela que pede deve mostrar (uma vez só).
#[tauri::command]
pub async fn mail_view_start(webview: Webview) -> Result<serde_json::Value, String> {
    let owner = window_owner(&webview)?;
    let access = webview
        .app_handle()
        .state::<AppState>()
        .lock()
        .mail_permit(&owner)
        .ok();
    registry()
        .as_mut()
        .and_then(|m| m.get_mut(webview.label()))
        .ok_or_else(|| tr("Não deu para abrir a mensagem.").to_owned())?
        .take_opening(access)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PrintStep {
    Automatic,
    Manual,
    Finish,
}

/// Reserva ao pedir e confere ao terminar de montar o quadro. O macOS
/// imprime a janela. No Windows o chamador imprime só o quadro liberado.
#[tauri::command]
pub async fn mail_view_print(webview: Webview, step: PrintStep, seq: u32) -> Result<bool, String> {
    let app = webview.app_handle().clone();
    let label = webview.label().to_owned();
    let owner = window_owner(&webview)?;
    let access = app.state::<AppState>().lock().mail_permit(&owner)?;
    let permit = {
        let mut windows = registry();
        let entry = windows
            .as_mut()
            .and_then(|entries| entries.get_mut(&label))
            .ok_or_else(|| tr("Não deu para imprimir.").to_owned())?;
        match step {
            PrintStep::Automatic | PrintStep::Manual => {
                return Ok(entry.prepare_print(seq, matches!(step, PrintStep::Automatic), access));
            }
            PrintStep::Finish => entry.take_print(seq),
        }
    };
    let Some(permit) = permit else {
        return Ok(false);
    };
    #[cfg(target_os = "macos")]
    let window = app
        .get_webview_window(&label)
        .ok_or_else(|| tr("Não deu para imprimir.").to_owned())?;
    let allowed = permit.active();
    #[cfg(target_os = "macos")]
    if allowed {
        window.print().map_err(|e| e.to_string())?;
    }
    Ok(allowed)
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
    use super::{title, Entry, Scope, TITLE_MAX};
    use serde_json::json;

    #[test]
    fn delivery_waits_for_the_original_account_and_consumes_the_message_once() {
        use papeo_core::communication::MailAccess;
        let owner = Scope {
            id: "svc-a".into(),
            session: "sessao".into(),
            url: "https://example.org".into(),
            mail: Some(("a@example.org".into(), "imap.example.org".into(), 993)),
            talk: None,
            whatsapp: false,
        };
        let mut windows = MailAccess::default();
        let mut access = MailAccess::default();
        let make = |identity, print_access| Entry {
            owner: owner.clone(),
            identity,
            print_access,
            print_seq: 0,
            pending_print: None,
            opening: Some(json!({"message":{"subject":"privado"}, "print":true})),
        };
        let mut early = make(windows.grant(&owner), access.grant(&owner));
        let during = access.grant(&owner);
        access.retain(|_| false);
        assert_eq!(
            early.take_opening(None).unwrap(),
            json!({"waitingFor":"svc-a"})
        );
        assert_eq!(
            early.take_opening(Some(during)).unwrap(),
            json!({"waitingFor":"svc-a"})
        );
        let packet = early.take_opening(Some(access.grant(&owner))).unwrap();
        assert_eq!(packet["message"]["subject"], "privado");
        assert_eq!(packet["print"], false);
        assert!(early.take_opening(Some(access.grant(&owner))).is_err());

        let mut normal = make(windows.grant(&owner), access.grant(&owner));
        let other = Scope {
            id: "svc-b".into(),
            ..owner.clone()
        };
        let other_permit = access.grant(&other);
        access.retain(|s| s == &owner);
        assert!(!other_permit.active());
        let _again = access.grant(&other);
        assert_eq!(
            normal.take_opening(Some(access.grant(&owner))).unwrap()["print"],
            true
        );
        assert!(normal.prepare_print(1, true, access.grant(&owner)));
        // A pausa e a volta ocorreram durante a espera pelas imagens.
        access.retain(|_| false);
        let restored = access.grant(&owner);
        assert!(normal.take_print(1).is_none());
        assert!(!normal.prepare_print(2, true, restored.clone()));
        // A pessoa pode pedir de novo manualmente. Só o pedido mais
        // recente vale e uma conclusão repetida não abre outro diálogo.
        assert!(normal.prepare_print(3, false, restored.clone()));
        assert!(normal.prepare_print(4, false, restored.clone()));
        assert!(!normal.prepare_print(3, false, restored.clone()));
        assert!(normal.take_print(3).is_none());
        assert!(normal.take_print(4).is_some());
        assert!(normal.take_print(4).is_none());
        assert!(normal.prepare_print(5, false, restored));
        let mut expired = make(windows.grant(&owner), access.grant(&owner));
        windows.retain(|_| false);
        assert!(normal.take_print(5).is_none());
        assert!(expired.take_opening(Some(access.grant(&owner))).is_err());
    }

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
