//! Memória usada por serviço.
//!
//! - macOS: cada WKWebView tem um processo "WebContent"; o pid vem de
//!   `_webProcessIdentifier` (API privada estável do WebKit).
//! - Windows: cada serviço tem pasta de dados própria, então um processo de
//!   navegador WebView2 próprio. O ambiente informa quais processos somar.
//!
//! No macOS o número é o "footprint" (o mesmo do Monitor de Atividade:
//! inclui memória comprimida e de vídeo, sem contar bibliotecas
//! compartilhadas). No Windows é a memória residente da árvore, aproximada.

use crate::state::AppState;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tauri::{AppHandle, Manager};

#[cfg(windows)]
mod webview2;

/// Verificar a janela somente fora do lock. Uma nova passagem do layout
/// não deve tirar do nível reduzido uma conta que continua na bandeja.
pub fn hidden(window: &tauri::Window) -> bool {
    cfg!(windows)
        && (!window.is_visible().unwrap_or(true) || window.is_minimized().unwrap_or(false))
}

/// A janela principal pode ir para a bandeja sem alteração dos painéis.
#[cfg(windows)]
pub fn main_visibility(app: &AppHandle, visible: bool) {
    let ids: Vec<_> = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        inner
            .config
            .services
            .iter()
            .filter(|s| {
                inner.shown_in_main(&s.id)
                    && !inner.detached.contains(&s.id)
                    && !inner.reader(&s.id)
                    && !inner.overlay
                    && !inner.locked
            })
            .map(|s| s.id.clone())
            .collect()
    };
    for id in ids {
        if let Some(view) = app.get_webview(&id) {
            background(&view, !visible);
        }
    }
}

/// LOW mantém JS e conexões. É uma sugestão, não uma suspensão.
/// A API só existe no WebView2 recente. Falhar não impede exibir a conta.
pub fn background(view: &tauri::Webview, hidden: bool) {
    #[cfg(windows)]
    let _ = view.with_webview(move |platform| {
        let _ = webview2::target(&platform, hidden);
    });
    #[cfg(not(windows))]
    let _ = (view, hidden);
}

struct SiteProcesses {
    root: u32,
    #[cfg(windows)]
    members: Option<Vec<u32>>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MemoryReport {
    /// Bytes por serviço carregado.
    pub services: HashMap<String, u64>,
    /// Processo principal do Papeo (interface e Rust).
    pub app: u64,
}

#[cfg(all(windows, feature = "selftest"))]
pub fn test_browser_pids(
    app: &AppHandle,
    ids: &[String],
) -> Result<std::collections::HashSet<u32>, String> {
    let sites = webview_pids(
        ids.iter()
            .filter_map(|id| Some((id.clone(), app.get_webview(id)?)))
            .collect(),
    );
    if sites.len() != ids.len() {
        return Err("PIDs incompletos".into());
    }
    Ok(sites.into_iter().map(|(_, p)| p.root).collect())
}

/// Pid do processo de cada webview, lido na thread principal: todos os
/// pedidos saem juntos e a espera tem um prazo só (não 2 s por conta).
fn webview_pids(webviews: Vec<(String, tauri::Webview)>) -> Vec<(String, SiteProcesses)> {
    let (tx, rx) = mpsc::channel();
    let mut asked = 0;
    for (id, webview) in webviews {
        let tx = tx.clone();
        if webview
            .with_webview(move |platform| {
                let site = platform_pid(&platform).map(|root| SiteProcesses {
                    root,
                    #[cfg(windows)]
                    members: webview2::members(&platform, root),
                });
                let _ = tx.send((id, site));
            })
            .is_ok()
        {
            asked += 1;
        }
    }
    drop(tx);
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut pids = Vec::with_capacity(asked);
    for _ in 0..asked {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok((id, Some(pid))) => pids.push((id, pid)),
            Ok((_, None)) => {}
            Err(_) => break,
        }
    }
    pids
}

#[cfg(target_os = "macos")]
fn platform_pid(platform: &tauri::webview::PlatformWebview) -> Option<u32> {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    let ptr = platform.inner() as *mut AnyObject;
    // SAFETY: `inner()` é o WKWebView vivo desta webview; o seletor existe no
    // WebKit do macOS 10.13+ e devolve um pid_t.
    let pid: i32 = unsafe {
        let webview = ptr.as_ref()?;
        msg_send![webview, _webProcessIdentifier]
    };
    u32::try_from(pid).ok().filter(|p| *p > 0)
}

