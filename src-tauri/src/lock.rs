//! Bloqueio do app com a autenticação do sistema: Touch ID ou senha do Mac,
//! Windows Hello (rosto, digital ou PIN). Sem ela (ou por escolha), um PIN
//! do próprio Papeo. Enquanto bloqueado, nenhuma webview de serviço aparece
//! e as notificações não mostram conteúdo.
//! `available`/`authenticate` bloqueiam a thread: chame via `spawn_blocking`.

use crate::state::{AppState, LockMethod};
use papeo_core::i18n::{tk, tr, trf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// Quantas recuperações do PIN ("Esqueci o PIN") começaram. Um login que
/// estava em curso (Talk, Google Drive) guarda o valor do começo e não grava
/// nada se ele mudou: a limpeza não é desfeita por quem terminou depois.
static WIPES: AtomicU64 = AtomicU64::new(0);

pub fn wipes() -> u64 {
    WIPES.load(Ordering::SeqCst)
}

/// O bloqueio automático vence agora? `any_visible`: alguma janela do Papeo
/// à vista (principal ou separada); `detached_focus`: em uso numa janela
/// separada (nunca está parado). Usado pelo relógio e ao esconder a janela
/// principal na bandeja.
pub(crate) fn auto_lock_due(
    lock: papeo_core::AppLock,
    locked: bool,
    detached_focus: bool,
    any_visible: bool,
    unfocused_since: Option<Instant>,
) -> bool {
    lock.enabled
        && !locked
        && !detached_focus
        && match lock.after_minutes {
            0 => !any_visible,
            n => unfocused_since
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(u64::from(n) * 60)),
        }
}

/// Desde quando o Papeo está sem foco, depois de a janela principal ganhar
/// ou perder o foco. A janela separada em foco conta como o Papeo em uso:
/// a principal perdendo o foco para ela (em qualquer ordem dos eventos do
/// sistema) não começa a contar.
pub(crate) fn unfocused_after_main(
    focused: bool,
    detached_focus: bool,
    current: Option<Instant>,
    now: Instant,
) -> Option<Instant> {
    if focused || detached_focus {
        None
    } else {
        current.or(Some(now))
    }
}

/// Tempo máximo esperando a pessoa responder ao pedido do sistema.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
const AUTH_TIMEOUT: Duration = Duration::from_secs(180);

#[cfg(target_os = "macos")]
mod platform {
    use super::AUTH_TIMEOUT;
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSString};
    use objc2_local_authentication::{LAContext, LAPolicy};
    use tauri::AppHandle;

    pub fn available() -> bool {
        let context = unsafe { LAContext::new() };
        unsafe { context.canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthentication) }.is_ok()
    }

    pub fn authenticate(_app: &AppHandle, reason: &str) -> Result<bool, String> {
        let context = unsafe { LAContext::new() };
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        let reply = RcBlock::new(move |ok: Bool, _error: *mut NSError| {
            let _ = tx.send(ok.as_bool());
        });
        unsafe {
            context.evaluatePolicy_localizedReason_reply(
                LAPolicy::DeviceOwnerAuthentication,
                &NSString::from_str(reason),
                &reply,
            );
        }
        let result = rx.recv_timeout(AUTH_TIMEOUT).unwrap_or(false);
        unsafe { context.invalidate() };
        Ok(result)
    }
}

#[cfg(windows)]
mod platform {
    use super::AUTH_TIMEOUT;
    use crate::state::MAIN_WINDOW;
    use papeo_core::i18n::tr;
    use tauri::{AppHandle, Manager};
    use windows::core::{factory, Interface, HSTRING};
    use windows::Security::Credentials::UI::{
        UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability,
    };
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
    use windows_future::{IAsyncInfo, IAsyncOperation};

    pub fn available() -> bool {
        UserConsentVerifier::CheckAvailabilityAsync()
            .and_then(|op| op.join())
            .is_ok_and(|a| a == UserConsentVerifierAvailability::Available)
    }

