//! Copiar diagnóstico (spec 48): erros recentes na memória, resultado da
//! última consulta de atualização e os comandos `diagnostic_report` e
//! `diagnostic_save`.
//!
//! O relatório é montado em `papeo_core::diagnostic` a partir de uma lista
//! fechada de campos, copiados um a um do estado (R14), e varrido antes de
//! sair (R15). Nada vai para o disco sem "Salvar em arquivo…" (R17), nada
//! abre conexão, nada acorda conta nem muda configuração.
//!
//! Concorrência: o estado é copiado sob `AppState::lock()` e solto antes de
//! medir a memória (que espera a thread principal), ler o tema da janela, a
//! versão do WebView ou abrir o diálogo. Os buffers daqui têm mutex próprio
//! e nunca esperam outro lock.

use crate::state::{now_secs, status_of, AppState, MailStatus, ServiceStatus, UpdateStatus};
use papeo_core::diagnostic::{
    self as core, AccountFacts, AccountRuntime, AppFacts, Area, ConfigFacts, ErrorRing, Identity,
    MailState, ReportInput, SiteState, SystemFacts, UpdateCheck, UpdateFacts,
};
use papeo_core::i18n::tr;
use serde::Serialize;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;
use tauri::{AppHandle, Manager, Webview};

/// Maior texto aceito por `diagnostic_save` (o relatório tem até 16 KB).
const SAVE_MAX_BYTES: usize = 64 * 1024;

static STARTED: OnceLock<Instant> = OnceLock::new();
static ERRORS: Mutex<ErrorRing> = Mutex::new(ErrorRing::new());
static LAST_UPDATE: Mutex<Option<(Instant, UpdateCheck)>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Marca a abertura do app (tempo aberto, R7).
pub fn init() {
    STARTED.get_or_init(Instant::now);
}

/// Guarda um erro recente: só a área, o código fixo e o horário (R12, R16).
/// Código fora da lista vira `unknown`. Nunca espera outro lock.
pub fn record(area: Area, code: &str) {
    lock(&ERRORS).push(area, code, Instant::now());
}

/// Resultado da última consulta de atualização (R11), só na memória.
pub fn update_checked(result: UpdateCheck) {
    *lock(&LAST_UPDATE) = Some((Instant::now(), result));
}

type CmdResult<T> = Result<T, String>;

fn ensure_unlocked(app: &AppHandle) -> CmdResult<()> {
    if app.state::<AppState>().lock().locked {
        Err(tr("Desbloqueie o Papeo primeiro.").into())
    } else {
        Ok(())
    }
}

/// Copiado do estado sob o lock: os fatos da lista e, à parte, o que só
/// serve para a varredura e para achar a memória de cada conta.
struct Copied {
    config: ConfigFacts,
    accounts: Vec<AccountFacts>,
    ids: Vec<String>,
    available: bool,
}

fn site_state(s: ServiceStatus) -> SiteState {
    match s {
        ServiceStatus::Ok => SiteState::Ok,
        ServiceStatus::Sleeping => SiteState::Sleeping,
        ServiceStatus::LoggedOut => SiteState::LoggedOut,
        ServiceStatus::Unresponsive => SiteState::Unresponsive,
    }
}

fn mail_state(s: &MailStatus) -> MailState {
    match s {
        MailStatus::Connecting => MailState::Connecting,
        MailStatus::Ok => MailState::Ok,
        // O texto do detalhe nunca entra (R10).
        MailStatus::Offline { .. } => MailState::Offline,
        MailStatus::Auth => MailState::Auth,
        MailStatus::NoPassword => MailState::NoPassword,
    }
}

