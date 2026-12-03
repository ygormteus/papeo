//! Tempo de uso por conta (spec 33): segundos por dia local e por conta,
//! só dos últimos 7 dias. Sem Tauri: o app decide a cada volta da
//! manutenção qual conta está em uso e chama `UsageMeter::tick`.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

/// Versão do arquivo `usage.json`.
pub const USAGE_VERSION: u32 = 1;
/// Dias guardados: hoje e os 6 anteriores.
pub const USAGE_KEEP_DAYS: i32 = 7;
/// Arquivo maior que isto é lixo: começa do zero.
pub const USAGE_FILE_MAX: usize = 256 * 1024;
/// Teto de um dia (segundos).
const DAY_MAX: u32 = 86_400;
/// Sem uso do sistema a partir disto, a pessoa saiu (R3, R4).
pub const USAGE_IDLE_SECS: u64 = 120;

/// Segundos por conta em cada dia (`day`: dias desde a era comum, na data
/// local, como `chrono::NaiveDate::num_days_from_ce`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UsageLog {
    pub version: u32,
    pub days: BTreeMap<i32, BTreeMap<String, u32>>,
}

impl UsageLog {
    /// Lê o arquivo; ilegível, grande demais ou de versão mais nova começa
    /// vazio (R12).
    pub fn parse(bytes: &[u8]) -> Self {
        if bytes.len() > USAGE_FILE_MAX {
            return Self::default();
        }
        match serde_json::from_slice::<UsageLog>(bytes) {
            Ok(mut log) if log.version <= USAGE_VERSION => {
                for day in log.days.values_mut() {
                    day.retain(|_, secs| *secs > 0);
                    for secs in day.values_mut() {
                        *secs = (*secs).min(DAY_MAX);
                    }
                }
                log.days.retain(|_, d| !d.is_empty());
                log
            }
            _ => Self::default(),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut log = self.clone();
        log.version = USAGE_VERSION;
        serde_json::to_vec(&log).unwrap_or_default()
    }

    pub fn add(&mut self, day: i32, id: &str, secs: u32) {
        let total = self
            .days
            .entry(day)
            .or_default()
            .entry(id.to_owned())
            .or_default();
        *total = total.saturating_add(secs).min(DAY_MAX);
    }

    /// Devolve até `secs` somados à conta naquele dia (sem passar de zero).
    pub fn take_back(&mut self, day: i32, id: &str, secs: u32) {
        let Some(accounts) = self.days.get_mut(&day) else {
            return;
        };
        if let Some(total) = accounts.get_mut(id) {
            *total = total.saturating_sub(secs);
            if *total == 0 {
                accounts.remove(id);
            }
        }
        if accounts.is_empty() {
            self.days.remove(&day);
        }
    }

    /// Tira os dias fora da janela de 7 dias (R5). `true` se tirou algo.
    pub fn prune(&mut self, today: i32) -> bool {
        let before = self.days.len();
        self.days
            .retain(|day, _| *day > today - USAGE_KEEP_DAYS && *day <= today);
        self.days.len() != before
    }

    /// Soma dos últimos `days` dias (hoje incluído), da maior para a menor.
    pub fn totals(&self, today: i32, days: i32) -> Vec<(String, u32)> {
        let mut sum: BTreeMap<&str, u32> = BTreeMap::new();
        for (_, accounts) in self.days.range(today - days + 1..=today) {
            for (id, secs) in accounts {
                let total = sum.entry(id).or_default();
                *total = total.saturating_add(*secs);
            }
        }
        let mut rows: Vec<(String, u32)> =
            sum.into_iter().map(|(id, s)| (id.to_owned(), s)).collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        rows
    }

    /// Conta removida (R10). `true` se havia algo dela.
    pub fn forget(&mut self, id: &str) -> bool {
        let mut found = false;
        for accounts in self.days.values_mut() {
            found |= accounts.remove(id).is_some();
        }
        self.days.retain(|_, d| !d.is_empty());
        found
    }
}

/// O que a volta da manutenção viu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageTick<'a> {
    /// Esta conta está em uso.
    Count(&'a str),
    /// Sem uso do sistema há este tanto de segundos (passou do limite).
    Idle(u64),
    /// Nada conta nesta volta (bloqueado, outro app, Início…).
    Skip,
}

/// O que o app sabe numa volta da manutenção (R2, R3).
#[derive(Debug, Clone, Copy, Default)]
pub struct UsageProbe<'a> {
    pub locked: bool,
    /// Tela apagada ou o computador acabou de dormir.
    pub asleep: bool,
    /// Segundos sem uso do sistema; `None` se o sistema não informa.
    pub idle_secs: Option<u64>,
    /// Conta da janela separada em foco.
    pub detached_focus: Option<&'a str>,
    pub window_focused: bool,
    /// Janela principal visível e não minimizada.
    pub main_visible: bool,
    /// Um modal da interface cobre a conta.
    pub overlay: bool,
    /// Conta ativa na janela principal (na divisão, a metade em foco).
    pub active: Option<&'a str>,
}