    pub fn authenticate(app: &AppHandle, reason: &str) -> Result<bool, String> {
        let hwnd = app
            .get_window(MAIN_WINDOW)
            .and_then(|w| w.hwnd().ok())
            .map(|h| HWND(h.0))
            .ok_or(tr("Janela do Papeo indisponível."))?;
        let interop = factory::<UserConsentVerifier, IUserConsentVerifierInterop>()
            .map_err(|e| e.to_string())?;
        // Versão "ForWindow": o pedido do Windows Hello aparece sobre o Papeo.
        let op: IAsyncOperation<UserConsentVerificationResult> =
            unsafe { interop.RequestVerificationForWindowAsync(hwnd, &HSTRING::from(reason)) }
                .map_err(|e| e.to_string())?;
        // Espera com prazo: sem resposta, cancela o pedido e libera o botão.
        let (tx, rx) = std::sync::mpsc::channel();
        let waiter = op.clone();
        std::thread::spawn(move || {
            let _ = tx.send(waiter.join());
        });
        let result = match rx.recv_timeout(AUTH_TIMEOUT) {
            Ok(result) => result.map_err(|e| e.to_string())?,
            Err(_) => {
                if let Ok(info) = op.cast::<IAsyncInfo>() {
                    let _ = info.Cancel();
                }
                return Ok(false);
            }
        };
        match result {
            UserConsentVerificationResult::Verified => Ok(true),
            UserConsentVerificationResult::Canceled
            | UserConsentVerificationResult::RetriesExhausted => Ok(false),
            _ => Err(tr("Windows Hello indisponível ou não configurado.").into()),
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    use papeo_core::i18n::tr;
    use tauri::AppHandle;

    pub fn available() -> bool {
        false
    }

    pub fn authenticate(_app: &AppHandle, _reason: &str) -> Result<bool, String> {
        Err(tr("Bloqueio indisponível neste sistema.").into())
    }
}

/// O sistema tem como confirmar a identidade (Touch ID/senha, Windows Hello)?
pub fn available() -> bool {
    platform::available()
}

/// Pede a autenticação do sistema. `Ok(false)` = cancelada ou recusada.
pub fn authenticate(app: &AppHandle, reason: &str) -> Result<bool, String> {
    platform::authenticate(app, reason)
}

/// Bloqueia agora (se o bloqueio estiver ligado e disponível).
pub fn lock_app(app: &AppHandle) {
    let state = app.state::<AppState>();
    {
        let mut inner = state.lock();
        let settings = &inner.config.settings;
        if !settings.lock.enabled || inner.lock_method() == LockMethod::None || inner.locked {
            return;
        }
        inner.locked = true;
        inner.refresh_mail_access();
    }
    // Bloqueado: nenhum conteúdo fica à vista, nem a prévia de um link.
    crate::assistant::stop_all(app);
    crate::talk::clear_recent(app);
    if let Some(readers) = app.try_state::<crate::mailbox::MailReaders>() {
        readers.search.invalidate();
    }
    crate::preview::close(app);
    crate::whatsapp::close_locked(app);
    crate::attachment::close_for_lock(app);
    crate::webviews::apply_layout(app);
    crate::state::publish(app);
}

/// Confere, fora da thread principal, se o sistema tem autenticação. Sem
/// ela (e sem PIN do Papeo), o app não fica preso na tela de bloqueio.
pub fn check_availability(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let ok = tauri::async_runtime::spawn_blocking(available)
            .await
            .unwrap_or(false);
        {
            let state = app.state::<AppState>();
            let mut inner = state.lock();
            inner.system_auth = ok;
            if inner.lock_method() == LockMethod::None {
                inner.locked = false;
            }
        }
        crate::webviews::apply_layout(&app);
        crate::state::publish(&app);
    });
}

/// Pede a autenticação sem travar a thread do comando. Só um pedido por vez.
pub async fn confirm_identity(app: &AppHandle, reason: &'static str) -> Result<(), String> {
    let state = app.state::<AppState>();
    {
        let mut inner = state.lock();
        if inner.authenticating {
            return Err(tr("Já há um pedido de autenticação aberto.").into());
        }
        inner.authenticating = true;
    }
    let handle = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || authenticate(&handle, reason))
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
    state.lock().authenticating = false;
    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err(tr("Autenticação cancelada.").into()),
        Err(e) => {
            // O sistema pode ter perdido a autenticação (Hello removido):
            // reavalia para não deixar a pessoa presa na tela de bloqueio.
            check_availability(app);
            Err(trf("Não foi possível autenticar: {erro}", &[("erro", &e)]))
        }
    }
}

