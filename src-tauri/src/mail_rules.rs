//! Regras para e-mails novos (spec 71): roda com o Papeo aberto, também
//! bloqueado, na conexão de leitura quando ela está livre. O que já foi
//! visto fica em `mail-rules.json`, só neste computador e sem textos dos
//! e-mails. Lock próprio, nunca junto do `AppState`.
use crate::state::{now_secs, AppState};
use papeo_core::communication::Scope;
use papeo_core::i18n::{tr, trf};
use papeo_core::mail::{ImapError, MailAccount, STALE_MARK};
use papeo_core::mailbox::{Role, RuleRun};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use tauri::{AppHandle, Emitter, Manager};

/// O aviso de e-mail novo adianta a rodada; sem ele (conta silenciada pelo
/// provedor, abas do Gmail), a rodada sai mesmo assim.
const EVERY_SECS: u64 = 10 * 60;
const RETRY_SECS: u64 = 60;
const FAILED_SECS: u64 = 60 * 60;
/// Rodadas em que uma recusa talvez passageira segura a leva (cerca de uma
/// hora); depois, as mensagens ficam na Caixa de Entrada com o aviso.
const REFUSED_MAX: u32 = 5;
/// Marcas guardadas por conta (as mais novas).
const DONE_MAX: usize = 500;
/// Levas numa rodada: o resto fica para a próxima.
const BATCHES: usize = 10;

/// Até onde as regras já foram numa conta.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Seen {
    /// `usuário@servidor:porta`: outra conta no mesmo lugar começa de novo.
    login: String,
    validity: Option<u32>,
    last: u32,
    done: Vec<String>,
}

type File = BTreeMap<String, Seen>;

pub struct RuleState {
    path: PathBuf,
    /// `None`: ainda não lido.
    file: Mutex<Option<File>>,
    /// Quantas vezes algo foi esquecido: uma rodada que começou antes não
    /// grava a conta de volta.
    forgets: AtomicU64,
}

#[derive(Default)]
struct Plan {
    /// Em segundos.
    at: u64,
    asked: bool,
    fails: u32,
    /// Login recusado: só a hora marcada ou um login que deu certo tenta de
    /// novo (insistir pode bloquear a conta).
    refused: bool,
    /// Rodadas seguidas em que o servidor recusou mover ou marcar.
    refusals: u32,
}

/// Como terminou a rodada numa conta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Done,
    /// A conexão estava ocupada, ou ficou e-mail para a próxima.
    Again,
    Failed,
    Refused,
}

impl Plan {
    fn ready(&self, now: u64) -> bool {
        // `at` longe demais: o relógio do computador voltou.
        (self.asked && self.fails == 0 && !self.refused)
            || now >= self.at
            || self.at > now + FAILED_SECS
    }

    fn next(&mut self, now: u64, outcome: Outcome) {
        self.fails = match outcome {
            Outcome::Failed => self.fails.saturating_add(1),
            _ => 0,
        };
        self.refused = outcome == Outcome::Refused;
        self.at = now
            + match outcome {
                Outcome::Done => EVERY_SECS,
                Outcome::Again => RETRY_SECS,
                Outcome::Failed => (RETRY_SECS << self.fails.min(6)).min(FAILED_SECS),
                Outcome::Refused => FAILED_SECS,
            };
    }
}

static PLANS: LazyLock<Mutex<HashMap<String, Plan>>> = LazyLock::new(Default::default);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Pastas de destino que faltam e já foram avisadas nesta execução.
static WARNED: LazyLock<Mutex<HashSet<(String, String)>>> = LazyLock::new(Default::default);

fn plan<T>(id: &str, f: impl FnOnce(&mut Plan) -> T) -> T {
    let mut plans = PLANS.lock().unwrap_or_else(|e| e.into_inner());
    f(plans.entry(id.to_owned()).or_default())
}

pub fn init(app: &AppHandle, path: PathBuf) {
    app.manage(RuleState {
        path,
        file: Mutex::new(None),
        forgets: AtomicU64::new(0),
    });
}

/// Muda o arquivo e grava. Falha ao gravar volta ao que estava: a rodada
/// seguinte repete (as ações já feitas não têm efeito de novo).
fn change<T>(state: &RuleState, f: impl FnOnce(&mut File) -> T) -> Result<T, String> {
    let mut guard = state.file.lock().unwrap_or_else(|e| e.into_inner());
    let before = guard.clone().unwrap_or_else(|| read(&state.path));
    let mut file = before.clone();
    let out = f(&mut file);
    if file != before {
        let body = serde_json::to_vec(&file).map_err(|e| e.to_string())?;
        if let Err(e) = papeo_core::write_atomic(&state.path, &body) {
            *guard = Some(before);
            return Err(e);
        }
    }
    *guard = Some(file);
    Ok(out)
}

