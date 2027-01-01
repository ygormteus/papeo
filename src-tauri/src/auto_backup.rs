//! Backup automático (spec 76): uma cópia por semana na pasta escolhida, com
//! o Papeo aberto e desbloqueado. Lock próprio, nunca junto do `AppState`.
use crate::state::{now_secs, AppState};
use papeo_core::auto_backup::AutoBackup;
use papeo_core::i18n::tr;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

pub const CHANGED: &str = "papeo://auto-backup-changed";

pub struct AutoBackups {
    path: PathBuf,
    state: Mutex<AutoBackup>,
    /// Uma cópia por vez (a do prazo e a do botão).
    running: AtomicBool,
}

/// O que Configurações mostra.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    dir: Option<PathBuf>,
    last: u64,
    error: Option<String>,
}

pub fn init(app: &AppHandle, path: PathBuf) {
    let state: AutoBackup = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    app.manage(AutoBackups {
        path,
        state: Mutex::new(state.sanitized()),
        running: AtomicBool::new(false),
    });
}

fn backups(app: &AppHandle) -> Result<tauri::State<'_, AutoBackups>, String> {
    app.try_state::<AutoBackups>()
        .ok_or_else(|| tr("Backup automático indisponível.").into())
}

/// Muda e grava. Sem gravar, a mudança não vale.
fn change(b: &AutoBackups, f: impl FnOnce(&mut AutoBackup)) -> Result<(), String> {
    let mut guard = b.state.lock().unwrap_or_else(|e| e.into_inner());
    let mut next = guard.clone();
    f(&mut next);
    let body = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
    papeo_core::write_atomic(&b.path, &body)?;
    *guard = next;
    Ok(())
}

pub fn view(app: &AppHandle) -> Result<View, String> {
    let b = backups(app)?;
    let s = b.state.lock().unwrap_or_else(|e| e.into_inner());
    Ok(View {
        dir: s.dir.clone(),
        last: s.last,
        error: s.error.clone(),
    })
}

/// Liga (ou troca a pasta) e já grava a primeira cópia; `None` desliga e
/// deixa os arquivos (R1, R5).
pub fn set(app: &AppHandle, dir: Option<PathBuf>) -> Result<View, String> {
    if dir
        .as_ref()
        .is_some_and(|d| !d.is_absolute() || !d.is_dir())
    {
        return Err(tr("A pasta do backup não foi encontrada.").into());
    }
    let on = dir.is_some();
    change(&*backups(app)?, |s| {
        s.dir = dir;
        s.last = 0;
        s.tried = 0;
        s.error = None;
    })?;
    if on {
        // Outra cópia em andamento: a desta pasta sai na próxima volta do
        // laço de manutenção.
        attempt(app)?;
    }
    view(app)
}

/// "Esqueci o PIN": desliga e deixa os arquivos.
pub fn forget(app: &AppHandle) -> Result<(), String> {
    match app.try_state::<AutoBackups>() {
        Some(_) => set(app, None).map(|_| ()),
        None => Ok(()),
    }
}

/// Grava uma cópia agora. `Err`: nem tentou; a falha da gravação fica em
/// `View::error`.
pub fn now(app: &AppHandle) -> Result<(), String> {
    if attempt(app)? {
        Ok(())
    } else {
        Err(tr("Um backup já está em andamento.").into())
    }
}

/// `false`: já há uma cópia em andamento.
fn attempt(app: &AppHandle) -> Result<bool, String> {
    struct Done<'a>(&'a AppHandle, &'a AtomicBool);
    impl Drop for Done<'_> {
        fn drop(&mut self) {
            self.1.store(false, Ordering::SeqCst);
            let _ = self.0.emit(CHANGED, ());
        }
    }
    let b = backups(app)?;
    if b.running.swap(true, Ordering::SeqCst) {
        return Ok(false);
    }
    let _done = Done(app, &b.running);
    run(app, &b).map(|()| true)
}

fn run(app: &AppHandle, b: &AutoBackups) -> Result<(), String> {
    let (config, organizer) = {
        let state = app.state::<AppState>();
        // Contas ou tarefas que não abriram: uma cópia incompleta empurraria
        // as boas para fora (R4).
        if state.config_fallback() {
            return Err(
                tr("As contas não puderam ser lidas do disco; o backup não foi feito.").into(),
            );
        }
        let inner = state.lock();
        if inner.locked {
            return Err(tr("Desbloqueie o Papeo primeiro.").into());
        }
        if let Some(err) = &inner.organizer_error {
            return Err(err.clone());
        }
        (inner.config.clone(), inner.organizer.clone())
    };
    let s = b.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let Some(dir) = s.dir.clone() else {
        return Ok(());
    };
    let date = chrono::Local::now().format("%Y-%m-%d").to_string();
    let result = s.write(&dir, &date, crate::organizer::now_ms(), &config, &organizer);
    let at = now_secs();
    let mut guard = b.state.lock().unwrap_or_else(|e| e.into_inner());
    // Trocada ou desligada durante a gravação: o resultado é da outra.
    if guard.dir.as_ref() != Some(&dir) {
        return Ok(());
    }
    // Vale na memória mesmo sem gravar o estado: senão, a cópia se repetiria
    // a cada volta do laço.
    guard.tried = at;
    match result {
        Ok(_) => {
            guard.last = at;
            guard.error = None;
        }
        Err(e) => guard.error = Some(e),
    }
    let body = serde_json::to_vec(&*guard).map_err(|e| e.to_string())?;
    papeo_core::write_atomic(&b.path, &body)
}

/// Laço de manutenção: grava na hora certa, em thread própria (R3, R4).
pub fn tick(app: &AppHandle) {
    let Some(b) = app.try_state::<AutoBackups>() else {
        return;
    };
    let due = b
        .state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .due(now_secs());
    if !due || b.running.load(Ordering::SeqCst) {
        return;
    }
    {
        let state = app.state::<AppState>();
        if state.config_fallback() {
            return;
        }
        let inner = state.lock();
        if inner.locked || inner.organizer_error.is_some() {
            return;
        }
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let _ = now(&app);
    });
}