/// Confirma a identidade pelo método em uso: PIN do Papeo (`pin`) ou
/// autenticação do sistema (`reason` aparece no pedido do sistema).
pub async fn confirm(
    app: &AppHandle,
    reason: &'static str,
    pin: Option<String>,
) -> Result<(), String> {
    let method = app.state::<AppState>().lock().lock_method();
    match method {
        LockMethod::Pin => verify_pin(app, pin).await,
        LockMethod::System => confirm_identity(app, reason).await,
        LockMethod::None => Err(tr(NO_METHOD).into()),
    }
}

pub const NO_METHOD: &str = tk(
    "Este computador não tem Touch ID, senha do sistema nem Windows Hello. Crie um PIN do Papeo.",
);

fn wait_text(secs: u64) -> String {
    if secs < 60 {
        trf("{n} s", &[("n", &secs)])
    } else {
        trf("{n} min", &[("n", &secs.div_ceil(60))])
    }
}

/// Confere o PIN do Papeo. Depois de alguns erros seguidos, só aceita outra
/// tentativa após uma espera crescente (que sobrevive a reabrir o app).
pub async fn verify_pin(app: &AppHandle, pin: Option<String>) -> Result<(), String> {
    let pin = pin.filter(|p| !p.is_empty()).ok_or(tr("Digite o PIN."))?;
    let state = app.state::<AppState>();
    let stored = {
        let mut inner = state.lock();
        if inner.authenticating {
            return Err(tr("Já há um pedido de autenticação aberto.").into());
        }
        let wait = inner
            .pin_retry_at
            .map(|t| t.saturating_duration_since(Instant::now()))
            .unwrap_or_default();
        if !wait.is_zero() {
            return Err(trf(
                "Muitas tentativas. Tente de novo em {tempo}.",
                &[("tempo", &wait_text(wait.as_secs() + 1))],
            ));
        }
        let stored = inner
            .config
            .lock_pin
            .clone()
            .ok_or(tr("Nenhum PIN definido."))?;
        inner.authenticating = true;
        stored
    };
    let hash = stored.hash.clone();
    // Argon2id leva dezenas de ms: fora da thread do comando e sem o lock.
    let ok = tauri::async_runtime::spawn_blocking(move || stored.verify(&pin))
        .await
        .unwrap_or(false);
    let (staged, wait) = {
        let mut inner = state.lock();
        inner.authenticating = false;
        let mut wait = 0;
        let changed = match inner.config.lock_pin.as_mut().filter(|p| p.hash == hash) {
            // PIN trocado ou removido durante a conferência: não conta.
            None => return Err(tr("O PIN mudou. Tente de novo.").into()),
            Some(current) if ok => std::mem::take(&mut current.failures) > 0,
            Some(current) => {
                current.failures = current.failures.saturating_add(1);
                wait = papeo_core::pin_wait_secs(current.failures);
                true
            }
        };
        inner.pin_retry_at = (wait > 0).then(|| Instant::now() + Duration::from_secs(wait));
        let staged = if changed {
            Some(state.stage(&inner)?)
        } else {
            None
        };
        (staged, wait)
    };
    if let Some(staged) = staged {
        // Sem gravar a contagem, fechar e abrir o app zeraria a espera.
        state.write(staged)?;
    }
    if ok {
        return Ok(());
    }
    crate::state::publish(app);
    Err(if wait > 0 {
        trf(
            "PIN incorreto. Tente de novo em {tempo}.",
            &[("tempo", &wait_text(wait))],
        )
    } else {
        tr("PIN incorreto.").into()
    })
}

