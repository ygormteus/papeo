//! Medição optativa com as páginas locais do autoteste. Não roda no app publicado.
use super::{eval, lock, serve, wait_for, REQUESTS};
use crate::state::{AppState, UI_WEBVIEW};
use std::collections::HashMap;
use std::net::TcpListener;
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tauri::{AppHandle, Listener, Manager};

pub(super) fn wait_for_ui(app: &AppHandle) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let listener = app.listen_any("papeo-perf-ready", move |_| {
        let _ = tx.send(());
    });
    // O primeiro eval pode chegar antes de o documento local estar pronto.
    let result = wait_for("interface montada", Duration::from_secs(30), || {
        let _ = eval(
            app,
            UI_WEBVIEW,
            r##"if (document.querySelector("#app .shell")) window.__TAURI_INTERNALS__.invoke("plugin:event|emit", {event:"papeo-perf-ready",payload:null})"##,
        );
        rx.recv_timeout(Duration::from_millis(50)).is_ok()
    });
    app.unlisten(listener);
    result
}

/// Árvore inteira do autoteste, incluindo a interface. O custo de coletar
/// os processos fica fora da série cronometrada de consultas do Papeo.
pub(super) fn idle_sample() -> Result<(f64, u64), String> {
    let mut system = System::new().map_err(|e| e.to_string())?;
    let kind = ProcessRefreshKind::nothing().with_cpu().with_memory();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    // No Windows a primeira atualização ainda não inicializou a base de
    // cpu_usage(). Os contadores acumulados em ms já valem desde a primeira.
    let before: HashMap<_, _> = system
        .processes()
        .iter()
        .map(|(pid, p)| ((*pid, p.start_time()), p.accumulated_cpu_time()))
        .collect();
    let start = Instant::now();
    std::thread::sleep(Duration::from_secs(5));
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    let elapsed = start.elapsed();
    let root = Pid::from_u32(std::process::id());
    let children = crate::memory::children_of(&system);
    let mut stack = vec![root];
    let mut cpu_ms = 0;
    let mut ram = 0;
    while let Some(pid) = stack.pop() {
        if let Some(p) = system.process(pid) {
            let base = before.get(&(pid, p.start_time())).copied().unwrap_or(0);
            cpu_ms += p.accumulated_cpu_time().saturating_sub(base);
            ram += p.memory();
        }
        if let Some(kids) = children.get(&pid) {
            stack.extend(kids);
        }
    }
    if ram == 0 {
        return Err("sem amostra de memória do autoteste".into());
    }
    Ok((100.0 * cpu_ms as f64 / elapsed.as_secs_f64() / 1000.0, ram))
}

