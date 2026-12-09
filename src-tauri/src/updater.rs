//! Atualizações do app pelo `tauri-plugin-updater`.
//!
//! A verificação consulta o `latest.json` do último release no GitHub e só
//! roda sozinha depois que a pessoa viu o aviso (`UpdatePrefs::auto_check`).
//! O pacote baixado só é instalado se a assinatura bater com a chave pública
//! em `tauri.conf.json`. A instalação parte de um clique ou, com "atualizar
//! sozinho" ligado (spec 10, R8–R15), de um momento em que nada se perde:
//! versão vista há um dia, computador parado e nada em andamento
//! (`papeo_core::update::auto_ready`).
//!
//! Nunca segura o lock do estado durante a rede nem ao publicar.

use crate::state::{now_secs, publish, AppState, DownloadState, UpdateStatus, MAIN_WINDOW};
use papeo_core::diagnostic::{Area, ErrorCode, UpdateCheck};
use papeo_core::i18n::{tr, trf};
use papeo_core::update::{auto_due, auto_ready, quiet, AutoFacts, AUTO_NET_TRIES, AUTO_RETRY_SECS};
use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::UpdaterExt;

/// Primeira verificação automática após abrir o app.
const FIRST_CHECK_AFTER: Duration = Duration::from_secs(60);
/// Intervalo entre verificações automáticas (relógio de parede: conta o
/// tempo com o computador dormindo, então ao acordar já confere). Cada
/// consulta baixa só o `latest.json` (uns 2 KB).
const CHECK_EVERY_SECS: u64 = 2 * 60 * 60;
/// Nova tentativa depois de uma falha (ex.: rede ainda fora ao abrir).
const RETRY_AFTER_SECS: u64 = 60 * 60;
/// Limite da consulta ao `latest.json`.
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// Limite do download inteiro (o timeout vale para a requisição toda).
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// Site com microfone, câmera ou som em uso há menos que isso conta como
/// chamada em curso (o sinal de vida dos sites escondidos atrasa).
const MEDIA_RECENT: Duration = Duration::from_secs(3 * 60);
/// Marca gravada antes de uma instalação sozinha feita com a janela
/// escondida; ao reabrir, o Papeo a lê, apaga e volta escondido (R13).
const HIDDEN_MARK: &str = "update-hidden";
/// Validade da marca: instalação que não reabriu o app nesse tempo não
/// esconde a janela de quem abrir o Papeo depois.
const HIDDEN_MARK_SECS: u64 = 10 * 60;
/// Arquivo (ao lado do `services.json`) com a versão disponível e quando
/// este Papeo a viu pela primeira vez: versão numa linha, segundos Unix na
/// outra (R10).
const SEEN_MARK: &str = "update-seen";

fn set(app: &AppHandle, status: UpdateStatus) {
    app.state::<AppState>().lock().update = status;
    publish(app);
}

/// Marca o início de uma operação; `false` se outra já está em andamento.
fn begin(app: &AppHandle, status: UpdateStatus) -> bool {
    {
        let state = app.state::<AppState>();
        let mut inner = state.lock();
        if inner.update.busy() {
            return false;
        }
        inner.update = status;
        inner.update_checked = Some(now_secs());
    }
    publish(app);
    true
}

/// Consulta o `latest.json`, com o erro do plugin como veio.
async fn find_raw(
    app: &AppHandle,
) -> Result<Option<tauri_plugin_updater::Update>, tauri_plugin_updater::Error> {
    let exiting = app.clone();
    app.updater_builder()
        .timeout(CHECK_TIMEOUT)
        // No Windows, o plugin encerra o processo dentro da instalação
        // (`exit(0)`), sem passar pelo `RunEvent::Exit`: grava aqui o que o
        // app só grava ao sair. (No macOS o `restart()` passa pelo `Exit`.)
        .on_before_exit(move || {
            crate::usage::save(&exiting);
            crate::whatsapp::flush_all(&exiting);
            exiting.cleanup_before_exit();
        })
        .build()?
        .check()
        .await
}

async fn find(app: &AppHandle) -> Result<Option<tauri_plugin_updater::Update>, String> {
    find_raw(app).await.map_err(|e| {
        trf(
            "Não foi possível verificar atualizações: {erro}",
            &[("erro", &e)],
        )
    })
}