fn read(path: &std::path::Path) -> File {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn login(account: &MailAccount) -> String {
    format!("{}@{}:{}", account.user, account.host, account.port)
}

fn add_done(seen: &mut Seen, done: &[String]) {
    seen.done.extend(done.iter().cloned());
    let extra = seen.done.len().saturating_sub(DONE_MAX);
    seen.done.drain(..extra);
}

/// Chegou e-mail novo na conta.
pub fn new_mail(id: &str) {
    plan(id, |p| p.asked = true);
}

/// O login da conta deu certo: a espera da recusa acabou.
pub fn logged_in(id: &str) {
    plan(id, |p| {
        if p.refused {
            *p = Plan::default();
        }
    });
}

/// As regras mudaram. `restart`: não havia nenhuma ligada, então o que
/// chegou até agora conta como antigo.
pub fn changed(app: &AppHandle, id: &str, restart: bool) {
    if restart {
        let _ = forget(app, id);
    }
    WARNED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(i, _)| i != id);
    plan(id, |p| {
        // Uma recusa de login não some por mudar as regras.
        p.asked = true;
        p.fails = 0;
        p.refusals = 0;
    });
}

/// "Aplicar agora" antes da primeira rodada: cria a entrada da conta, onde
/// ficam as marcas do que for tratado. A que já existe não muda.
pub fn begin(
    app: &AppHandle,
    scope: &Scope,
    account: &MailAccount,
    last: u32,
    validity: Option<u32>,
) {
    let Some(state) = app.try_state::<RuleState>() else {
        return;
    };
    // Conta que saiu no meio não volta para o arquivo.
    if !crate::mail_cache::has_mail(app, &scope.id) {
        return;
    }
    let _ = change(&state, |file| {
        start(file, &scope.id, login(account), last, validity)
    });
}

fn start(file: &mut File, id: &str, login: String, last: u32, validity: Option<u32>) {
    if file.get(id).is_some_and(|s| s.login == login) {
        return;
    }
    let seen = Seen {
        login,
        validity,
        last,
        done: Vec::new(),
    };
    file.insert(id.to_owned(), seen);
}

/// Mensagens tratadas por "Aplicar agora": devolvidas pela pessoa, ficam.
pub fn remember(app: &AppHandle, scope: &Scope, done: &[String]) {
    let Some(state) = app.try_state::<RuleState>() else {
        return;
    };
    let _ = change(&state, |file| {
        if let Some(seen) = file.get_mut(&scope.id) {
            add_done(seen, done);
        }
    });
}

pub fn forget(app: &AppHandle, id: &str) -> Result<(), String> {
    match app.try_state::<RuleState>() {
        Some(state) => {
            state.forgets.fetch_add(1, Ordering::SeqCst);
            change(&state, |file| file.remove(id)).map(|_| ())
        }
        None => Ok(()),
    }
}

/// "Esqueci o PIN" e backup restaurado: o arquivo inteiro sai, e as regras
/// recomeçam do e-mail mais novo.
pub fn forget_all(app: &AppHandle) -> Result<(), String> {
    let Some(state) = app.try_state::<RuleState>() else {
        return Ok(());
    };
    state.forgets.fetch_add(1, Ordering::SeqCst);
    let mut guard = state.file.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(File::new());
    match std::fs::remove_file(&state.path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn wanted(app: &AppHandle) -> Vec<Scope> {
    let state = app.state::<AppState>();
    let inner = state.lock();
    inner
        .config
        .services
        .iter()
        .filter(|s| {
            // Senha recusada no vigia: esperar a pessoa ou ele.
            let auth = inner
                .mail
                .get(&s.id)
                .is_some_and(|l| l.status == crate::state::MailStatus::Auth);
            !auth
                && s.mail
                    .as_ref()
                    .is_some_and(|m| m.rules.iter().any(|r| r.enabled))
        })
        .map(Scope::of)
        .collect()
}

/// A cada 15 s (laço de manutenção): uma rodada por vez.
pub fn tick(app: &AppHandle) {
    let now = now_secs();
    let mut ready = wanted(app);
    ready.retain(|scope| plan(&scope.id, |p| p.ready(now)));
    if ready.is_empty() || RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        struct Done;
        impl Drop for Done {
            fn drop(&mut self) {
                RUNNING.store(false, Ordering::SeqCst);
            }
        }
        let _done = Done;
        for scope in ready {
            plan(&scope.id, |p| p.asked = false);
            let outcome = account(&app, &scope);
            plan(&scope.id, |p| p.next(now_secs(), outcome));
        }
    });
}