/// Qual conta está em uso agora, se alguma.
pub fn usage_tick<'a>(p: &UsageProbe<'a>) -> UsageTick<'a> {
    // A ausência vem antes do bloqueio e da tela apagada: quem saiu e teve a
    // tela apagada (ou o app bloqueado) antes dos 2 min ainda tem o tempo
    // parado descontado (R4).
    match p.idle_secs {
        Some(idle) if idle >= USAGE_IDLE_SECS => return UsageTick::Idle(idle),
        None => return UsageTick::Skip,
        Some(_) => {}
    }
    if p.locked || p.asleep {
        return UsageTick::Skip;
    }
    if let Some(id) = p.detached_focus {
        return UsageTick::Count(id);
    }
    match p.active {
        Some(id) if p.window_focused && p.main_visible && !p.overlay => UsageTick::Count(id),
        _ => UsageTick::Skip,
    }
}

/// Registro mais as últimas somas, para devolver o tempo de quem saiu sem
/// mexer no computador (R4).
#[derive(Debug, Default)]
pub struct UsageMeter {
    pub log: UsageLog,
    /// (instante em segundos, dia, conta, segundos) das últimas somas.
    recent: VecDeque<(u64, i32, String, u32)>,
}

impl UsageMeter {
    pub fn new(log: UsageLog) -> Self {
        Self {
            log,
            recent: VecDeque::new(),
        }
    }

    /// Aplica uma volta. `now`: segundos de um relógio que só anda para a
    /// frente; `step`: segundos somados por volta. `true` se mudou o log.
    pub fn tick(&mut self, now: u64, day: i32, step: u32, seen: UsageTick<'_>) -> bool {
        let changed = match seen {
            UsageTick::Count(id) => {
                self.log.add(day, id, step);
                self.recent.push_back((now, day, id.to_owned(), step));
                true
            }
            UsageTick::Idle(idle) => {
                // Somas feitas depois do último toque no computador.
                let since = now.saturating_sub(idle);
                let mut changed = false;
                for (at, day, id, secs) in std::mem::take(&mut self.recent) {
                    if at > since {
                        self.log.take_back(day, &id, secs);
                        changed = true;
                    }
                }
                changed
            }
            UsageTick::Skip => false,
        };
        // Poda depois do desconto: só importa o que cabe numa ausência que
        // acabou de passar do limite, com folga para uma volta atrasada.
        let horizon = USAGE_IDLE_SECS + 12 * u64::from(step);
        self.recent
            .retain(|(at, ..)| now.saturating_sub(*at) <= horizon);
        changed
    }

    pub fn forget(&mut self, id: &str) -> bool {
        self.recent.retain(|(_, _, i, _)| i != id);
        self.log.forget(id)
    }