/// "Versão disponível" a partir do que o `latest.json` trouxe.
fn available(
    app: &AppHandle,
    update: &tauri_plugin_updater::Update,
    auto_error: Option<String>,
) -> UpdateStatus {
    UpdateStatus::Available {
        version: update.version.clone(),
        notes: update.body.clone(),
        notes_en: update
            .raw_json
            .get("notesEn")
            .and_then(|v| v.as_str())
            .map(str::to_owned),
        seen: first_seen(app, &update.version),
        auto_error,
    }
}

/// Quando este Papeo viu `version` disponível pela primeira vez (R10). A
/// hora fica num arquivo e não vem do `latest.json`: a data de lá é a da
/// compilação (o rascunho pode ser publicado dias depois) e não é assinada.
/// Sem conseguir guardar, `None`: só o aviso.
fn first_seen(app: &AppHandle, version: &str) -> Option<u64> {
    let state = app.state::<AppState>();
    let path = state.store_path.parent()?.join(SEEN_MARK);
    let now = now_secs();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    if let Some(at) = seen_in(&text, version, now) {
        return Some(at);
    }
    std::fs::write(&path, format!("{version}\n{now}"))
        .ok()
        .map(|()| now)
}

/// Nenhuma versão disponível: esquece a hora guardada. Uma versão retirada
/// e publicada de novo com o mesmo número espera o dia inteiro outra vez.
fn up_to_date(app: &AppHandle) {
    let state = app.state::<AppState>();
    if let Some(dir) = state.store_path.parent() {
        let _ = std::fs::remove_file(dir.join(SEEN_MARK));
    }
    set(app, UpdateStatus::UpToDate);
}

/// A hora guardada para `version`. Outra versão, lixo ou hora no futuro
/// (relógio mexido) não valem: a espera recomeça.
fn seen_in(text: &str, version: &str, now: u64) -> Option<u64> {
    let (saved, at) = text.split_once('\n')?;
    let at = at.trim().parse::<u64>().ok()?;
    (saved.trim() == version && at <= now).then_some(at)
}

/// Consulta se há versão nova e publica o resultado.
pub async fn check(app: &AppHandle) -> Result<(), String> {
    if !begin(app, UpdateStatus::Checking) {
        return Ok(());
    }
    let found = find(app).await;
    // Resultado da última consulta (spec 48 R11, R12), só na memória.
    crate::diag::update_checked(match &found {
        Ok(_) => UpdateCheck::Ok,
        Err(_) => {
            crate::diag::record(Area::Updater, "update-check-failed");
            UpdateCheck::Failed(ErrorCode::UpdateCheckFailed)
        }
    });
    match found {
        Ok(Some(update)) => set(app, available(app, &update, None)),
        Ok(None) => up_to_date(app),
        Err(message) => {
            set(
                app,
                UpdateStatus::Failed {
                    message: message.clone(),
                },
            );
            return Err(message);
        }
    }
    Ok(())
}

/// No Mac, app aberto de um lugar que não pode ser trocado: a cópia
/// temporária do Gatekeeper (app ainda marcado como baixado da internet) ou
/// o próprio `.dmg`.
fn blocked_location(exe: &str) -> Option<&'static str> {
    if exe.contains("/AppTranslocation/") {
        Some(tr("O Mac está abrindo o Papeo de uma cópia temporária, que não pode ser atualizada. Feche o Papeo (ícone na barra de menus → Sair) e abra de novo: ele já se corrigiu. Se o aviso voltar, rode no Terminal: xattr -dr com.apple.quarantine /Applications/Papeo.app"))
    } else if exe.starts_with("/Volumes/") {
        Some(tr("O Papeo está aberto direto do instalador. Arraste-o para a pasta Aplicativos, abra de lá e atualize de novo."))
    } else {
        None
    }
}

/// `.app` original do executável atual. Aberto da cópia temporária do
/// Gatekeeper, pergunta ao macOS onde está o original; aberto do `.dmg`, nada.
#[cfg(target_os = "macos")]
fn app_bundle() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // Papeo.app/Contents/MacOS/papeo
    let bundle = exe.parent()?.parent()?.parent()?.to_path_buf();
    if bundle.extension()? != "app" {
        return None;
    }
    let bundle = if exe.to_string_lossy().contains("/AppTranslocation/") {
        original_of_translocated(&bundle)?
    } else {
        bundle
    };
    (bundle.extension()? == "app" && !bundle.starts_with("/Volumes/")).then_some(bundle)
}

