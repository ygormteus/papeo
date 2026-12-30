//! Lembrete de e-mail sem resposta (spec 65): cria a pendência "Aguardando
//! retorno" depois do envio e a conclui quando a resposta chega. Só lê o
//! servidor da própria conta e nunca envia nada.
use crate::state::{now_secs, AppState};
use papeo_core::communication::Scope;
use papeo_core::i18n::tr;
use papeo_core::mail::MailAccount;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager};

const DAY_MS: u64 = 86_400_000;
/// Intervalo entre duas procuras sem novidade.
const EVERY_SECS: u64 = 10 * 60;
/// Conexão ocupada: tenta de novo mais cedo. Sem rede, dobra a cada falha.
const RETRY_SECS: u64 = 60;
/// Login recusado (como o vigia) e teto da espera sem rede: insistir pode
/// bloquear a conta.
const REFUSED_SECS: u64 = 60 * 60;
/// Buscas recusadas em seguida que encerram a rodada da conta.
const ERRORS_MAX: u32 = 3;
/// Folga entre dois lembretes, para a ação da pessoa pegar a conexão.
const BREATH: Duration = Duration::from_millis(100);
/// Procura pouco antes do prazo, para não avisar de um e-mail já respondido.
const BEFORE_DUE_MS: u64 = 90_000;
/// Vencido há mais que isto: para de procurar.
const GIVE_UP_MS: u64 = 30 * DAY_MS;
/// Lembretes conferidos por conta em cada procura (os de prazo mais novo).
const BATCH: usize = 100;
/// Esperas pela cópia em Enviados (alguns provedores a guardam depois).
const LOOK_AFTER: [u64; 4] = [0, 2, 5, 15];

/// O e-mail que acabou de sair.
pub struct Sent {
    pub message_id: String,
    pub subject: String,
    /// Primeiro destinatário: como a pessoa escreveu e só o endereço.
    pub person: String,
    pub peer: String,
    /// Quando foi montado, em segundos (o `Date` da mensagem).
    pub built: i64,
}

fn same_login(scope: &Scope, live: &MailAccount) -> bool {
    scope.mail.as_ref().is_some_and(|(user, host, port)| {
        *user == live.user && *host == live.host && *port == live.port
    })
}

/// Cria a pendência sem segurar quem enviou. O envio já terminou: falhar
/// aqui só avisa (R8).
pub fn after_send(app: &AppHandle, scope: Scope, sent: Sent, days: u32) {
    let app = app.clone();
    let created = now_secs() * 1000;
    std::thread::spawn(move || {
        let mut copy = None;
        for (i, wait) in LOOK_AFTER.into_iter().enumerate() {
            std::thread::sleep(Duration::from_secs(wait));
            // O servidor pode ter trocado o identificador: só depois de dar
            // tempo de a cópia certa aparecer.
            let loose = (i >= 2).then_some((sent.subject.as_str(), sent.peer.as_str(), sent.built));
            let found = crate::mailbox::with_reader(&app, &scope.id, |r, live| {
                if !same_login(&scope, live) {
                    return Ok(None);
                }
                r.find_sent(&sent.message_id, loose)
            });
            if let Ok(Some(found)) = found {
                copy = Some(found);
                break;
            }
        }
        let tracked = copy.is_some();
        let row = papeo_core::communication::reminder(
            &papeo_core::new_item_id(),
            copy,
            &sent.subject,
            &sent.person,
            &sent.peer,
            created,
            created + u64::from(days) * DAY_MS,
        );
        let saved = crate::communication::automatic(&app, &scope, true, |s, board| {
            board.change(s, row, false, |_| true).map(|()| true)
        });
        match saved {
            Ok(_) if tracked => new_mail(&scope.id),
            Ok(_) => crate::scheduled::notice(
                &app,
                &scope.id,
                tr("O lembrete foi criado, mas a cópia do e-mail não foi achada em Enviados. O Papeo não vai reconhecer a resposta sozinho.").into(),
            ),
            Err(_) => crate::scheduled::notice(
                &app,
                &scope.id,
                tr("O e-mail foi enviado, mas o lembrete não pôde ser criado.").into(),
            ),
        }
    });
}