fn copy_state(app: &AppHandle, identity: Option<&mut Identity>) -> Copied {
    let state = app.state::<AppState>();
    let inner = state.lock();
    let now = now_secs();
    let mut accounts = Vec::with_capacity(inner.config.services.len());
    let mut ids = Vec::with_capacity(inner.config.services.len());
    for s in &inner.config.services {
        let loaded = app.get_webview(&s.id).is_some();
        let live = if s.mail.is_some() {
            Some(
                inner
                    .mail
                    .get(&s.id)
                    .map_or(MailState::Connecting, |m| mail_state(&m.status)),
            )
        } else if s.talk.is_some() {
            Some(
                inner
                    .talk
                    .get(&s.id)
                    .map_or(MailState::Connecting, |m| mail_state(&m.status)),
            )
        } else {
            None
        };
        let runtime = AccountRuntime {
            loaded,
            state: Some(site_state(status_of(&inner, &s.id, loaded))),
            detached: inner.detached.contains(&s.id),
            reader: inner.reader(&s.id),
            mail: live,
            memory_bytes: None,
            probes: inner
                .health
                .get(&s.id)
                .filter(|_| loaded)
                .map(|h| h.probes.view())
                .unwrap_or_default(),
        };
        accounts.push(AccountFacts::new(s, now, runtime));
        ids.push(s.id.clone());
    }
    if let Some(id) = identity {
        for s in &inner.config.services {
            id.add(&s.name);
            id.add(&s.id);
            id.add(&s.session);
            id.add_url(&s.url);
            if let Some(ua) = &s.user_agent {
                id.add(ua);
            }
            if let Some(m) = &s.mail {
                id.add_url(&m.host);
                id.add_address(&m.user);
                id.add_url(&m.smtp().host);
            }
            if let Some(t) = &s.talk {
                id.add_url(&t.server);
                id.add_address(&t.user);
                id.add(&t.uid);
            }
        }
        if let Some(dir) = &inner.config.settings.downloads_dir {
            id.add_path(dir);
        }
        if let Some(author) = &inner.config.settings.annotation_author {
            id.add(author);
        }
    }
    Copied {
        config: ConfigFacts::from_settings(&inner.config.settings),
        accounts,
        ids,
        available: matches!(inner.update, UpdateStatus::Available { .. }),
    }
}

/// Nome do usuário e do computador e pasta pessoal (R15).
fn add_system_identity(app: &AppHandle, id: &mut Identity) {
    for var in ["USERNAME", "USER", "LOGNAME", "COMPUTERNAME", "HOSTNAME"] {
        if let Ok(v) = std::env::var(var) {
            id.add(&v);
        }
    }
    for var in ["USERPROFILE", "HOME"] {
        if let Ok(v) = std::env::var(var) {
            id.add_path(&v);
        }
    }
    if let Ok(host) = sysinfo::System::host_name() {
        id.add(&host);
    }
    if let Ok(home) = app.path().home_dir() {
        id.add_path(&home.to_string_lossy());
    }
    id.add_path(&crate::downloads::downloads_dir(app).to_string_lossy());
}

/// Identidade completa, só para a varredura; nunca é guardada.
fn identity(app: &AppHandle) -> Identity {
    let mut id = Identity::new();
    copy_state(app, Some(&mut id));
    add_system_identity(app, &mut id);
    id
}

fn os_code() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

fn webview_version() -> String {
    let engine = if cfg!(target_os = "macos") {
        "webkit"
    } else if cfg!(windows) {
        "webview2"
    } else {
        "webkitgtk"
    };
    let version = tauri::webview_version().unwrap_or_default();
    format!("{engine} {version}")
}