/// Caminho original de um app na cópia temporária (`AppTranslocation`), pela
/// função do Security.framework que o próprio macOS oferece para isso
/// (`SecTranslocateCreateOriginalPathForURL`, macOS 10.12+). Procurada em
/// tempo de execução: se não existir, nada muda.
#[cfg(target_os = "macos")]
fn original_of_translocated(bundle: &std::path::Path) -> Option<std::path::PathBuf> {
    use objc2::rc::Retained;
    use objc2_foundation::{NSString, NSURL};
    use std::ffi::c_void;
    type Original = unsafe extern "C" fn(*const c_void, *mut *const c_void) -> *mut c_void;
    // SAFETY: dlopen/dlsym com textos terminados em zero; o símbolo, se
    // existir, tem a assinatura acima (CFURLRef, CFErrorRef*) -> CFURLRef, e
    // CFURL/NSURL são intercambiáveis. O retorno segue a regra "Create" (é
    // nosso), então vira um `Retained` sem retain extra.
    unsafe {
        let lib = libc::dlopen(
            c"/System/Library/Frameworks/Security.framework/Security".as_ptr(),
            libc::RTLD_LAZY,
        );
        if lib.is_null() {
            return None;
        }
        let sym = libc::dlsym(lib, c"SecTranslocateCreateOriginalPathForURL".as_ptr());
        if sym.is_null() {
            return None;
        }
        let original: Original = std::mem::transmute(sym);
        let url = NSURL::fileURLWithPath(&NSString::from_str(&bundle.to_string_lossy()));
        let out = original(Retained::as_ptr(&url).cast(), std::ptr::null_mut());
        let out: Retained<NSURL> = Retained::from_raw(out.cast())?;
        Some(std::path::PathBuf::from(out.path()?.to_string()))
    }
}

/// Tira do app a marca de "baixado da internet". O Papeo instalado com ela
/// grava a versão nova também marcada, e o Mac passa a abri-lo de uma cópia
/// temporária, só de leitura, onde a próxima atualização falha.
pub fn clear_quarantine() {
    #[cfg(target_os = "macos")]
    if let Some(bundle) = app_bundle() {
        let _ = std::process::Command::new("/usr/bin/xattr")
            .args(["-dr", "com.apple.quarantine"])
            .arg(&bundle)
            .status();
    }
}

/// Baixa, confere a assinatura, instala e reinicia o app.
pub async fn install(app: &AppHandle) -> Result<(), String> {
    // Reiniciar perderia o que não foi salvo nas planilhas e PDFs (spec 35
    // R15, spec 37 R5).
    if crate::sheets::any_modified() {
        return Err(tr("Salve ou feche os documentos abertos antes de atualizar.").into());
    }
    if !begin(app, UpdateStatus::Installing { percent: None }) {
        return Ok(());
    }
    let fail = |message: String| {
        crate::diag::record(Area::Updater, "update-install-failed");
        set(
            app,
            UpdateStatus::Failed {
                message: message.clone(),
            },
        );
        Err(message)
    };
    if let Some(message) = std::env::current_exe()
        .ok()
        .and_then(|exe| blocked_location(&exe.to_string_lossy()))
    {
        return fail(message.to_owned());
    }
    let mut update = match find(app).await {
        Ok(Some(update)) => update,
        Ok(None) => {
            up_to_date(app);
            return Ok(());
        }
        Err(message) => return fail(message),
    };
    update.timeout = Some(DOWNLOAD_TIMEOUT);
    let progress_app = app.clone();
    let mut received: u64 = 0;
    let mut last = None;
    let result = update
        .download_and_install(
            move |chunk, total| {
                received += chunk as u64;
                let percent = total
                    .filter(|t| *t > 0)
                    .map(|t| (received.saturating_mul(100) / t).min(100) as u8);
                if percent != last {
                    last = percent;
                    set(&progress_app, UpdateStatus::Installing { percent });
                }
            },
            || {},
        )
        .await;
    match result {
        Ok(()) => {
            clear_quarantine();
            // Editaram um documento durante o download: reiniciar a perderia.
            if crate::sheets::any_modified() {
                return fail(tr(
                    "Atualização instalada. Salve os documentos e reinicie o Papeo para concluir.",
                )
                .into());
            }
            app.restart()
        }
        Err(e) => fail(trf(
            "Não foi possível instalar a atualização: {erro}",
            &[("erro", &e)],
        )),
    }
}