#[cfg(windows)]
fn platform_pid(platform: &tauri::webview::PlatformWebview) -> Option<u32> {
    let mut pid = 0u32;
    // SAFETY: chamadas COM no controlador vivo, na thread principal.
    unsafe {
        let core = platform.controller().CoreWebView2().ok()?;
        core.BrowserProcessId(&mut pid).ok()?;
    }
    (pid > 0).then_some(pid)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn platform_pid(_platform: &tauri::webview::PlatformWebview) -> Option<u32> {
    None
}

/// Footprint do processo (macOS), como no Monitor de Atividade.
#[cfg(target_os = "macos")]
fn footprint(pid: u32) -> Option<u64> {
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // SAFETY: `info` tem o tamanho de `rusage_info_v2`, o formato pedido.
    let rc = unsafe {
        libc::proc_pid_rusage(
            i32::try_from(pid).ok()?,
            libc::RUSAGE_INFO_V2,
            info.as_mut_ptr().cast(),
        )
    };
    // SAFETY: preenchido pelo kernel quando rc == 0.
    (rc == 0).then(|| unsafe { info.assume_init() }.ri_phys_footprint)
}

/// Filhos de cada processo. Montado uma vez por relatório (não por
/// serviço: com S serviços e P processos, seria S × P).
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn children_of(system: &System) -> HashMap<Pid, Vec<Pid>> {
    let mut children: HashMap<Pid, Vec<Pid>> = HashMap::new();
    for (pid, process) in system.processes() {
        if let Some(parent) = process.parent() {
            children.entry(parent).or_default().push(*pid);
        }
    }
    children
}

/// Ambientes compartilhados devolvem a mesma árvore para vários perfis.
/// Distribui a soma de cada navegador entre as contas abertas sem perder
/// o resto da divisão. É uma estimativa para a interface, não uma medida
/// individual dos renderizadores.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn distribute(
    sites: &[(String, SiteProcesses)],
    mut measure: impl FnMut(u32) -> Option<u64>,
) -> Option<HashMap<String, u64>> {
    let mut groups = HashMap::<u32, Vec<&str>>::new();
    for (id, site) in sites {
        groups.entry(site.root).or_default().push(id);
    }
    let mut services = HashMap::with_capacity(sites.len());
    for (root, ids) in groups {
        let bytes = measure(root)?;
        let count = ids.len() as u64;
        for (i, id) in ids.into_iter().enumerate() {
            services.insert(
                id.to_owned(),
                bytes / count + u64::from((i as u64) < bytes % count),
            );
        }
    }
    Some(services)
}

/// Soma a memória do processo e de todos os descendentes.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn tree_memory(system: &System, children: &HashMap<Pid, Vec<Pid>>, root: Pid) -> u64 {
    let mut total = 0;
    let mut stack = vec![root];
    while let Some(pid) = stack.pop() {
        if let Some(process) = system.process(pid) {
            total += process.memory();
        }
        if let Some(kids) = children.get(&pid) {
            stack.extend(kids);
        }
    }
    total
}

/// Deve rodar fora da thread principal (espera respostas dela).
pub fn report(app: &AppHandle) -> MemoryReport {
    let ids: Vec<String> = app
        .state::<AppState>()
        .lock()
        .config
        .services
        .iter()
        .map(|s| s.id.clone())
        .collect();
    let webviews = ids
        .into_iter()
        .filter_map(|id| Some((id.clone(), app.get_webview(&id)?)))
        .collect();
    let pids = webview_pids(webviews);

    #[cfg(target_os = "macos")]
    {
        let services = pids
            .into_iter()
            .filter_map(|(id, site)| Some((id, footprint(site.root)?)))
            .collect();
        let app = footprint(std::process::id()).unwrap_or_default();
        return MemoryReport { services, app };
    }

    #[cfg(windows)]
    if let Some(report) = webview2::report(&pids) {
        return report;
    }

    #[cfg(all(windows, feature = "selftest"))]
    eprintln!("SELFTEST memória: compatibilidade por árvore de processos");
    #[allow(unreachable_code)]
    tree_report(pids)
}

/// Compatibilidade com runtimes sem a lista de processos do ambiente.
fn tree_report(pids: Vec<(String, SiteProcesses)>) -> MemoryReport {
    let Ok(mut system) = System::new() else {
        return MemoryReport::default();
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    let children = children_of(&system);
    let services = distribute(&pids, |root| {
        Some(tree_memory(&system, &children, Pid::from_u32(root)))
    })
    .unwrap_or_default();
    let app_memory = system
        .process(Pid::from_u32(std::process::id()))
        .map(|p| p.memory())
        .unwrap_or_default();
    MemoryReport {
        services,
        app: app_memory,
    }
}

#[cfg(test)]
mod process_tests {
    use super::*;
    #[test]
    fn shared_processes_are_charged_once_even_with_an_odd_total() {
        let site = |root| SiteProcesses {
            root,
            #[cfg(windows)]
            members: None,
        };
        let sites = [
            ("a".into(), site(7)),
            ("b".into(), site(8)),
            ("c".into(), site(7)),
        ];
        let mut calls = 0;
        let result = distribute(&sites, |pid| {
            calls += 1;
            Some(u64::from(pid))
        })
        .unwrap();
        assert_eq!(calls, 2);
        assert_eq!((result["a"], result["b"], result["c"]), (4, 8, 3));
        assert!(distribute(&sites, |_| None).is_none());
    }
}