/// Próxima procura de uma conta. Cada conta tem a sua: uma que falha não
/// apressa nem atrasa as outras.
#[derive(Default)]
struct Plan {
    /// Em segundos.
    at: u64,
    /// O prazo aberto mais próximo, em ms.
    due: Option<u64>,
    /// Falhas de rede seguidas.
    fails: u32,
    /// Chegou e-mail (ou lembrete novo) depois da última procura.
    asked: bool,
    /// A conta foi recusada: nem e-mail novo apressa outra tentativa.
    refused: bool,
}

/// Como terminou a procura numa conta.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Outcome {
    Complete,
    /// A conexão de leitura estava com uma ação da pessoa.
    Busy,
    Offline,
    /// Não deu para abrir a conta (senha recusada, por exemplo).
    Refused,
}

static PLANS: LazyLock<Mutex<HashMap<String, Plan>>> = LazyLock::new(Default::default);
static RUNNING: AtomicBool = AtomicBool::new(false);

fn plan<T>(id: &str, f: impl FnOnce(&mut Plan) -> T) -> T {
    let mut plans = PLANS.lock().unwrap_or_else(|e| e.into_inner());
    f(plans.entry(id.to_owned()).or_default())
}

impl Plan {
    fn ready(&self, now: u64) -> bool {
        // `at` longe demais: o relógio do computador voltou.
        (self.asked && !self.refused)
            || now >= self.at
            || self.at > now + REFUSED_SECS
            || self.due.is_some_and(|d| now * 1000 + BEFORE_DUE_MS >= d)
    }

    /// Depois de uma procura em `now`: `dues` são os prazos ainda abertos.
    fn next(&mut self, now: u64, outcome: Outcome, dues: impl Iterator<Item = u64>) {
        self.fails = match outcome {
            Outcome::Offline => self.fails.saturating_add(1),
            _ => 0,
        };
        self.refused = outcome == Outcome::Refused;
        self.at = now
            + match outcome {
                Outcome::Complete => EVERY_SECS,
                Outcome::Busy => RETRY_SECS,
                Outcome::Offline => (RETRY_SECS << (self.fails - 1).min(6)).min(REFUSED_SECS),
                Outcome::Refused => REFUSED_SECS,
            };
        // O que vence agora já foi conferido; em falha, o prazo não apressa.
        self.due = match outcome {
            Outcome::Complete | Outcome::Busy => {
                dues.filter(|d| *d > now * 1000 + BEFORE_DUE_MS).min()
            }
            _ => None,
        };
    }
}

/// Chegou e-mail novo na conta: pode ser uma resposta. A procura sai no
/// próximo `tick`, que junta os que chegam perto um do outro.
pub fn new_mail(id: &str) {
    plan(id, |p| p.asked = true);
}

/// A cada 15 s (laço de manutenção): procura nas contas em que chegou a
/// hora, uma rodada por vez.
pub fn tick(app: &AppHandle) {
    let now = now_secs();
    let accounts: Vec<(Scope, Vec<String>)> = app
        .state::<AppState>()
        .lock()
        .config
        .services
        .iter()
        .filter_map(|s| {
            let mail = s.mail.as_ref()?;
            let own = std::iter::once(&mail.user).chain(&mail.aliases);
            Some((Scope::of(s), own.cloned().collect()))
        })
        .collect();
    let mut ready = accounts;
    ready.retain(|(scope, _)| plan(&scope.id, |p| p.ready(now)));
    if ready.is_empty() || RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        /// Libera a próxima rodada mesmo se esta parar no meio.
        struct Done;
        impl Drop for Done {
            fn drop(&mut self) {
                RUNNING.store(false, Ordering::SeqCst);
            }
        }
        let _done = Done;
        for (scope, own) in ready {
            // Antes de procurar: o que chegar durante a procura pede outra.
            plan(&scope.id, |p| p.asked = false);
            let now = now_secs();
            let (outcome, dues) = account(&app, &scope, &own, now * 1000);
            plan(&scope.id, |p| p.next(now, outcome, dues.into_iter()));
        }
    });
}

