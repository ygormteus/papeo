//! Política de RAM. Só decide com dados já coletados; não chama a janela
//! nem espera pela thread principal com o estado travado.
use crate::memory::MemoryReport;
use crate::state::{DownloadState, Inner};
use papeo_core::{MemoryPolicy, MemoryProfile, Service};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

const MIB: u64 = 1024 * 1024;
// Dá tempo para o último sinal do editor e para uma troca rápida de aba.
const GRACE: Duration = Duration::from_secs(60);

/// A lista de abertura é recalculada entre criações para respeitar mudanças
/// feitas durante a restauração escalonada.
pub fn restore_ids(inner: &Inner) -> Vec<String> {
    let settings = &inner.config.settings;
    let mut remaining = match settings.memory_profile {
        MemoryProfile::Economy => 0,
        profile => profile.web_limit(),
    };
    let mut pinned = Vec::new();
    let mut automatic = Vec::new();
    for service in &inner.config.services {
        let id = &service.id;
        if inner.reader(id) {
            continue;
        }
        match service.memory_policy {
            MemoryPolicy::Always => pinned.push(id.clone()),
            MemoryPolicy::Automatic
                if remaining > 0
                    && inner.config.open.contains(id)
                    && !(settings.sleep_outside_mode
                        && !inner.current_mode().allows(service.context)) =>
            {
                automatic.push(id.clone());
                remaining -= 1;
            }
            _ => {}
        }
    }
    if let Some(active) = &inner.active {
        pinned.sort_by_key(|id| id != active);
        automatic.sort_by_key(|id| id != active);
    }
    pinned.extend(automatic);
    pinned
}

/// Sem senha e após falhas de conexão, a mesma regra cobre todos os
/// caminhos que podem ter deixado o site dormindo, inclusive o orçamento.
pub fn mail_fallback(inner: &Inner, id: &str) -> bool {
    inner.service(id).is_ok_and(|s| {
        s.memory_policy != MemoryPolicy::OnDemand
            && s.mail.as_ref().is_some_and(|m| {
                m.sleep_site
                    || inner.sleeping_mail.contains(id)
                    || s.memory_policy == MemoryPolicy::Always
                    || inner.config.settings.memory_profile != MemoryProfile::Performance
                    || inner.config.settings.memory_budget_mb != 0
                    || s.hibernate_after_minutes != 0
                    || inner.config.settings.sleep_outside_mode
            })
    })
}

/// Uma sinalização positiva não perde a validade só porque o motor
/// congelou os temporizadores de uma página oculta.
pub fn busy(inner: &Inner, id: &str) -> bool {
    inner
        .downloads
        .iter()
        .any(|d| d.service_id == id && d.state == DownloadState::Downloading)
        || inner.health.get(id).is_some_and(|h| {
            h.media_active
                || h.has_draft
                || h.media_at.is_some_and(|t| t.elapsed() < crate::MEDIA_GRACE)
                || h.draft_at.is_some_and(|t| t.elapsed() < GRACE)
        })
}

fn eligible(inner: &Inner, service: &Service) -> bool {
    let id = &service.id;
    service.memory_policy != MemoryPolicy::Always
        && !inner.on_screen(id)
        && !busy(inner, id)
        // Quando o IMAP falha, o site é o canal alternativo de avisos.
        && !(service.memory_policy == MemoryPolicy::Automatic && service.mail.is_some() && !inner.mail_live(id))
        && !inner.pending_chat.contains_key(id)
        && inner.last_used.get(id).is_some_and(|t| t.elapsed() >= GRACE)
}

fn idle_due(inner: &Inner, service: &Service, idle: Duration) -> bool {
    let settings = &inner.config.settings;
    if service.memory_policy == MemoryPolicy::OnDemand
        || (settings.sleep_outside_mode && !inner.current_mode().allows(service.context))
    {
        return true;
    }
    if inner.mail_live(&service.id)
        && service.mail.as_ref().is_some_and(|m| {
            m.sleep_site
                || (settings.memory_profile != MemoryProfile::Performance
                    && inner.reader(&service.id))
        })
        && idle >= crate::mail::SLEEP_SITE_AFTER
    {
        return true;
    }
    let minutes = match service.hibernate_after_minutes {
        0 => settings.memory_profile.idle_minutes(),
        custom => custom,
    };
    minutes > 0 && idle >= Duration::from_secs(u64::from(minutes) * 60)
}