/// Lê e apaga a marca de "voltar escondido" (R13). `true` só se ela foi
/// gravada há pouco: marca velha (a instalação não reabriu o app) é apagada
/// sem esconder nada.
pub fn take_hidden_mark(config_dir: &Path) -> bool {
    let path = config_dir.join(HIDDEN_MARK);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return false;
    };
    let _ = std::fs::remove_file(&path);
    hidden_mark_valid(&text, now_secs())
}

fn hidden_mark_valid(text: &str, now: u64) -> bool {
    text.trim()
        .parse::<u64>()
        .is_ok_and(|at| at <= now && now - at <= HIDDEN_MARK_SECS)
}

/// Caminho da marca (ao lado do `services.json`).
fn hidden_mark_path(app: &AppHandle) -> Option<std::path::PathBuf> {
    let state = app.state::<AppState>();
    Some(state.store_path.parent()?.join(HIDDEN_MARK))
}

/// A janela principal está escondida (na bandeja). Minimizada não conta:
/// ela continua na barra de tarefas e voltaria sumida.
fn main_window_hidden(app: &AppHandle) -> bool {
    app.get_window(MAIN_WINDOW)
        .is_some_and(|w| !w.is_visible().unwrap_or(true))
}

/// O que vale agora para a instalação sozinha de uma versão vista pela
/// primeira vez em `seen`. Tudo o que consulta o sistema, a thread principal ou outras
/// travas é lido antes de pegar o lock do estado.
fn facts(app: &AppHandle, seen: Option<u64>) -> AutoFacts {
    let idle_secs = crate::idle::system_idle().map(|d| d.as_secs());
    let display_asleep = crate::idle::display_asleep();
    let presenting = crate::idle::presenting();
    // Mudança por salvar, gravação que não chegou ao Nextcloud ou editor de
    // e-mail aberto em janela (mesmo salvo: reiniciar fecharia a janela).
    let unsaved = crate::sheets::any_modified()
        || crate::cloud_work::any_unsent(app)
        || !crate::compose_window::labels_snapshot().is_empty();
    let calls = crate::whatsapp::calls(app);
    let sending = crate::outbox::in_flight(app) || crate::scheduled::busy(app);
    let alive: HashSet<String> = app.webviews().into_keys().collect();
    let state = app.state::<AppState>();
    let mut inner = state.lock();
    // Webview que fechou sem avisar não segura a atualização para sempre.
    inner.update_holds.retain(|label| alive.contains(label));
    let recent = |at: Option<Instant>| at.is_some_and(|t| t.elapsed() < MEDIA_RECENT);
    let media = inner.health.values().any(|h| recent(h.media_at));
    // Texto escrito num campo de um site (mensagem, e-mail) e não enviado.
    let site_draft = inner.health.values().any(|h| recent(h.draft_at));
    AutoFacts {
        enabled: inner.config.settings.updates.auto_install(),
        seen,
        now: now_secs(),
        idle_secs,
        display_asleep,
        presenting,
        unsaved,
        in_call: calls.live.is_some() || !calls.ringing.is_empty() || media,
        downloading: inner
            .downloads
            .iter()
            .any(|d| d.state == DownloadState::Downloading),
        sending,
        held: !inner.update_holds.is_empty() || site_draft,
        failed_at: inner.update_auto_failed,
        tried_at: inner.update_auto_tried,
    }
}

/// Fim de uma instalação sozinha que não reiniciou o app.
enum AutoEnd {
    /// O momento passou (a pessoa voltou, começou uma chamada…): fica para
    /// a próxima vez, sem contar como falha.
    Postponed,
    /// O `latest.json` mudou no meio: o novo estado já foi publicado.
    Changed,
}