/// "Esqueci o PIN": tira o PIN e desbloqueia, mas antes sai de todas as
/// contas (sessões novas; as antigas entram na fila de remoção gravada, e
/// um backup restaurado depois não volta a usá-las), encerra o e-mail por
/// IMAP e o Talk (senhas, tokens, endereços, listas guardadas e envios na
/// espera), apaga tarefas e anotações deste computador e desliga a
/// sincronização. Assim, quem não sabe o PIN não vê nada do que estava
/// protegido. Qualquer falha na limpeza local deixa o app bloqueado, com o
/// PIN, para tentar de novo; a revogação remota do Talk é melhor esforço
/// e nunca segura a limpeza. Só com o app bloqueado.
pub async fn forget_pin(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    {
        let mut inner = state.lock();
        if !inner.locked || inner.lock_method() != LockMethod::Pin {
            return Err(tr("Não há PIN do Papeo para redefinir.").into());
        }
        if inner.authenticating {
            return Err(tr("Já há um pedido de autenticação aberto.").into());
        }
        // Nenhum desbloqueio corre junto enquanto a limpeza acontece.
        inner.authenticating = true;
    }
    // Antes de qualquer limpeza: logins em curso param de valer.
    WIPES.fetch_add(1, Ordering::SeqCst);
    crate::cloud::cancel_transfers(app, None);
    let result = forget_pin_locked(app).await;
    state.lock().authenticating = false;
    let (old, revoke) = result?;
    crate::sessions::remove_later(app, old);
    crate::talk::revoke_all(revoke);
    crate::whatsapp::sync(app);
    crate::organizer::publish_organizer(app);
    crate::state::publish(app);
    Ok(())
}

/// Encerra o e-mail por IMAP e o Talk de todas as contas e apaga os dados
/// locais deles. Quem chama já tirou as contas da memória do IMAP/Talk (os
/// vigias param aqui e nenhuma gravação nova começa); `Err` se algo ficou
/// no disco. O que não apaga nada do dono (temporários de anexos) vem
/// antes: falhar ali não destrói nada. Depois, cada etapa é idempotente:
/// repetir a recuperação continua de onde parou.
fn wipe_integrations(app: &AppHandle, ids: &[String]) -> Result<(), String> {
    let failed = |err: String| {
        trf(
            "Não deu para apagar os dados das contas: {erro}",
            &[("erro", &err)],
        )
    };
    // Login da Microsoft aberto no navegador desiste (o contador `WIPES` já
    // recusa o resultado de um que termine depois).
    crate::microsoft::cancel_login();
    crate::attachment::close(app);
    // Anexo PDF aberto no leitor: some junto (spec 36 R12).
    crate::pdf::close_attachments(app);
    crate::sheets::close_attachments(app);
    crate::writer::close_attachments(app);
    // Editores de e-mail em janela: os dados das contas somem.
    crate::compose_window::close_all(app);
    crate::mail_view::close_all(app);
    crate::attachment::clear_temp(app).map_err(failed)?;
    crate::mail::sync(app);
    crate::talk::sync(app);
    crate::talk::forget_memory(app);
    // WhatsApp no leitor (spec 52): as sessões param; as chaves e conversas
    // somem com as pastas das sessões antigas (o aparelho fica na lista do
    // celular até a pessoa ou o WhatsApp tirar: desvincular aqui antes de
    // a limpeza dar certo deixaria a conta sem volta se ela falhar).
    crate::whatsapp::stop_all(app, false);
    let mut first_err = None;
    let mut note = |r: Result<(), String>| {
        if let Err(e) = r {
            first_err.get_or_insert(e);
        }
    };
    for id in ids {
        crate::mailbox::forget(app, id);
    }
    // A fila inteira: também arquivos de contas que já não existem.
    note(crate::outbox::forget_all(app));
    note(crate::scheduled::forget_all(app));
    note(crate::secrets::delete_all(app, ids));
    note(crate::address_book::forget_all(app));
    note(crate::mail_rules::forget_all(app));
    // As tarefas saem: cópias sem elas empurrariam as boas para fora.
    note(crate::auto_backup::forget(app));
    note(crate::usage::forget_all(app));
    note(crate::docs::forget_all(app));
    note(crate::cloud_work::forget_all(app));
    note(crate::pdf_positions::forget_all(app));
    note(crate::pdf_signatures::forget_all(app));
    note(crate::communication::forget_all(app));
    note(crate::mail_cache::forget_all(app));
    note(crate::mail_offline::forget_all(app));
    match first_err {
        Some(err) => Err(failed(err)),
        None => Ok(()),
    }
}

async fn forget_pin_locked(
    app: &AppHandle,
) -> Result<(Vec<String>, Vec<crate::talk::Revoke>), String> {
    // Primeiro a sincronização: senão as tarefas voltariam da nuvem.
    crate::sync::disconnect(app, false).await?;
    crate::webviews::close_all(app);
    // Cofre, arquivos e `fsync`: fora do executor e sem `AppState::lock()`
    // durante a gravação.
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || recover_local(&app))
        .await
        .map_err(|e| e.to_string())?
}

