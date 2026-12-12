//! Tempo de uso por conta (spec 33), em `usage.json` na pasta de dados:
//! só neste computador, fora do backup e da sincronização. Lock próprio
//! (nunca junto do `AppState`); o laço de manutenção soma a cada 15 s e
//! grava a cada 5 min se mudou, e ao sair.

use crate::state::AppState;
use chrono::Datelike;
use papeo_core::tr;
use papeo_core::usage::{
    usage_tick, UsageLog, UsageMeter, UsageProbe, UsageTick, USAGE_FILE_MAX, USAGE_KEEP_DAYS,
};
use serde::Serialize;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;
use tauri::{AppHandle, Manager};

/// Segundos somados por volta da manutenção.
const STEP: u32 = 15;
/// Voltas entre gravações (5 min).
const SAVE_EVERY: u64 = 20;

pub struct Usage {
    path: PathBuf,
    started: Instant,
    inner: Mutex<Inner>,
    /// Uma gravação por vez (o arquivo temporário é um só).
    saving: Mutex<()>,
}

#[derive(Default)]
struct Inner {
    meter: Option<UsageMeter>,
    dirty: bool,
    /// Quantos `forget`/`clear` já passaram: a volta que leu a conta fora
    /// deste lock descarta a soma se algum passou no meio.
    forgets: u64,
}

pub fn init(app: &AppHandle, path: PathBuf) {
    app.manage(Usage::new(path));
}

fn today() -> i32 {
    chrono::Local::now().date_naive().num_days_from_ce()
}

/// Lê no máximo um byte além do limite: arquivo maior é descartado sem
/// ir inteiro para a memória (R12).
fn read_limited(path: &Path) -> Vec<u8> {
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut bytes = Vec::new();
    let _ = file.take(USAGE_FILE_MAX as u64 + 1).read_to_end(&mut bytes);
    bytes
}

impl Usage {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            started: Instant::now(),
            inner: Mutex::new(Inner::default()),
            saving: Mutex::new(()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn meter<'a>(&self, inner: &'a mut Inner) -> &'a mut UsageMeter {
        inner
            .meter
            .get_or_insert_with(|| UsageMeter::new(UsageLog::parse(&read_limited(&self.path))))
    }

    fn forgets(&self) -> u64 {
        self.lock().forgets
    }

    /// Aplica o que a volta viu. `forgets`: o contador lido antes de olhar
    /// o `AppState`; se um `forget` passou no meio, a soma é descartada.
    fn record(&self, forgets: u64, now: u64, day: i32, seen: UsageTick<'_>) {
        let mut inner = self.lock();
        let seen = match seen {
            UsageTick::Count(_) if inner.forgets != forgets => UsageTick::Skip,
            other => other,
        };
        let m = self.meter(&mut inner);
        let mut changed = m.tick(now, day, STEP, seen);
        changed |= m.log.prune(day);
        if changed {
            inner.dirty = true;
        }
    }

    /// Com a opção desligada, os dias vencidos saem do mesmo jeito (R5, R9).
    fn prune(&self, day: i32) {
        let mut inner = self.lock();
        if self.meter(&mut inner).log.prune(day) {
            inner.dirty = true;
        }
    }

    /// Grava, se algo mudou desde a última vez.
    fn save(&self, day: i32) -> Result<(), String> {
        let _saving = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        let body = {
            let mut inner = self.lock();
            if !inner.dirty {
                return Ok(());
            }
            inner.dirty = false;
            inner.meter.as_mut().map(|m| {
                m.log.prune(day);
                m.log.encode()
            })
        };
        let Some(body) = body else {
            return Ok(());
        };
        crate::secrets::write_private(&self.path, &body).inspect_err(|_| {
            // Tenta de novo na próxima gravação.
            self.lock().dirty = true;
        })
    }

    fn forget(&self, id: &str, day: i32) -> Result<(), String> {
        {
            let mut inner = self.lock();
            inner.forgets += 1;
            if self.meter(&mut inner).forget(id) {
                inner.dirty = true;
            }
        }
        self.save(day)
    }

    fn forget_all(&self) -> Result<(), String> {
        let _saving = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut inner = self.lock();
            inner.forgets += 1;
            inner.dirty = false;
            match inner.meter.as_mut() {
                Some(m) => m.clear(),
                None => inner.meter = Some(UsageMeter::default()),
            }
        }
        let gone = |path: &Path| match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
        // Sobra de uma gravação interrompida também sai.
        let result = gone(&self.path).and(gone(&self.path.with_extension("tmp-papeo")));
        if result.is_err() {
            // A memória já está vazia: a próxima gravação sobrescreve o
            // arquivo que não saiu.
            self.lock().dirty = true;
        }
        result
    }

    fn view(&self, day: i32, shown: &HashSet<String>) -> UsageView {
        let mut inner = self.lock();
        let log = &self.meter(&mut inner).log;
        UsageView {
            today: rows(log.totals(day, 1), shown),
            week: rows(log.totals(day, USAGE_KEEP_DAYS), shown),
        }
    }
}