/// Instala sem clique (R10–R15). Só é chamada com versão disponível,
/// vencida e num momento parado; confere tudo de novo depois do download,
/// que leva tempo. Em qualquer fim que não reinicie o app, o aviso de versão
/// disponível volta.
async fn auto_install(app: &AppHandle) {
    let previous = app.state::<AppState>().lock().update.clone();
    if !matches!(previous, UpdateStatus::Available { .. })
        || !begin(app, UpdateStatus::Installing { percent: None })
    {
        return;
    }
    let end = auto_install_now(app).await;
    // Rede fora (comum ao acordar o computador): fica para depois, sem
    // aviso; só vira falha depois de várias quedas seguidas (R12, R14).
    let end = {
        let state = app.state::<AppState>();
        let mut inner = state.lock();
        match end {
            Err(AutoError::Network(message)) => {
                // Quedas de outro dia não contam como "seguidas".
                let recent = inner
                    .update_auto_tried
                    .is_some_and(|at| now_secs().saturating_sub(at) < AUTO_RETRY_SECS);
                inner.update_auto_net_fails = if recent {
                    inner.update_auto_net_fails.saturating_add(1)
                } else {
                    1
                };
                if inner.update_auto_net_fails >= AUTO_NET_TRIES {
                    Err(message)
                } else {
                    Ok(AutoEnd::Postponed)
                }
            }
            Err(AutoError::Failed(message)) => Err(message),
            Ok(end) => Ok(end),
        }
    };
    match end {
        Ok(AutoEnd::Changed) => {}
        Ok(AutoEnd::Postponed) => {
            {
                let state = app.state::<AppState>();
                let mut inner = state.lock();
                inner.update_auto_tried = Some(now_secs());
                inner.update = previous;
            }
            publish(app);
        }
        Err(message) => {
            crate::diag::record(Area::Updater, "update-auto-failed");
            let status = match previous {
                UpdateStatus::Available {
                    version,
                    notes,
                    notes_en,
                    seen,
                    ..
                } => UpdateStatus::Available {
                    version,
                    notes,
                    notes_en,
                    seen,
                    auto_error: Some(message),
                },
                other => other,
            };
            let state = app.state::<AppState>();
            {
                let mut inner = state.lock();
                inner.update_auto_failed = Some(now_secs());
                inner.update_auto_net_fails = 0;
                inner.update = status;
            }
            publish(app);
        }
    }
}

/// Por que a instalação sozinha não foi até o fim.
enum AutoError {
    /// A rede caiu na consulta ou no download: nada errado com o pacote.
    Network(String),
    /// O resto (assinatura, disco, instalador): aviso e espera longa.
    Failed(String),
}

fn install_error(e: tauri_plugin_updater::Error) -> AutoError {
    let message = trf(
        "Não foi possível instalar a atualização: {erro}",
        &[("erro", &e)],
    );
    match e {
        tauri_plugin_updater::Error::Reqwest(_) | tauri_plugin_updater::Error::Network(_) => {
            AutoError::Network(message)
        }
        _ => AutoError::Failed(message),
    }
}

async fn auto_install_now(app: &AppHandle) -> Result<AutoEnd, AutoError> {
    if let Some(message) = std::env::current_exe()
        .ok()
        .and_then(|exe| blocked_location(&exe.to_string_lossy()))
    {
        return Err(AutoError::Failed(message.to_owned()));
    }
    let mut update = match find_raw(app).await.map_err(install_error)? {
        Some(update) => update,
        None => {
            up_to_date(app);
            return Ok(AutoEnd::Changed);
        }
    };
    // A versão do `latest.json` de agora é a que entra: se saiu outra há
    // menos de um dia, a espera recomeça com ela.
    let found = available(app, &update, None);
    let seen = match &found {
        UpdateStatus::Available { seen, .. } => *seen,
        _ => None,
    };
    if !auto_due(seen, now_secs()) {
        set(app, found);
        return Ok(AutoEnd::Changed);
    }
    update.timeout = Some(DOWNLOAD_TIMEOUT);
    let progress_app = app.clone();
    let mut received: u64 = 0;
    let mut last = None;
    let bytes = update
        .download(
            move |chunk, total| {
                received += chunk as u64;
                let percent = total
                    .filter(|t| *t > 0)
                    .map(|t| (received.saturating_mul(100) / t).min(100) as u8);
                if percent != last {
                    last = percent;
                    set(&progress_app, UpdateStatus::Installing { percent });
                }
            },
            || {},
        )
        .await
        .map_err(install_error)?;
    // Chegou inteiro e com a assinatura certa: a rede está boa.
    app.state::<AppState>().lock().update_auto_net_fails = 0;
    // O download levou tempo: a pessoa pode ter voltado.
    if !auto_ready(&facts(app, seen)) {
        return Ok(AutoEnd::Postponed);
    }
    // Janela escondida (na bandeja): o Papeo volta escondido.
    let mark = main_window_hidden(app)
        .then(|| hidden_mark_path(app))
        .flatten();
    if let Some(path) = &mark {
        let _ = std::fs::write(path, now_secs().to_string());
    }
    // No Windows, `install` roda o instalador e encerra o processo aqui.
    if let Err(e) = update.install(&bytes) {
        if let Some(path) = &mark {
            let _ = std::fs::remove_file(path);
        }
        return Err(AutoError::Failed(trf(
            "Não foi possível instalar a atualização: {erro}",
            &[("erro", &e)],
        )));
    }
    clear_quarantine();
    app.restart()
}