/// Confere os lembretes de uma conta. Devolve os prazos que continuam abertos.
fn account(app: &AppHandle, scope: &Scope, own: &[String], now: u64) -> (Outcome, Vec<u64>) {
    let mut open = Vec::new();
    let read = crate::communication::automatic(app, scope, false, |_, board| {
        open = board.reminders();
        Ok(false)
    });
    if read.is_err() {
        return (Outcome::Complete, Vec::new());
    }
    open.retain(|r| r.due.is_none_or(|d| d + GIVE_UP_MS > now));
    open.sort_by_key(|r| std::cmp::Reverse(r.due));
    open.truncate(BATCH);
    let mut dues: Vec<u64> = open.iter().filter_map(|r| r.due).collect();
    let mut errors = 0;
    for (i, r) in open.iter().enumerate() {
        if i > 0 {
            // Um lembrete por vez, com uma folga: quem abre uma mensagem não
            // espera a rodada inteira.
            std::thread::sleep(BREATH);
        }
        let mut reached = false;
        let found = crate::mailbox::with_reader_idle(app, &scope.id, |reader, live| {
            reached = true;
            if !same_login(scope, live) {
                return Ok(false);
            }
            reader.answered(&r.sent, own)
        });
        match found {
            Ok(Some(true)) => {
                errors = 0;
                let closed = crate::communication::automatic(app, scope, false, |s, board| {
                    board.answered(s, &r.key)
                });
                if let (Ok(_), Some(due)) = (closed, r.due) {
                    if let Some(at) = dues.iter().position(|d| *d == due) {
                        dues.swap_remove(at);
                    }
                }
            }
            Ok(Some(false)) => errors = 0,
            Ok(None) => return (Outcome::Busy, dues),
            Err(e) if crate::mailbox::is_offline(&e) => return (Outcome::Offline, dues),
            Err(_) if !reached => return (Outcome::Refused, dues),
            // Busca que este servidor recusa: o lembrete só vence. Recusas
            // seguidas encerram a rodada (cada uma pode custar um login).
            Err(_) => {
                errors += 1;
                if errors >= ERRORS_MAX {
                    return (Outcome::Complete, dues);
                }
            }
        }
    }
    (Outcome::Complete, dues)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_runs_on_schedule_and_right_before_the_due_date() {
        let mut p = Plan::default();
        assert!(p.ready(1000));
        p.next(1000, Outcome::Complete, [2_000_000, 1_090_000].into_iter());
        // O que vence em 90 s acabou de ser conferido.
        assert_eq!(p.due, Some(2_000_000));
        assert!(!p.ready(1000 + EVERY_SECS - 1));
        assert!(p.ready(1000 + EVERY_SECS));
        p.next(1000, Outcome::Complete, [1_300_000].into_iter());
        assert!(!p.ready(1209));
        assert!(p.ready(1210));
        // E-mail novo adianta a procura.
        p.next(1000, Outcome::Complete, std::iter::empty());
        assert!(!p.ready(1001));
        p.asked = true;
        assert!(p.ready(1001));
        p.asked = false;
        // Relógio que voltou não deixa a procura parada.
        p.next(1_000_000, Outcome::Complete, std::iter::empty());
        assert!(p.ready(1000));
    }

    #[test]
    fn failures_slow_the_search_down() {
        let mut p = Plan::default();
        // Conexão ocupada: tenta em um minuto.
        p.next(1000, Outcome::Busy, std::iter::empty());
        assert!(!p.ready(1059) && p.ready(1060));
        // Sem rede: espera cada vez mais, até uma hora.
        let mut waits = Vec::new();
        for _ in 0..8 {
            p.next(1000, Outcome::Offline, [1_300_000].into_iter());
            waits.push(p.at - 1000);
        }
        assert_eq!(waits, [60, 120, 240, 480, 960, 1920, 3600, 3600]);
        // Login recusado: uma hora, e o prazo próximo não apressa.
        p.next(1000, Outcome::Refused, [1_300_000].into_iter());
        assert!(!p.ready(1000 + REFUSED_SECS - 1) && p.ready(1000 + REFUSED_SECS));
        p.asked = true;
        assert!(!p.ready(1001));
        p.next(5000, Outcome::Offline, std::iter::empty());
        assert_eq!(p.at, 5060);
    }
}