/// Uma volta da manutenção (`n`: número da volta). `slept`: o computador
/// acabou de dormir; `main_visible`: janela principal visível e não
/// minimizada (lido fora de qualquer lock).
pub fn tick(app: &AppHandle, n: u64, slept: bool, main_visible: bool) {
    let Some(usage) = app.try_state::<Usage>() else {
        return;
    };
    let forgets = usage.forgets();
    let (enabled, locked, detached, focused, overlay, active) = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        (
            inner.config.settings.usage_tracking,
            inner.locked,
            inner.detached_focus.clone(),
            inner.window_focused,
            inner.overlay,
            inner.active.clone(),
        )
    };
    let day = today();
    if enabled {
        let probe = UsageProbe {
            locked,
            asleep: slept || crate::idle::display_asleep(),
            idle_secs: crate::idle::system_idle().map(|d| d.as_secs()),
            detached_focus: detached.as_deref(),
            window_focused: focused,
            main_visible,
            overlay,
            active: active.as_deref(),
        };
        let now = usage.started.elapsed().as_secs();
        usage.record(forgets, now, day, usage_tick(&probe));
    }
    if n.is_multiple_of(SAVE_EVERY) {
        if !enabled {
            usage.prune(day);
        }
        log_err(usage.save(day));
    }
}

fn log_err(result: Result<(), String>) {
    if let Err(err) = result {
        eprintln!("papeo: não deu para gravar o tempo de uso: {err}");
    }
}

/// Grava o que mudou (saída do app).
pub fn save(app: &AppHandle) {
    if let Some(usage) = app.try_state::<Usage>() {
        log_err(usage.save(today()));
    }
}

/// Conta removida, com os dados apagados ou fora do backup restaurado
/// (R10). Devolve a falha de gravação para quem quiser avisar.
pub fn forget(app: &AppHandle, id: &str) -> Result<(), String> {
    match app.try_state::<Usage>() {
        Some(usage) => usage.forget(id, today()),
        None => Ok(()),
    }
}

/// `forget` que só registra a falha no log (o resto da limpeza segue).
pub fn forget_logged(app: &AppHandle, id: &str) {
    if let Err(err) = forget(app, id) {
        eprintln!("papeo: tempo de uso de {id} ficou no disco: {err}");
    }
}