/// Chamado pela manutenção periódica: dispara a verificação automática
/// quando ligada e vencida, e a instalação sozinha quando der.
pub fn tick(app: &AppHandle, started: Instant) {
    // Instalação sozinha (R10–R12): só mede o momento com versão vencida.
    let waiting = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        match &inner.update {
            UpdateStatus::Available { seen, .. }
                if inner.config.settings.updates.auto_install() && auto_due(*seen, now_secs()) =>
            {
                Some(*seen)
            }
            _ => None,
        }
    };
    if let Some(seen) = waiting {
        // O mais barato primeiro: com gente no computador, nem mede o resto.
        let parked = quiet(
            crate::idle::system_idle().map(|d| d.as_secs()),
            crate::idle::display_asleep(),
        );
        if parked && auto_ready(&facts(app, seen)) {
            let app = app.clone();
            tauri::async_runtime::spawn(async move { auto_install(&app).await });
        }
        return;
    }

    let due = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        // Com versão nova já avisada, não consulta de novo: uma falha de rede
        // (comum ao acordar o computador) trocaria o aviso por um erro e
        // esconderia o botão de atualizar.
        inner.config.settings.updates.auto_check()
            && !inner.update.busy()
            && !matches!(inner.update, UpdateStatus::Available { .. })
            && match inner.update_checked {
                Some(at) => {
                    let wait = if matches!(inner.update, UpdateStatus::Failed { .. }) {
                        RETRY_AFTER_SECS
                    } else {
                        CHECK_EVERY_SECS
                    };
                    now_secs().saturating_sub(at) >= wait
                }
                None => started.elapsed() >= FIRST_CHECK_AFTER,
            }
    };
    if due {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let _ = check(&app).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{blocked_location, hidden_mark_valid, seen_in, HIDDEN_MARK_SECS};

    #[test]
    fn remembers_when_a_version_was_first_seen() {
        assert_eq!(seen_in("0.29.0\n1000", "0.29.0", 5000), Some(1000));
        assert_eq!(seen_in("0.29.0\n1000\n", "0.29.0", 1000), Some(1000));
        // Saiu outra versão: a espera recomeça com ela.
        assert_eq!(seen_in("0.29.0\n1000", "0.30.0", 5000), None);
        // Relógio que voltou, arquivo vazio ou com lixo: recomeça.
        assert_eq!(seen_in("0.29.0\n9000", "0.29.0", 5000), None);
        assert_eq!(seen_in("", "0.29.0", 5000), None);
        assert_eq!(seen_in("0.29.0", "0.29.0", 5000), None);
        assert_eq!(seen_in("0.29.0\nontem", "0.29.0", 5000), None);
    }

    #[test]
    fn hidden_mark_is_only_good_for_a_while() {
        assert!(hidden_mark_valid("1000", 1000));
        assert!(hidden_mark_valid("1000\n", 1000 + HIDDEN_MARK_SECS));
        assert!(!hidden_mark_valid("1000", 1001 + HIDDEN_MARK_SECS));
        // Relógio que voltou, arquivo vazio ou com lixo: não esconde nada.
        assert!(!hidden_mark_valid("2000", 1000));
        assert!(!hidden_mark_valid("", 1000));
        assert!(!hidden_mark_valid("sim", 1000));
    }

    #[test]
    fn spots_places_that_cannot_be_updated() {
        assert!(blocked_location(
            "/private/var/folders/3v/x/T/AppTranslocation/F1/d/Papeo.app/Contents/MacOS/papeo"
        )
        .is_some());
        assert!(blocked_location("/Volumes/Papeo/Papeo.app/Contents/MacOS/papeo").is_some());
        assert!(blocked_location("/Applications/Papeo.app/Contents/MacOS/papeo").is_none());
        assert!(blocked_location("C:\\Users\\a\\AppData\\Local\\Papeo\\papeo.exe").is_none());
    }
}