pub fn due(
    inner: &Inner,
    loaded: impl Fn(&str) -> bool,
    report: Option<&MemoryReport>,
) -> Vec<String> {
    let settings = &inner.config.settings;
    let budget = u64::from(settings.memory_budget_mb) * MIB;
    let mut total = report.map_or(0, |r| r.app + r.services.values().sum::<u64>());
    let mut automatic = 0;
    let mut candidates = Vec::new();
    let mut due = Vec::new();
    for s in &inner.config.services {
        if !loaded(&s.id) || s.memory_policy == MemoryPolicy::Always {
            continue;
        }
        let bytes = report
            .and_then(|r| r.services.get(&s.id))
            .copied()
            .unwrap_or(0);
        let can_sleep = eligible(inner, s);
        if can_sleep && idle_due(inner, s, inner.last_used[&s.id].elapsed()) {
            due.push(s.id.clone());
            total = total.saturating_sub(bytes);
            continue;
        }
        if s.memory_policy == MemoryPolicy::Automatic {
            automatic += 1;
            if can_sleep {
                candidates.push((inner.last_used[&s.id], &s.id, bytes));
            }
        }
    }
    candidates.sort_by_key(|item| item.0);
    for (_, id, bytes) in candidates {
        let over_count = automatic > settings.memory_profile.web_limit();
        if !over_count && (budget == 0 || total <= budget) {
            break;
        }
        // Uma medição parcial não justifica descartar uma conta não medida.
        if !over_count && bytes == 0 {
            continue;
        }
        due.push(id.clone());
        total = total.saturating_sub(bytes);
        automatic -= 1;
    }
    due
}

fn planned_due(
    inner: &Inner,
    loaded: impl Fn(&str) -> bool,
    report: Option<&MemoryReport>,
    pressure: bool,
) -> Vec<String> {
    let mut result = due(inner, &loaded, report);
    if pressure
        && result.is_empty()
        && inner.config.settings.memory_profile != MemoryProfile::Performance
    {
        // Não antecipar um prazo explícito, nem disputar a última troca rápida.
        if let Some(site) = inner
            .config
            .services
            .iter()
            .filter(|s| {
                s.memory_policy == MemoryPolicy::Automatic
                    && s.hibernate_after_minutes == 0
                    && loaded(&s.id)
                    && eligible(inner, s)
                    && inner.last_used[&s.id].elapsed() >= Duration::from_secs(180)
            })
            .min_by_key(|s| inner.last_used[&s.id])
        {
            result.push(site.id.clone());
        }
    }
    result
}

/// A coleta (quando necessária) termina antes de adquirir o lock.
pub fn enforce(app: &AppHandle, report: Option<&MemoryReport>, pressure: bool) -> Vec<String> {
    let state = app.state::<crate::state::AppState>();
    let planned = Instant::now();
    let mut due = planned_due(
        &state.lock(),
        |id| app.get_webview(id).is_some(),
        report,
        pressure,
    );
    due.retain(|id| crate::webviews::hibernate_idle(app, id, planned));
    due
}

