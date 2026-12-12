use super::{MemoryReport, SiteProcesses};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment8;
use windows::core::{Interface, Owned};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

pub(super) fn target(
    platform: &tauri::webview::PlatformWebview,
    hidden: bool,
) -> windows::core::Result<()> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW as LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL as NORMAL,
    };
    let target = if hidden { LOW } else { NORMAL };
    // SAFETY: controlador vivo e usado exclusivamente na thread da webview.
    unsafe {
        let core = platform
            .controller()
            .CoreWebView2()?
            .cast::<ICoreWebView2_19>()?;
        let mut current = NORMAL;
        core.MemoryUsageTargetLevel(&mut current)?;
        if current != target {
            core.SetMemoryUsageTargetLevel(target)?;
        }
    }
    Ok(())
}

/// Só os PIDs saem da thread da interface. Em runtimes antigos, ou se a
/// coleção mudar durante a leitura, usamos a árvore pelo PID do navegador.
pub(super) fn members(platform: &tauri::webview::PlatformWebview, root: u32) -> Option<Vec<u32>> {
    // SAFETY: objetos COM vivos, na thread da webview; índices dentro de Count.
    unsafe {
        let env = platform
            .environment()
            .cast::<ICoreWebView2Environment8>()
            .ok()?;
        let infos = env.GetProcessInfos().ok()?;
        let mut count = 0;
        infos.Count(&mut count).ok()?;
        let mut pids = vec![root];
        for i in 0..count {
            let mut pid = 0;
            infos.GetValueAtIndex(i).ok()?.ProcessId(&mut pid).ok()?;
            if pid <= 0 {
                return None;
            }
            pids.push(pid as u32);
        }
        pids.sort_unstable();
        pids.dedup();
        (count > 0).then_some(pids)
    }
}

fn resident_bytes(pid: u32) -> Option<u64> {
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    let size = std::mem::size_of_val(&counters) as u32;
    // SAFETY: Owned fecha o handle de consulta em todos os caminhos. O
    // buffer é gravável e tem o tamanho da estrutura esperada pelo Windows.
    unsafe {
        let process = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        GetProcessMemoryInfo(*process, &mut counters, size).ok()?;
    }
    Some(counters.WorkingSetSize as u64)
}

/// Sem consulta global, inclusive no Início sem nenhum site aberto.
pub(super) fn report(sites: &[(String, SiteProcesses)]) -> Option<MemoryReport> {
    let app = resident_bytes(std::process::id())?;
    // Une listas que podem ter mudado entre duas consultas do mesmo ambiente.
    let mut members = std::collections::HashMap::<u32, Vec<u32>>::new();
    for (_, site) in sites {
        members
            .entry(site.root)
            .or_default()
            .extend_from_slice(site.members.as_ref()?);
    }
    let services = super::distribute(sites, |root| {
        let pids = members.get_mut(&root)?;
        pids.sort_unstable();
        pids.dedup();
        pids.iter()
            .map(|pid| resident_bytes(*pid))
            .sum::<Option<u64>>()
    })?;
    Some(MemoryReport { app, services })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_sites_needs_only_the_app() {
        let sample = report(&[]).unwrap();
        assert!(sample.app > 0);
        assert!(sample.services.is_empty());
    }

    #[test]
    fn missing_collection_requests_the_tree_fallback() {
        let site = SiteProcesses {
            root: std::process::id(),
            members: None,
        };
        assert!(report(&[("test".into(), site)]).is_none());
    }
}