/// Uma conta.
fn account(app: &AppHandle, scope: &Scope) -> Outcome {
    let Some(state) = app.try_state::<RuleState>() else {
        return Outcome::Done;
    };
    let forgets = state.forgets.load(Ordering::SeqCst);
    let mut touched = false;
    let mut outcome = Outcome::Again;
    let mut failed = Vec::new();
    let mut unmarked = false;
    for _ in 0..BATCHES {
        let Ok(before) = change(&state, |file| file.get(&scope.id).cloned()) else {
            outcome = Outcome::Failed;
            break;
        };
        let mut run = RuleRun::default();
        let mut reached = false;
        // `Some(seen)`: primeira vez (ou pasta recriada), só marca de onde
        // começar.
        let step = crate::mailbox::with_reader_idle(app, &scope.id, |r, live| {
            reached = true;
            let Some(inbox) = r.role_path(Role::Inbox)? else {
                return Ok((None, true));
            };
            // Relidas com a conexão presa: renomear uma pasta muda as regras
            // enquanto a segura (spec 73, R3), e `live` é de antes da espera.
            let rules = {
                let state = app.state::<AppState>();
                let inner = state.lock();
                let mail = inner.service(&scope.id).ok().and_then(|s| s.mail.as_ref());
                mail.map(|m| m.rules.clone()).unwrap_or_default()
            };
            let done = match before.as_ref().filter(|s| s.login == login(live)) {
                None => Vec::new(),
                Some(seen) => {
                    match r.rules_after(
                        &inbox,
                        seen.validity,
                        seen.last,
                        &rules,
                        &seen.done,
                        &mut run,
                    ) {
                        // Pasta recriada no servidor: os UIDs são outros.
                        Err(ImapError::Stale) => seen.done.clone(),
                        other => return other.map(|()| (None, false)),
                    }
                }
            };
            let (last, validity) = r.newest(&inbox)?;
            let start = Seen {
                login: login(live),
                validity,
                last,
                done,
            };
            Ok((Some(start), false))
        });
        touched |= run.acted;
        // Só as recusas contam aqui: rede caída não gasta as tentativas.
        let refused = run.refused
            && plan(&scope.id, |p| {
                p.refusals += 1;
                p.refusals <= REFUSED_MAX
            });
        if !refused {
            unmarked |= run.unmarked;
            failed.append(&mut run.failed);
        }
        let (next, end) = match step {
            // Conexão com uma ação da pessoa.
            Ok(None) => break,
            // Sem Caixa de Entrada.
            Ok(Some((None, true))) => (None, Some(Outcome::Done)),
            Ok(Some((Some(start), _))) => (Some(start), Some(Outcome::Done)),
            Ok(Some((None, false))) => {
                if !refused {
                    plan(&scope.id, |p| p.refusals = 0);
                }
                let next = before.clone().map(|mut seen| {
                    if !refused {
                        seen.last = run.last;
                    }
                    add_done(&mut seen, &run.done);
                    seen
                });
                let end = match (refused, run.more) {
                    (true, _) => Some(Outcome::Failed),
                    (false, false) => Some(Outcome::Done),
                    (false, true) => None,
                };
                (next, end)
            }
            Err(e) => {
                debug_assert!(!e.starts_with(STALE_MARK));
                // O que a leva fez antes de cair já conta como tratado.
                let next = before
                    .clone()
                    .filter(|_| !run.done.is_empty())
                    .map(|mut seen| {
                        add_done(&mut seen, &run.done);
                        seen
                    });
                let end = if reached || crate::mailbox::is_offline(&e) {
                    Outcome::Failed
                } else {
                    Outcome::Refused
                };
                (next, Some(end))
            }
        };
        if let Some(next) = next {
            // A conta que saiu, ou as regras trocadas, durante a leva
            // (`forget`) não voltam com a entrada de antes. Quem chama
            // `forget` já tirou a conta da configuração.
            let live = crate::mail_cache::has_mail(app, &scope.id);
            let written = change(&state, |file| {
                if live
                    && state.forgets.load(Ordering::SeqCst) == forgets
                    && file.get(&scope.id) == before.as_ref()
                {
                    file.insert(scope.id.clone(), next);
                }
            });
            if written.is_err() {
                outcome = Outcome::Failed;
                break;
            }
        }
        if let Some(end) = end {
            outcome = end;
            break;
        }
    }
    if touched {
        let _ = app.emit_to(crate::state::UI_WEBVIEW, "papeo://mail-rules", &scope.id);
    }
    let first = |key: &str| {
        WARNED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert((scope.id.clone(), key.to_owned()))
    };
    for folder in failed {
        if first(&folder) {
            crate::scheduled::notice(
                app,
                &scope.id,
                trf(
                    "Uma regra de e-mail não funcionou: a pasta {pasta} não existe mais ou recusou a mensagem. Os e-mails ficaram na Caixa de Entrada.",
                    &[("pasta", &folder)],
                ),
            );
        }
    }
    // Nenhuma pasta tem nome vazio.
    if unmarked && first("") {
        crate::scheduled::notice(
            app,
            &scope.id,
            tr("Uma regra de e-mail não funcionou: o servidor recusou marcar a mensagem. Os e-mails ficaram na Caixa de Entrada.").into(),
        );
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> RuleState {
        let dir = std::env::temp_dir().join(format!("papeo-rules-{}", papeo_core::new_item_id()));
        std::fs::create_dir_all(&dir).unwrap();
        RuleState {
            path: dir.join("mail-rules.json"),
            file: Mutex::new(None),
            forgets: AtomicU64::new(0),
        }
    }

    #[test]
    fn a_refused_login_waits_an_hour_and_failures_slow_down() {
        let mut p = Plan::default();
        p.next(1000, Outcome::Refused);
        p.asked = true;
        assert!(!p.ready(1000 + FAILED_SECS - 1) && p.ready(1000 + FAILED_SECS));
        // `tick` limpa o pedido antes de cada rodada.
        p.asked = false;
        p.next(1000, Outcome::Done);
        assert!(!p.ready(1001));
        p.asked = true;
        assert!(p.ready(1001));
        // Com falhas, e-mail novo não apressa.
        let mut waits = Vec::new();
        for _ in 0..7 {
            p.next(1000, Outcome::Failed);
            waits.push(p.at - 1000);
        }
        assert_eq!(waits, [120, 240, 480, 960, 1920, 3600, 3600]);
        assert!(!p.ready(1001));
    }

    #[test]
    fn applying_first_creates_the_entry_and_never_moves_an_old_one() {
        let mut file = File::new();
        start(&mut file, "a", "eu@x:993".into(), 40, Some(7));
        add_done(file.get_mut("a").unwrap(), &["m1".into()]);
        start(&mut file, "a", "eu@x:993".into(), 90, Some(7));
        assert_eq!((file["a"].last, file["a"].done.len()), (40, 1));
        // Outra conta no mesmo serviço: começa de novo.
        start(&mut file, "a", "ela@x:993".into(), 90, Some(1));
        assert_eq!((file["a"].last, file["a"].done.len()), (90, 0));
    }

    #[test]
    fn progress_survives_a_restart_and_a_failed_write_does_not_advance() {
        let s = state();
        change(&s, |f| {
            f.insert(
                "a".into(),
                Seen {
                    last: 7,
                    ..Default::default()
                },
            )
        })
        .unwrap();
        *s.file.lock().unwrap() = None;
        assert_eq!(change(&s, |f| f["a"].last).unwrap(), 7);
        // Pasta de dados sumiu: não grava, e a memória não avança.
        std::fs::remove_dir_all(s.path.parent().unwrap()).unwrap();
        std::fs::write(s.path.parent().unwrap(), b"x").unwrap();
        assert!(change(&s, |f| f.get_mut("a").unwrap().last = 9).is_err());
        assert_eq!(change(&s, |f| f["a"].last).unwrap(), 7);
        std::fs::remove_file(s.path.parent().unwrap()).unwrap();
    }

    #[test]
    fn keeps_only_the_newest_marks() {
        let mut seen = Seen::default();
        let marks: Vec<String> = (0..DONE_MAX + 10).map(|n| n.to_string()).collect();
        add_done(&mut seen, &marks);
        assert_eq!(seen.done.len(), DONE_MAX);
        assert_eq!(seen.done.last(), marks.last());
    }
}