pub(super) fn run(app: &AppHandle, started: Instant) -> Result<(), String> {
    wait_for_ui(app)?;
    println!("PERF interface_ms={}", started.elapsed().as_millis());
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    std::thread::spawn(move || serve(listener));
    let mut ids = Vec::new();
    for count in [1, 5, 10] {
        let opening = Instant::now();
        for n in ids.len()..count {
            let service = papeo_core::Service::new(
                papeo_core::ServiceKind::Custom,
                Some(format!("Teste {n}")),
                Some(format!("http://{addr}/?conta={n}")),
            )?;
            ids.push(service.id.clone());
            app.state::<AppState>().update(|inner| {
                inner.config.services.push(service);
                Ok(())
            })?;
            crate::webviews::activate(app, ids.last().cloned())?;
        }
        wait_for("páginas locais", Duration::from_secs(30), || {
            lock(&REQUESTS).iter().filter(|s| *s == "/loaded").count() >= count
        })?;
        let open_ms = opening.elapsed().as_millis();
        std::thread::sleep(Duration::from_secs(2));
        let (cpu, ram) = idle_sample()?;
        let mut times = [0; 7];
        for elapsed in &mut times {
            let start = Instant::now();
            let report = crate::memory::report(app);
            *elapsed = start.elapsed().as_micros();
            if report.app == 0
                || ids
                    .iter()
                    .any(|id| report.services.get(id).copied().unwrap_or(0) == 0)
            {
                return Err(format!(
                    "relatório de memória incompleto com {count} contas"
                ));
            }
        }
        times.sort_unstable();
        println!("PERF contas={count} abrir_lote_ms={open_ms} cpu_pct={cpu:.2} ram_mib={} mediana_relatorio_us={}", ram / 1024 / 1024, times[3]);
    }
    #[cfg(windows)]
    {
        verify_levels(app, &ids, true)?;
        let window = app
            .get_window(crate::state::MAIN_WINDOW)
            .ok_or("janela ausente")?;
        window.hide().map_err(|e| e.to_string())?;
        crate::webviews::apply_layout(app);
        verify_levels(app, &ids, false)?;
        window.show().map_err(|e| e.to_string())?;
        crate::webviews::apply_layout(app);
        verify_levels(app, &ids, true)?;
    }
    // Só o relógio de inatividade é adiantado. Sites, fechamento, restauração,
    // sondagem do WebView2 e consumo medido são reais.
    for (profile, remaining) in [
        (papeo_core::MemoryProfile::Balanced, 5),
        (papeo_core::MemoryProfile::Economy, 3),
    ] {
        let state = app.state::<AppState>();
        {
            let mut inner = state.lock();
            inner.config.settings.memory_profile = profile;
            for used in inner.last_used.values_mut() {
                *used -= Duration::from_secs(65);
            }
        }
        crate::economy::enforce(app, None, false);
        wait_for(
            "fechamento dos sites ociosos",
            Duration::from_secs(15),
            || {
                ids.iter()
                    .filter(|id| app.get_webview(id).is_some())
                    .count()
                    == remaining
            },
        )?;
        if app.get_webview(ids.last().unwrap()).is_none() {
            return Err("a conta visível foi hibernada".into());
        }
        let (cpu, ram) = idle_sample()?;
        println!(
            "PERF perfil={profile:?} contas={remaining} cpu_pct={cpu:.2} ram_mib={}",
            ram / 1024 / 1024
        );
    }
    let start = Instant::now();
    crate::webviews::activate(app, Some(ids[0].clone()))?;
    wait_for(
        "reabertura do site hibernado",
        Duration::from_secs(20),
        || lock(&REQUESTS).iter().filter(|s| *s == "/loaded").count() > ids.len(),
    )?;
    println!("PERF reabrir_ms={}", start.elapsed().as_millis());
    // Separar a ativa não pode reabrir o site que acaba de dormir.
    let state = app.state::<AppState>();
    {
        let mut inner = state.lock();
        inner.service_mut(&ids[1])?.memory_policy = papeo_core::MemoryPolicy::OnDemand;
        inner.last_used.insert(ids[1].clone(), Instant::now());
    }
    println!("PERF separando conta ativa");
    crate::detach::detach(app, &ids[0])?;
    if app.get_webview(&ids[1]).is_some() {
        return Err("separar outra janela acordou uma conta sob demanda".into());
    }
    println!("PERF devolvendo conta ativa");
    crate::detach::attach_quiet(app, &ids[0]);
    state.lock().last_used.remove(&ids[1]);
    println!("PERF separando conta hibernada");
    crate::detach::detach(app, &ids[1])?;
    println!("PERF devolvendo conta hibernada");
    crate::detach::attach_quiet(app, &ids[1]);
    if !state.lock().last_used.contains_key(&ids[1]) {
        return Err("janela devolvida ficou sem tempo de uso".into());
    }
    println!("PERF janelas_separadas=ok");
    // Três sites locais em uma nova restauração. O primeiro é fixo.
    crate::webviews::activate(app, None)?;
    for id in &ids {
        crate::webviews::hibernate(app, id);
    }
    wait_for(
        "encerrar páginas antes da restauração",
        Duration::from_secs(15),
        || ids.iter().all(|id| app.get_webview(id).is_none()),
    )?;
    let restored = &ids[2..5];
    {
        let mut inner = state.lock();
        inner.config.settings.memory_profile = papeo_core::MemoryProfile::Balanced;
        inner.service_mut(&restored[2])?.memory_policy = papeo_core::MemoryPolicy::Always;
        inner.config.open = restored.to_vec();
    }
    lock(&REQUESTS).clear();
    let start = Instant::now();
    crate::webviews::restore_open(app);
    if app.get_webview(&restored[2]).is_none() {
        return Err("a conta fixa não abriu primeiro".into());
    }
    wait_for("restauração adaptativa", Duration::from_secs(30), || {
        lock(&REQUESTS)
            .iter()
            .filter(|s| s.as_str() == "/loaded")
            .count()
            >= restored.len()
    })?;
    let server_ms = start.elapsed().as_millis();
    // O GET de /loaded ocorre no processo do site. O add_child e o registro
    // do último uso podem ainda estar em curso na thread de restauração.
    wait_for(
        "registro das três contas restauradas",
        Duration::from_secs(15),
        || {
            let inner = state.lock();
            restored.iter().all(|id| {
                inner.last_used.get(id).is_some_and(|last| *last >= start)
                    && inner
                        .health
                        .get(id)
                        .is_some_and(|h| h.page_loaded.load(std::sync::atomic::Ordering::Acquire))
            })
        },
    )?;
    println!(
        "PERF restaurar_3_ms={} fixa_primeiro=ok servidor_ms={server_ms}",
        start.elapsed().as_millis()
    );
    crate::webviews::activate(app, Some(restored[0].clone()))?;
    {
        let mut inner = state.lock();
        for id in restored {
            inner
                .last_used
                .insert(id.clone(), Instant::now() - Duration::from_secs(240));
        }
    }
    let sleeping = crate::economy::enforce(app, None, true);
    if sleeping != [restored[1].clone()]
        || app.get_webview(&restored[0]).is_none()
        || app.get_webview(&restored[2]).is_none()
    {
        let live = restored
            .iter()
            .map(|id| app.get_webview(id).is_some())
            .collect::<Vec<_>>();
        let inner = state.lock();
        let details = restored
            .iter()
            .map(|id| {
                (
                    inner.on_screen(id),
                    crate::economy::busy(&inner, id),
                    inner.last_used.get(id).map(|t| t.elapsed().as_secs()),
                )
            })
            .collect::<Vec<_>>();
        return Err(format!("pressão simulada: fechadas={}, presentes={live:?}, (visível, ocupada, segundos)={details:?}",sleeping.len()));
    }
    println!("PERF pressao_simulada=ok");
    // Uma consulta durante uma alteração transitória precisa avançar a revisão.
    let original = crate::state::publish(app);
    state.lock().config.settings.memory_profile = papeo_core::MemoryProfile::Economy;
    let transient = tauri::async_runtime::block_on(crate::commands::get_state(app.clone()));
    state.lock().config.settings.memory_profile = papeo_core::MemoryProfile::Balanced;
    let current = crate::state::publish(app);
    if !(original.rev < transient.rev && transient.rev < current.rev) {
        return Err("estado diferente com a mesma revisão".into());
    }
    println!("PERF revisoes=ok");
    Ok(())
}