/// "Apagar histórico" e "Esqueci o PIN": zera a memória e apaga o arquivo.
pub fn forget_all(app: &AppHandle) -> Result<(), String> {
    match app.try_state::<Usage>() {
        Some(usage) => usage.forget_all(),
        None => Ok(()),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageRow {
    pub id: String,
    pub secs: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageView {
    pub today: Vec<UsageRow>,
    pub week: Vec<UsageRow>,
}

fn rows(totals: Vec<(String, u32)>, shown: &HashSet<String>) -> Vec<UsageRow> {
    totals
        .into_iter()
        .filter(|(id, _)| shown.contains(id))
        .map(|(id, secs)| UsageRow { id, secs })
        .collect()
}

/// Tempo de hoje e dos 7 dias, só das contas que existem e estão no modo
/// atual (R6–R8). Recusa com o app bloqueado (R13).
#[tauri::command]
pub async fn get_usage(app: AppHandle) -> Result<UsageView, String> {
    let shown: HashSet<String> = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        if inner.locked {
            return Err(tr("Desbloqueie o Papeo primeiro.").into());
        }
        let mode = inner.current_mode();
        inner
            .config
            .services
            .iter()
            .filter(|s| mode.allows(s.context))
            .map(|s| s.id.clone())
            .collect()
    };
    let view = app.state::<Usage>().view(today(), &shown);
    // Bloqueou enquanto lia: nada sai (R13).
    if app.state::<AppState>().lock().locked {
        return Err(tr("Desbloqueie o Papeo primeiro.").into());
    }
    Ok(view)
}

/// "Apagar histórico" (R7).
#[tauri::command]
pub async fn clear_usage(app: AppHandle) -> Result<(), String> {
    if app.state::<AppState>().lock().locked {
        return Err(tr("Desbloqueie o Papeo primeiro.").into());
    }
    forget_all(&app)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> (Usage, PathBuf) {
        let dir = std::env::temp_dir().join(format!("papeo-usage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("usage.json");
        (Usage::new(path.clone()), path)
    }

    fn on_disk(path: &Path) -> UsageLog {
        UsageLog::parse(&std::fs::read(path).unwrap())
    }

    #[test]
    fn a_forget_during_the_tick_drops_the_sum() {
        let (u, path) = store("race");
        u.record(u.forgets(), 15, 100, UsageTick::Count("a"));
        u.save(100).unwrap();
        // A volta lê o contador e o `AppState`; a conta sai no meio.
        let seen = u.forgets();
        u.forget("a", 100).unwrap();
        u.record(seen, 30, 100, UsageTick::Count("a"));
        u.save(100).unwrap();
        assert!(on_disk(&path).days.is_empty());
        // Volta seguinte, contador em dia: soma de novo.
        u.record(u.forgets(), 45, 100, UsageTick::Count("b"));
        u.save(100).unwrap();
        assert_eq!(on_disk(&path).totals(100, 1), vec![("b".into(), 15)]);
    }

    #[test]
    fn saving_prunes_old_days_and_skips_when_clean() {
        let (u, path) = store("prune");
        u.record(u.forgets(), 15, 90, UsageTick::Count("a"));
        u.save(90).unwrap();
        assert!(!on_disk(&path).days.is_empty());
        // Opção desligada: a poda da volta de gravação tira o dia vencido.
        u.prune(100);
        u.save(100).unwrap();
        assert!(on_disk(&path).days.is_empty());
        // Nada mudou: não regrava.
        std::fs::remove_file(&path).unwrap();
        u.save(100).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn forget_all_removes_the_file_and_the_leftover() {
        let (u, path) = store("wipe");
        u.record(u.forgets(), 15, 100, UsageTick::Count("a"));
        u.save(100).unwrap();
        let tmp = path.with_extension("tmp-papeo");
        std::fs::write(&tmp, b"sobra").unwrap();
        u.forget_all().unwrap();
        assert!(!path.exists() && !tmp.exists());
        assert!(u
            .view(100, &HashSet::from(["a".to_owned()]))
            .today
            .is_empty());
    }

    #[test]
    fn a_huge_file_starts_empty() {
        let (u, path) = store("huge");
        std::fs::write(&path, vec![b' '; USAGE_FILE_MAX + 10]).unwrap();
        assert!(u.view(100, &HashSet::new()).week.is_empty());
        assert_eq!(read_limited(&path).len(), USAGE_FILE_MAX + 1);
    }
}
