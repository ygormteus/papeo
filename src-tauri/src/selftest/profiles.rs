//! Exercita a criação real do Papeo, sem abrir sites ou diretórios de contas reais.
use super::{eval, lock, perf, serve, wait_for, REQUESTS};
use crate::{state::AppState, webviews};
use std::{
    collections::HashSet,
    net::TcpListener,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

const COUNT: usize = 10;
const WAIT: Duration = Duration::from_secs(30);

// Mesma origem e mesmas chaves. Só os dados da própria conta podem ser lidos.
const PROBE: &str = r#"
(async () => {
  if(location.hostname !== "127.0.0.1" || document.readyState !== "complete") return;
  const id=new URLSearchParams(location.search).get("conta");
  const phase=__PHASE__;
  if(window.checkedPhase===phase) return;
  window.checkedPhase=phase;
  const check=(result)=>fetch("/profile-"+phase+"-"+id+"-"+result);
  const request=r=>new Promise((resolve,reject)=>{
    r.onsuccess=()=>resolve(r.result);
    r.onerror=()=>reject(r.error);
  });
  try {
    const open=indexedDB.open('papeo',1);
    open.onupgradeneeded=()=>open.result.createObjectStore('test');
    const db=await request(open);
    if(phase===1) {
      document.cookie='conta='+id+'; path=/; max-age=3600';
      localStorage.setItem('conta',id);
      await request(db.transaction('test','readwrite').objectStore('test').put(id,'conta'));
    }
    const item=await request(db.transaction('test').objectStore('test').get('conta'));
    db.close();
    check(item!==id ? 'indexedDB' : document.cookie!=='conta='+id ? 'cookie' : localStorage.getItem('conta')!==id ? 'localStorage':'ok');
  } catch (_) { check('erro'); }
})();
"#;

fn probe(app: &AppHandle, ids: &[String], phase: u8) -> Result<(), String> {
    let js = PROBE.replace("__PHASE__", &phase.to_string());
    let mut done = HashSet::new();
    let mut failure = None;
    wait_for("armazenamento dos perfis", WAIT, || {
        for (index, id) in ids.iter().enumerate() {
            if done.contains(&index) {
                continue;
            }
            let prefix = format!("/profile-{phase}-{index}-");
            let result = lock(&REQUESTS)
                .iter()
                .find_map(|path| path.strip_prefix(&prefix).map(str::to_owned));
            match result.as_deref() {
                Some("ok") => {
                    done.insert(index);
                }
                Some(err) => {
                    failure = Some(format!("perfil {index}, fase {phase}: {err}"));
                    return true;
                }
                None => {
                    if let Err(err) = eval(app, id, &js) {
                        failure = Some(err);
                        return true;
                    }
                }
            }
        }
        done.len() == ids.len()
    })?;
    failure.map_or(Ok(()), Err)
}

pub(super) fn run(app: &AppHandle, shared: bool) -> Result<(), String> {
    perf::wait_for_ui(app)?;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    std::thread::spawn(move || serve(listener));
    let mut ids = Vec::new();
    let mut sessions = Vec::new();
    let state = app.state::<AppState>();
    let start = Instant::now();
    for i in 0..COUNT {
        let mut service = papeo_core::Service::new(
            papeo_core::ServiceKind::Custom,
            Some(format!("Perfil {i}")),
            Some(format!("http://{addr}/?conta={i}")),
        )?;
        service.webview_profile = shared;
        ids.push(service.id.clone());
        sessions.push(service.session.clone());
        state.update(|inner| {
            inner.config.services.push(service);
            Ok(())
        })?;
        webviews::activate(app, ids.last().cloned())?;
    }
    probe(app, &ids, 1)?;
    let elapsed = start.elapsed().as_millis();
    probe(app, &ids, 2)?;
    let pids = crate::memory::test_browser_pids(app, &ids)?;
    if pids.len() != if shared { 1 } else { COUNT } {
        return Err(format!("{} navegadores inesperados", pids.len()));
    }
    let (_, ram) = perf::idle_sample()?;
    let report = crate::memory::report(app);
    let bytes = report.services.values().sum::<u64>();
    if ids
        .iter()
        .any(|id| report.services.get(id).is_none_or(|b| *b == 0))
        || bytes > ram * 2
    {
        return Err(format!("contagem incompleta ou duplicada: {bytes}/{ram}"));
    }
    let last = ids.last().unwrap();
    webviews::activate(app, Some(ids[0].clone()))?;
    webviews::hibernate(app, last);
    wait_for("fechar o perfil", WAIT, || app.get_webview(last).is_none())?;
    if shared {
        use crate::profiles::{TestFailure, FAILURE};
        for failure in [TestFailure::Runtime, TestFailure::Name] {
            let before = lock(&REQUESTS)
                .iter()
                .filter(|p| p.starts_with("/?conta="))
                .count();
            FAILURE.set(Some(failure));
            let attempt = webviews::activate(app, Some(last.clone()));
            FAILURE.set(None);
            if attempt.is_ok()
                || state.lock().active.as_ref() != Some(&ids[0])
                || app.get_webview(last).is_some()
            {
                return Err("falha de perfil trocou a conta visível".into());
            }
            if lock(&REQUESTS)
                .iter()
                .filter(|p| p.starts_with("/?conta="))
                .count()
                != before
            {
                return Err("perfil não confirmado recebeu o endereço do site".into());
            }
        }
        println!("PERF falhas_de_perfil=ok");
    }
    webviews::activate(app, Some(last.clone()))?;
    probe(app, &ids, 3)?;
    webviews::activate(app, Some(ids[0].clone()))?;
    webviews::hibernate(app, last);
    wait_for("fechar antes da remoção", WAIT, || {
        app.get_webview(last).is_none()
    })?;
    // Simula uma interrupção entre renomear a pasta e apagar seus arquivos.
    let orphan = papeo_core::new_item_id();
    let residue = super::base_dir()
        .join("ui")
        .join("EBWebView")
        .join(format!("TauriRemovedProfile_{orphan}_1"));
    if shared {
        std::fs::create_dir_all(&residue).map_err(|e| e.to_string())?;
    }
    state.update(|inner| {
        if shared {
            inner.config.pending_removal.push(orphan);
        }
        inner.config.services.retain(|s| &s.id != last);
        inner
            .config
            .pending_removal
            .extend(sessions.iter().rev().take(2).cloned());
        Ok(())
    })?;
    if tauri::async_runtime::block_on(crate::sessions::retry_pending(app)) != 0 {
        return Err("remoção pendente".into());
    }
    if shared {
        if residue.try_exists().map_err(|e| e.to_string())? {
            return Err("pasta renomeada não foi removida".into());
        }
        let found = tauri::async_runtime::block_on(app.fetch_profile_identifiers())
            .map_err(|e| e.to_string())?;
        let names: HashSet<_> = found.iter().map(papeo_core::session_from_bytes).collect();
        if names.len() != COUNT - 1 || !sessions[..COUNT - 1].iter().all(|s| names.contains(s)) {
            return Err(format!(
                "perfis divergentes depois de remover um: {}",
                names.len()
            ));
        }
    } else if state.sessions_dir.join(sessions.last().unwrap()).exists() {
        return Err("pasta não removida".into());
    }
    probe(app, &ids[..COUNT - 1], 4)?;
    println!("PERF perfis={COUNT} navegadores={} abrir_ms={elapsed} ram_mib={} relatorio_mib={} isolamento=ok reabertura=ok remocao=ok",pids.len(),ram/1024/1024,bytes/1024/1024);
    Ok(())
}