    pub fn clear(&mut self) {
        self.recent.clear();
        self.log = UsageLog::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe<'a>() -> UsageProbe<'a> {
        UsageProbe {
            idle_secs: Some(0),
            window_focused: true,
            main_visible: true,
            active: Some("a"),
            ..Default::default()
        }
    }

    #[test]
    fn counts_the_account_in_use() {
        assert_eq!(usage_tick(&probe()), UsageTick::Count("a"));
        // Janela separada em foco vale mais que a principal sem foco.
        let p = UsageProbe {
            detached_focus: Some("b"),
            window_focused: false,
            ..probe()
        };
        assert_eq!(usage_tick(&p), UsageTick::Count("b"));
    }

    #[test]
    fn skips_when_nobody_is_using_an_account() {
        let cases = [
            UsageProbe {
                locked: true,
                ..probe()
            },
            UsageProbe {
                asleep: true,
                ..probe()
            },
            UsageProbe {
                idle_secs: None,
                ..probe()
            },
            UsageProbe {
                window_focused: false,
                ..probe()
            },
            UsageProbe {
                main_visible: false,
                ..probe()
            },
            UsageProbe {
                overlay: true,
                ..probe()
            },
            UsageProbe {
                active: None,
                ..probe()
            },
        ];
        for p in cases {
            assert_eq!(usage_tick(&p), UsageTick::Skip, "{p:?}");
        }
        let locked_detached = UsageProbe {
            locked: true,
            detached_focus: Some("b"),
            ..probe()
        };
        assert_eq!(usage_tick(&locked_detached), UsageTick::Skip);
        let away = UsageProbe {
            idle_secs: Some(130),
            ..probe()
        };
        assert_eq!(usage_tick(&away), UsageTick::Idle(130));
        // Tela apagada ou app bloqueado antes dos 2 min: o desconto vem igual.
        for p in [
            UsageProbe {
                asleep: true,
                ..away
            },
            UsageProbe {
                locked: true,
                ..away
            },
        ] {
            assert_eq!(usage_tick(&p), UsageTick::Idle(130), "{p:?}");
        }
        let almost = UsageProbe {
            idle_secs: Some(119),
            ..probe()
        };
        assert_eq!(usage_tick(&almost), UsageTick::Count("a"));
    }

    #[test]
    fn sums_per_day_and_ranks() {
        let mut log = UsageLog::default();
        log.add(100, "a", 15);
        log.add(100, "b", 45);
        log.add(99, "a", 60);
        log.add(90, "a", 999);
        assert_eq!(log.totals(100, 1), vec![("b".into(), 45), ("a".into(), 15)]);
        assert_eq!(log.totals(100, 7), vec![("a".into(), 75), ("b".into(), 45)]);
        log.add(100, "a", DAY_MAX);
        assert_eq!(log.days[&100]["a"], DAY_MAX);
    }

    #[test]
    fn keeps_only_seven_days() {
        let mut log = UsageLog::default();
        for day in 90..=100 {
            log.add(day, "a", 10);
        }
        assert!(log.prune(100));
        assert_eq!(
            log.days.keys().copied().collect::<Vec<_>>(),
            (94..=100).collect::<Vec<_>>()
        );
        assert!(!log.prune(100));
        // Relógio que voltou: dia "do futuro" também sai.
        log.add(105, "a", 10);
        assert!(log.prune(100));
        assert!(!log.days.contains_key(&105));
    }

    #[test]
    fn takes_back_the_time_spent_away() {
        let mut m = UsageMeter::default();
        // Usou até t=60; depois parou de mexer (último toque em t=60).
        for t in (15..=60).step_by(15) {
            assert!(m.tick(t, 100, 15, UsageTick::Count("a")));
        }
        for t in (75..=165).step_by(15) {
            m.tick(t, 100, 15, UsageTick::Count("a"));
        }
        assert_eq!(m.log.days[&100]["a"], 165);
        // t=180: 120 s sem uso → devolve o que foi somado depois de t=60.
        assert!(m.tick(180, 100, 15, UsageTick::Idle(120)));
        assert_eq!(m.log.days[&100]["a"], 60);
        // Continua fora: nada mais a devolver.
        assert!(!m.tick(195, 100, 15, UsageTick::Idle(135)));
        assert_eq!(m.log.days[&100]["a"], 60);
    }

    #[test]
    fn take_back_survives_a_late_idle() {
        // A volta que vê a ausência chega atrasada (idle já em 200 s): as
        // somas depois do último toque ainda são devolvidas.
        let mut m = UsageMeter::default();
        for t in (15..=180).step_by(15) {
            m.tick(t, 100, 15, UsageTick::Count("a"));
        }
        assert!(m.tick(240, 100, 15, UsageTick::Idle(200)));
        assert_eq!(m.log.days[&100]["a"], 30);
    }

    #[test]
    fn take_back_crosses_midnight_and_never_goes_negative() {
        let mut m = UsageMeter::default();
        m.tick(15, 100, 15, UsageTick::Count("a"));
        m.tick(30, 101, 15, UsageTick::Count("a"));
        m.log.take_back(101, "a", 5);
        m.tick(150, 101, 15, UsageTick::Idle(140));
        assert!(m.log.days.is_empty());
    }

    #[test]
    fn split_counts_only_the_focused_pane() {
        // Tela dividida em 3 (spec 44, R16): só o painel em foco soma, e a
        // troca de foco vale na volta seguinte; nunca dois ao mesmo tempo.
        let mut m = UsageMeter::default();
        for (now, focused) in [(15, "a"), (30, "b"), (45, "b"), (60, "c")] {
            let p = UsageProbe {
                active: Some(focused),
                ..probe()
            };
            m.tick(now, 100, 15, usage_tick(&p));
        }
        let mut totals = m.log.totals(100, 1);
        totals.sort();
        assert_eq!(
            totals,
            vec![("a".into(), 15), ("b".into(), 30), ("c".into(), 15)]
        );
    }

    #[test]
    fn forget_and_clear() {
        let mut m = UsageMeter::default();
        m.tick(15, 100, 15, UsageTick::Count("a"));
        m.tick(30, 100, 15, UsageTick::Count("b"));
        assert!(m.forget("a"));
        assert!(!m.forget("a"));
        assert_eq!(m.log.totals(100, 7), vec![("b".into(), 15)]);
        // A devolução não ressuscita a conta esquecida.
        m.tick(150, 100, 15, UsageTick::Idle(140));
        assert!(m.log.days.is_empty());
        m.tick(165, 100, 15, UsageTick::Count("c"));
        m.clear();
        assert!(m.log.days.is_empty());
    }

    #[test]
    fn reads_tolerantly() {
        let mut log = UsageLog::default();
        log.add(100, "a", 30);
        let back = UsageLog::parse(&log.encode());
        assert_eq!(back.totals(100, 1), vec![("a".into(), 30)]);
        assert_eq!(back.version, USAGE_VERSION);
        assert_eq!(UsageLog::parse(b"nao e json"), UsageLog::default());
        assert_eq!(UsageLog::parse(b""), UsageLog::default());
        let newer = br#"{"version":99,"days":{"100":{"a":30}}}"#;
        assert_eq!(UsageLog::parse(newer), UsageLog::default());
        let huge = vec![b' '; USAGE_FILE_MAX + 1];
        assert_eq!(UsageLog::parse(&huge), UsageLog::default());
        let odd = br#"{"version":1,"days":{"100":{"a":999999,"b":0}}}"#;
        let odd = UsageLog::parse(odd);
        assert_eq!(odd.days[&100].get("a"), Some(&DAY_MAX));
        assert!(!odd.days[&100].contains_key("b"));
    }
}