/// O que a configuração tinha antes da recuperação mexer nela.
struct ConfigBefore {
    sessions: Vec<(String, String, String)>,
    added_pending: Vec<String>,
    open: Vec<String>,
    lock_pin: Option<papeo_core::LockPin>,
    lock_enabled: bool,
}

/// Parte local da recuperação. Estado seguro a cada passo: até gravar
/// `services.json` sem o PIN, o app continua bloqueado com ele (na memória
/// e no disco, também se o app fechar no meio); repetir continua daqui.
fn recover_local(app: &AppHandle) -> Result<(Vec<String>, Vec<crate::talk::Revoke>), String> {
    let state = app.state::<AppState>();
    // IMAP e Talk saem da memória (sem gravar ainda): os vigias param antes
    // de apagar o que eles gravam. Com falha, voltam como estavam, e o app
    // continua bloqueado com o PIN.
    // Credenciais do Talk lidas antes de sair da memória e do cofre.
    let ids: Vec<String> = state
        .lock()
        .config
        .services
        .iter()
        .map(|s| s.id.clone())
        .collect();
    let revoke: Vec<_> = ids
        .iter()
        .filter_map(|id| crate::talk::revoke_later_of(app, id))
        .collect();
    let (ids, integrations) = {
        let mut inner = state.lock();
        let ids: Vec<String> = inner.config.services.iter().map(|s| s.id.clone()).collect();
        let integrations: Vec<_> = inner
            .config
            .services
            .iter_mut()
            .map(|s| (s.mail.take(), s.talk.take()))
            .collect();
        inner.refresh_mail_access();
        (ids, integrations)
    };
    if let Err(err) = wipe_integrations(app, &ids) {
        restore_integrations(app, &ids, integrations);
        return Err(err);
    }
    // Tarefas primeiro: gravadas antes do PIN sair, uma falha depois deixa
    // o app bloqueado, nunca aberto com as tarefas. Preparadas sob o lock,
    // gravadas fora dele.
    let (old_org, old_error, staged) = {
        let mut inner = state.lock();
        let old_org = std::mem::take(&mut inner.organizer);
        let old_error = inner.organizer_error.take();
        let staged = state.stage_organizer(&inner);
        (old_org, old_error, staged)
    };
    if let Err(err) = staged.and_then(|s| state.write(s)) {
        restore_organizer(app, old_org, old_error);
        restore_integrations(app, &ids, integrations);
        return Err(err);
    }
    let (old, before, staged) = {
        let mut inner = state.lock();
        let sessions: Vec<(String, String, String)> = inner
            .config
            .services
            .iter_mut()
            .map(|s| {
                let new = papeo_core::new_session();
                let old = std::mem::replace(&mut s.session, new.clone());
                (s.id.clone(), old, new)
            })
            .collect();
        // Na fila gravada junto com o PIN removido: mesmo que apagar demore,
        // nenhuma conta volta a usar essas sessões.
        let mut added_pending = Vec::new();
        for (_, s, _) in &sessions {
            if !inner.config.pending_removal.contains(s) {
                inner.config.pending_removal.push(s.clone());
                added_pending.push(s.clone());
            }
        }
        let before = ConfigBefore {
            open: std::mem::take(&mut inner.config.open),
            lock_pin: inner.config.lock_pin.take(),
            lock_enabled: std::mem::replace(&mut inner.config.settings.lock.enabled, false),
            added_pending,
            sessions,
        };
        let old: Vec<String> = before.sessions.iter().map(|(_, o, _)| o.clone()).collect();
        let staged = state.stage(&inner);
        (old, before, staged)
    };
    if let Err(err) = staged.and_then(|s| state.write(s)) {
        restore_config(&state, before, &ids, integrations);
        // Ainda bloqueado com o PIN: as tarefas podem voltar.
        restore_organizer(app, old_org, old_error);
        crate::mail::sync(app);
        crate::talk::sync(app);
        return Err(err);
    }
    let mut inner = state.lock();
    inner.mail.clear();
    inner.talk.clear();
    inner.wa.clear();
    inner.site_view.clear();
    inner.mail_setup.clear();
    inner.pin_retry_at = None;
    inner.recent.clear();
    inner.unread.clear();
    inner.page_unread.clear();
    inner.current_chat.clear();
    inner.pending_chat.clear();
    inner.last_used.clear();
    inner.sleeping_mail.clear();
    inner.downloads.clear();
    inner.locked = false;
    inner.unfocused_since = None;
    Ok((old, revoke))
}