/// Monta o relatório e varre (deve rodar fora da thread principal: a
/// memória e o tema esperam respostas dela).
fn generate(app: &AppHandle) -> DiagnosticReport {
    let mut id = Identity::new();
    let copied = copy_state(app, Some(&mut id));
    add_system_identity(app, &mut id);
    // Fora do lock do estado (R17: só leitura).
    let memory = crate::memory::report(app);
    let dark = app
        .get_webview_window("main")
        .and_then(|w| w.theme().ok())
        .map(|t| matches!(t, tauri::Theme::Dark));
    let mut accounts = copied.accounts;
    for (a, sid) in accounts.iter_mut().zip(&copied.ids) {
        a.runtime.memory_bytes = memory.services.get(sid).copied();
    }
    let now = Instant::now();
    let started = *STARTED.get_or_init(Instant::now);
    let last = *lock(&LAST_UPDATE);
    let errors = lock(&ERRORS).recent(now);
    let input = ReportInput {
        app: AppFacts {
            version: app.package_info().version.to_string(),
            release: !cfg!(debug_assertions),
            uptime_minutes: core::minutes(now.saturating_duration_since(started)),
        },
        system: SystemFacts {
            os: os_code(),
            os_version: sysinfo::System::os_version().unwrap_or_default(),
            arch: std::env::consts::ARCH,
            webview: webview_version(),
            lang: papeo_core::i18n::lang(),
            dark,
        },
        config: copied.config,
        accounts,
        updates: UpdateFacts {
            last: last.map_or(UpdateCheck::Never, |(_, r)| r),
            minutes_ago: last.map(|(at, _)| core::minutes(now.saturating_duration_since(at))),
            available: copied.available,
        },
        errors,
    };
    let (text, removed) = core::scrub(&core::build(&input), &id);
    DiagnosticReport { text, removed }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticReport {
    /// Texto já varrido, como a pré-visualização mostra.
    pub text: String,
    /// Trechos trocados por `[removido]` (R15).
    pub removed: usize,
}

/// Relatório para a pré-visualização (R2). Recusado com o app bloqueado
/// (R19).
#[tauri::command]
pub async fn diagnostic_report(app: AppHandle) -> CmdResult<DiagnosticReport> {
    ensure_unlocked(&app)?;
    tauri::async_runtime::spawn_blocking(move || generate(&app))
        .await
        .map_err(|e| e.to_string())
}

/// Grava o texto mostrado num `.txt` escolhido no diálogo do sistema (R4).
/// O texto recebido passa de novo pela varredura (a interface poderia
/// mandar outro). `false` se a pessoa cancelou.
#[tauri::command]
pub async fn diagnostic_save(webview: Webview, text: String) -> CmdResult<bool> {
    let app = webview.app_handle().clone();
    ensure_unlocked(&app)?;
    if text.len() > SAVE_MAX_BYTES {
        return Err(tr("O relatório é grande demais para salvar.").into());
    }
    let label = webview.label().to_string();
    let scan_app = app.clone();
    let text = tauri::async_runtime::spawn_blocking(move || {
        let id = identity(&scan_app);
        core::scrub(&text, &id).0
    })
    .await
    .map_err(|e| e.to_string())?;
    let picked = {
        use tauri_plugin_dialog::DialogExt;
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let mut dialog = app
                .dialog()
                .file()
                .add_filter(tr("Texto"), &["txt"])
                .set_file_name("papeo-diagnostico.txt");
            if let Some(w) = app.get_webview_window(&label) {
                dialog = dialog.set_parent(&w);
            } else if let Some(w) = app.get_webview_window("main") {
                dialog = dialog.set_parent(&w);
            }
            dialog.blocking_save_file().and_then(|p| p.into_path().ok())
        })
        .await
        .map_err(|e| e.to_string())?
    };
    let Some(mut path) = picked else {
        return Ok(false);
    };
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
    {
        let mut name = path.into_os_string();
        name.push(".txt");
        path = std::path::PathBuf::from(name);
        // O diálogo confirmou a troca do nome digitado, não deste.
        if path.exists() {
            return Err(tr("Já existe um arquivo com esse nome.").into());
        }
    }
    // Bloqueou enquanto o diálogo estava aberto: não grava.
    ensure_unlocked(&app)?;
    tauri::async_runtime::spawn_blocking(move || std::fs::write(&path, text.as_bytes()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|_| tr("Não foi possível salvar o arquivo.").to_string())?;
    Ok(true)
}