/// Reconfere o uso depois da coleta e entre fechamentos. Uma ativação
/// posterior ao cálculo sempre ganha da manutenção.
pub(super) fn still_idle(inner: &Inner, id: &str, planned: Instant) -> bool {
    inner.service(id).is_ok_and(|s| eligible(inner, s))
        && inner.last_used.get(id).is_some_and(|t| *t <= planned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{DownloadEntry, Health, MailLive, MailStatus, Split, SplitDir};
    use papeo_core::{Config, ServiceKind};

    fn sites(n: usize) -> (Inner, Vec<String>) {
        let mut inner = Inner::new(Config::default());
        let now = Instant::now();
        for i in 0..n {
            let s = Service::new(ServiceKind::Whatsapp, None, None).unwrap();
            inner
                .last_used
                .insert(s.id.clone(), now - Duration::from_secs(300 - i as u64));
            inner.config.open.push(s.id.clone());
            inner.config.services.push(s);
        }
        let ids = inner.config.open.clone();
        (inner, ids)
    }

    #[test]
    fn sustained_pressure_preserves_activity_policies_and_fixed_deadlines() {
        let (mut inner, ids) = sites(5);
        assert!(planned_due(&inner, |_| true, None, true).is_empty());
        inner.config.settings.memory_profile = MemoryProfile::Balanced;
        inner.active = Some(ids[0].clone());
        inner.config.services[1].memory_policy = MemoryPolicy::Always;
        inner.config.services[2].hibernate_after_minutes = 120;
        let mut health = Health::new();
        health.has_draft = true;
        inner.health.insert(ids[3].clone(), health);
        assert!(planned_due(&inner, |_| true, None, false).is_empty());
        assert_eq!(planned_due(&inner, |_| true, None, true), [ids[4].clone()]);
        inner.health.clear();
        assert_eq!(planned_due(&inner, |_| true, None, true), [ids[3].clone()]);
        assert!(planned_due(&inner, |id| id != ids[3] && id != ids[4], None, true).is_empty());
    }

    #[test]
    fn active_site_precedes_background_sites_after_pins() {
        let (mut inner, ids) = sites(3);
        inner.active = Some(ids[2].clone());
        inner.config.services[1].memory_policy = MemoryPolicy::Always;
        assert_eq!(restore_ids(&inner), [1, 2, 0].map(|i| ids[i].clone()));
    }

    #[test]
    fn opening_respects_profile_pins_manual_sleep_and_readers() {
        let (mut inner, ids) = sites(10);
        assert_eq!(restore_ids(&inner), ids);
        inner.config.services[1].memory_policy = MemoryPolicy::OnDemand;
        inner.config.services[2].whatsapp_reader = true;
        inner.config.services[9].memory_policy = MemoryPolicy::Always;
        inner.config.open.remove(3);
        inner.config.settings.memory_profile = MemoryProfile::Balanced;
        let expected = [9, 0, 4, 5, 6, 7].map(|i| ids[i].clone());
        assert_eq!(restore_ids(&inner), expected);
        inner.config.settings.memory_profile = MemoryProfile::Economy;
        assert_eq!(restore_ids(&inner), [ids[9].clone()]);
    }

    #[test]
    fn idle_thresholds_grace_pin_and_per_account_override() {
        let (mut inner, ids) = sites(4);
        inner.config.services[0].memory_policy = MemoryPolicy::OnDemand;
        inner.config.services[1].memory_policy = MemoryPolicy::Always;
        inner.config.services[2].hibernate_after_minutes = 60;
        let now = Instant::now();
        inner.last_used.insert(ids[0].clone(), now);
        assert!(due(&inner, |_| true, None).is_empty());
        for t in inner.last_used.values_mut() {
            *t = now - Duration::from_secs(16 * 60);
        }
        inner.config.settings.memory_profile = MemoryProfile::Balanced;
        assert_eq!(due(&inner, |_| true, None), [ids[0].clone()]);
        inner.config.settings.memory_profile = MemoryProfile::Economy;
        assert_eq!(
            due(&inner, |_| true, None),
            [ids[0].clone(), ids[3].clone()]
        );
        assert!(due(&inner, |_| false, None).is_empty());
        inner.last_used.insert(ids[3].clone(), Instant::now());
        assert!(!still_idle(&inner, &ids[3], now));
    }

    #[test]
    fn limits_start_with_oldest_and_count_memory_only_once() {
        let (mut inner, ids) = sites(7);
        inner.config.services.reverse();
        inner.config.settings.memory_profile = MemoryProfile::Balanced;
        inner.config.services[0].memory_policy = MemoryPolicy::Always;
        assert_eq!(due(&inner, |_| true, None), [ids[0].clone()]);
        inner.config.settings.memory_profile = MemoryProfile::Economy;
        assert_eq!(due(&inner, |_| true, None), ids[..3]);
        inner.config.settings.memory_profile = MemoryProfile::Performance;
        inner.config.settings.memory_budget_mb = 1024;
        let mut report = MemoryReport {
            app: 128 * MIB,
            services: ids.iter().map(|id| (id.clone(), 200 * MIB)).collect(),
        };
        assert_eq!(due(&inner, |_| true, Some(&report)), ids[..3]);
        report.services.remove(&ids[0]);
        assert_eq!(due(&inner, |_| true, Some(&report)), ids[1..3]);
        inner.config.settings.memory_budget_mb = 0;
        assert!(due(&inner, |_| true, Some(&report)).is_empty());
    }

    #[test]
    fn protected_sites_can_exceed_both_limits() {
        let (mut inner, ids) = sites(9);
        inner.config.settings.memory_profile = MemoryProfile::Economy;
        inner.config.settings.memory_budget_mb = 512;
        inner.active = Some(ids[0].clone());
        inner.split = Some(Split {
            dir: SplitDir::Columns,
            panes: ids[..2].to_vec(),
            ratios: vec![0.5],
        });
        inner.detached.insert(ids[2].clone());
        inner.health.insert(
            ids[3].clone(),
            Health {
                has_draft: true,
                ..Health::new()
            },
        );
        inner.health.insert(
            ids[4].clone(),
            Health {
                media_active: true,
                ..Health::new()
            },
        );
        inner.health.insert(
            ids[5].clone(),
            Health {
                media_at: Some(Instant::now()),
                ..Health::new()
            },
        );
        inner.downloads.push_back(DownloadEntry {
            id: 1,
            service_id: ids[6].clone(),
            file_name: String::new(),
            url: String::new(),
            path: Default::default(),
            state: DownloadState::Downloading,
            at: 0,
        });
        inner.config.services[7].memory_policy = MemoryPolicy::Always;
        let report = MemoryReport {
            app: 600 * MIB,
            services: ids.iter().map(|id| (id.clone(), MIB)).collect(),
        };
        assert_eq!(due(&inner, |_| true, Some(&report)), [ids[8].clone()]);
    }

    #[test]
    fn mail_fallback_only_sleeps_when_reader_can_notify() {
        let (mut inner, ids) = sites(1);
        let id = &ids[0];
        inner.config.services[0].mail = Some(
            serde_json::from_str(
                r#"{"host":"mail.example.test","user":"teste","sleepSite":false}"#,
            )
            .unwrap(),
        );
        inner.config.settings.memory_profile = MemoryProfile::Balanced;
        assert!(mail_fallback(&inner, id));
        assert!(due(&inner, |_| true, None).is_empty());
        inner.mail.insert(
            id.clone(),
            MailLive {
                status: MailStatus::Ok,
                unread: 0,
                generation: 1,
            },
        );
        assert_eq!(due(&inner, |_| true, None), ids);
        inner.config.settings.memory_profile = MemoryProfile::Performance;
        assert!(due(&inner, |_| true, None).is_empty());
        assert!(!mail_fallback(&inner, id));
        inner.config.settings.memory_budget_mb = 1024;
        assert!(mail_fallback(&inner, id));
        inner.sleeping_mail.insert(id.clone());
        inner.config.settings.memory_budget_mb = 0;
        assert!(mail_fallback(&inner, id));
        inner.config.services[0].memory_policy = MemoryPolicy::OnDemand;
        assert!(!mail_fallback(&inner, id));
    }

    #[test]
    fn rechecks_activity_between_closures() {
        let (mut inner, ids) = sites(2);
        let id = &ids[1];
        inner
            .last_used
            .insert(id.clone(), Instant::now() - crate::RELOAD_IDLE);
        let planned = Instant::now();
        assert!(crate::reload_due(&inner, id, u64::MAX, false));
        assert!(still_idle(&inner, id, planned));
        inner.active = Some(id.clone());
        assert!(!crate::reload_due(&inner, id, u64::MAX, false));
        assert!(!still_idle(&inner, id, planned));
        inner.active = None;
        inner.health.insert(
            id.clone(),
            Health {
                has_draft: true,
                ..Health::new()
            },
        );
        assert!(!crate::reload_due(&inner, id, u64::MAX, false));
        assert!(!still_idle(&inner, id, planned));
        inner.health.clear();
        inner.last_used.insert(id.clone(), Instant::now());
        assert!(!crate::reload_due(&inner, id, u64::MAX, false));
        assert!(!still_idle(&inner, id, planned));
    }
}