/// `services.json` sem o PIN não gravou: volta, na memória, só o que a
/// recuperação mudou, e grava de novo (se outra gravação levou a versão
/// sem o PIN ao disco no meio, ela volta a ter o PIN). O app continua
/// bloqueado.
fn restore_config(
    state: &AppState,
    before: ConfigBefore,
    ids: &[String],
    integrations: Vec<ServiceIntegrations>,
) {
    let staged = {
        let mut inner = state.lock();
        let config = &mut inner.config;
        for (id, old, new) in &before.sessions {
            if let Some(s) = config
                .services
                .iter_mut()
                .find(|s| &s.id == id && &s.session == new)
            {
                s.session = old.clone();
            }
        }
        config
            .pending_removal
            .retain(|s| !before.added_pending.contains(s));
        if config.open.is_empty() {
            config.open = before.open;
        }
        config.lock_pin = before.lock_pin;
        config.settings.lock.enabled = before.lock_enabled;
        restore_accounts(config, ids, integrations);
        state.stage(&inner)
    };
    if let Err(err) = staged.and_then(|s| state.write(s)) {
        eprintln!("papeo: não deu para regravar a configuração: {err}");
    }
}

/// As tarefas voltam (memória e disco) depois de uma falha na recuperação,
/// com o app ainda bloqueado pelo PIN. Arquivo ilegível (`old_error`)
/// continua só na memória como estava, sem regravar por cima.
fn restore_organizer(app: &AppHandle, old_org: papeo_core::Organizer, old_error: Option<String>) {
    let state = app.state::<AppState>();
    let staged = {
        let mut inner = state.lock();
        inner.organizer = old_org;
        inner.organizer_error = old_error;
        if inner.organizer_error.is_some() {
            return;
        }
        state.stage_organizer(&inner)
    };
    if let Err(err) = staged.and_then(|s| state.write(s)) {
        eprintln!("papeo: não deu para regravar as tarefas: {err}");
    }
}

type ServiceIntegrations = (
    Option<papeo_core::mail::MailAccount>,
    Option<papeo_core::talk::TalkAccount>,
);

fn restore_accounts(
    config: &mut papeo_core::Config,
    ids: &[String],
    integrations: Vec<ServiceIntegrations>,
) {
    for (id, (mail, talk)) in ids.iter().zip(integrations) {
        if let Some(service) = config.services.iter_mut().find(|service| &service.id == id) {
            service.mail = mail;
            service.talk = talk;
        }
    }
}