#[cfg(windows)]
fn verify_levels(app: &AppHandle, ids: &[String], visible: bool) -> Result<(), String> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW as LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL as NORMAL,
    };
    use windows::core::Interface;
    for (i, id) in ids.iter().enumerate() {
        let (tx, rx) = std::sync::mpsc::channel();
        app.get_webview(id)
            .ok_or("site de teste ausente")?
            .with_webview(move |platform| {
                let mut target = NORMAL;
                // SAFETY: somente leitura na thread do controlador vivo.
                let result = unsafe {
                    platform
                        .controller()
                        .CoreWebView2()
                        .and_then(|c| c.cast::<ICoreWebView2_19>())
                        .and_then(|c| c.MemoryUsageTargetLevel(&mut target))
                };
                let _ = tx.send(result.map(|_| target.0));
            })
            .map_err(|e| e.to_string())?;
        let got = rx
            .recv_timeout(Duration::from_secs(3))
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let expected = if visible && i + 1 == ids.len() {
            NORMAL
        } else {
            LOW
        };
        if got != expected.0 {
            return Err(format!(
                "nível da conta {i}: {got}, esperado {}",
                expected.0
            ));
        }
    }
    lock(&REQUESTS).retain(|s| s != "/hidden-alive");
    eval(app, &ids[0], "fetch('/hidden-alive')")?;
    wait_for("JavaScript oculto", Duration::from_secs(10), || {
        lock(&REQUESTS).iter().any(|s| s == "/hidden-alive")
    })?;
    println!("PERF niveis_webview2=ok script_oculto=ok");
    Ok(())
}