/// A limpeza falhou antes de trocar as sessões ou o PIN.
fn restore_integrations(app: &AppHandle, ids: &[String], integrations: Vec<ServiceIntegrations>) {
    let state = app.state::<AppState>();
    restore_accounts(&mut state.lock().config, ids, integrations);
    crate::mail::sync(app);
    crate::talk::sync(app);
    crate::whatsapp::sync(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_final_write_restores_accounts_on_disk() {
        use crate::state::Inner;
        use papeo_core::{Config, LockPin, Service, ServiceKind};
        use std::{fs, sync::Mutex};

        let dir =
            std::env::temp_dir().join(format!("papeo-rollback-{}", papeo_core::new_item_id()));
        fs::create_dir(&dir).unwrap();
        let mut mail = Service::new(ServiceKind::Gmail, None, None).unwrap();
        mail.mail = Some(
            serde_json::from_value(serde_json::json!({
                "host": "mail.example.invalid", "user": "synthetic@example.invalid"
            }))
            .unwrap(),
        );
        let mut talk = Service::new(
            ServiceKind::Nextcloud,
            None,
            Some("https://talk.example.invalid".into()),
        )
        .unwrap();
        talk.talk = Some(papeo_core::talk::TalkAccount {
            server: "https://talk.example.invalid".into(),
            user: "user".into(),
            uid: "user".into(),
            site: false,
        });
        let mut config = Config {
            open: vec![mail.id.clone()],
            services: vec![mail, talk],
            lock_pin: Some(LockPin::new("1234").unwrap()),
            ..Config::default()
        };
        config.settings.lock.enabled = true;
        let state = AppState {
            store_path: dir.join("services.json"),
            organizer_path: dir.join("organizer.json"),
            sessions_dir: dir.join("sessions"),
            inner: Mutex::new(Inner::new(config)),
            config_disk: Default::default(),
            organizer_disk: Default::default(),
        };
        let (expected, ids, integrations, before, staged) = {
            let mut inner = state.lock();
            let config = &mut inner.config;
            let expected = papeo_core::encode_config(config).unwrap();
            let mut ids = Vec::new();
            let mut integrations = Vec::new();
            let mut sessions = Vec::new();
            for service in &mut config.services {
                ids.push(service.id.clone());
                integrations.push((service.mail.take(), service.talk.take()));
                let old = std::mem::replace(&mut service.session, papeo_core::new_session());
                config.pending_removal.push(old.clone());
                sessions.push((service.id.clone(), old, service.session.clone()));
            }
            let before = ConfigBefore {
                sessions,
                added_pending: config.pending_removal.clone(),
                open: std::mem::take(&mut config.open),
                lock_pin: config.lock_pin.take(),
                lock_enabled: std::mem::replace(&mut config.settings.lock.enabled, false),
            };
            (
                expected,
                ids,
                integrations,
                before,
                state.stage(&inner).unwrap(),
            )
        };

        // Bloqueia só a escrita final. O rollback seguinte pode gravar normalmente.
        // (Uma pasta no lugar do arquivo: a troca do temporário falha.)
        let blocked = state.store_path.clone();
        let _ = fs::remove_file(&blocked);
        fs::create_dir(&blocked).unwrap();
        assert!(state.write(staged).is_err());
        fs::remove_dir(&blocked).unwrap();
        restore_config(&state, before, &ids, integrations);
        assert_eq!(fs::read(&state.store_path).unwrap(), expected);
        assert_eq!(
            papeo_core::encode_config(&state.lock().config).unwrap(),
            expected
        );
        fs::remove_dir_all(dir).unwrap();
    }

    fn lock(after_minutes: u32) -> papeo_core::AppLock {
        papeo_core::AppLock {
            enabled: true,
            after_minutes,
        }
    }

    /// "Ao esconder" (0 min): esconder a principal com uma janela separada
    /// à vista ou em foco não bloqueia; sem nenhuma à vista, bloqueia.
    #[test]
    fn hiding_main_with_a_detached_window_does_not_lock() {
        assert!(!auto_lock_due(lock(0), false, false, true, None));
        assert!(!auto_lock_due(lock(0), false, true, false, None));
        assert!(auto_lock_due(lock(0), false, false, false, None));
        assert!(!auto_lock_due(lock(0), true, false, false, None));
        let off = papeo_core::AppLock {
            enabled: false,
            ..lock(0)
        };
        assert!(!auto_lock_due(off, false, false, false, None));
    }

    /// Ordem dos eventos de foco ao passar da principal para a separada:
    /// em qualquer ordem, o relógio do bloqueio não fica marcado.
    #[test]
    fn focus_moving_to_the_detached_window_does_not_start_the_clock() {
        let now = Instant::now();
        let old = now - Duration::from_secs(3600);
        // Separada ganhou o foco antes de a principal perdê-lo.
        assert_eq!(unfocused_after_main(false, true, None, now), None);
        assert_eq!(unfocused_after_main(false, true, Some(old), now), None);
        // Principal perdeu o foco para outro app: começa agora (ou mantém
        // o começo já marcado).
        assert_eq!(unfocused_after_main(false, false, None, now), Some(now));
        assert_eq!(
            unfocused_after_main(false, false, Some(old), now),
            Some(old)
        );
        assert_eq!(unfocused_after_main(true, false, Some(old), now), None);
        // Minutos: só vence depois do tempo sem foco.
        assert!(!auto_lock_due(lock(5), false, false, true, Some(now)));
        assert!(auto_lock_due(lock(5), false, false, true, Some(old)));
        assert!(!auto_lock_due(lock(5), false, true, true, Some(old)));
    }
}
