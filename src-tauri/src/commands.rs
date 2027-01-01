//! Comandos chamados pela interface (webview `ui`). Os sites dos serviços não
//! alcançam nenhum deles (ver `capabilities/`).

use crate::state::{now_secs, publish, AppState, Area, LockMethod, Snapshot};
use crate::webviews::{activate, apply_layout, close_all, hibernate};
use papeo_core::i18n::{tr, trf};
use papeo_core::{
    AppLock, MediaPolicy, NotificationPreview, QuietHours, Service, ServiceKind, DND_FOREVER,
    LOCK_MAX_MINUTES,
};
use serde::Deserialize;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_opener::OpenerExt;

type CmdResult<T = Snapshot> = Result<T, String>;

/// Com o app bloqueado, a interface só oferece "Desbloquear"; o backend
/// também recusa mudanças e acesso a arquivos (defesa em profundidade).
fn ensure_unlocked(app: &AppHandle) -> CmdResult<()> {
    if app.state::<AppState>().lock().locked {
        Err(tr("Desbloqueie o Papeo primeiro.").into())
    } else {
        Ok(())
    }
}

#[tauri::command]
pub async fn get_state(app: AppHandle) -> Snapshot {
    publish(&app)
}

#[tauri::command]
pub async fn add_service(
    app: AppHandle,
    state: State<'_, AppState>,
    kind: ServiceKind,
    name: Option<String>,
    url: Option<String>,
    reader: Option<bool>,
) -> CmdResult {
    ensure_unlocked(&app)?;
    let auto_name = name.as_deref().is_none_or(|n| n.trim().is_empty());
    let mut service = Service::new(kind, name, url)?;
    #[cfg(windows)]
    {
        service.webview_profile = crate::profiles::for_new_account();
    }
    if !auto_name {
        service.name = papeo_core::normalize_name(&service.name)?;
    }
    let id = service.id.clone();
    let session = service.session.clone();
    state.update(|inner| {
        if auto_name {
            // Segunda conta do mesmo mensageiro: "WhatsApp 2", "WhatsApp 3"…
            service.name = papeo_core::unique_name(&service.name, &inner.config.services);
        }
        // E-mail aberto no leitor do Papeo: começa pela configuração do IMAP
        // (spec 23); pelo site, como os outros serviços.
        // Nextcloud no leitor: começa pelo "Conectar ao Talk" (spec 29).
        if reader == Some(true)
            && (service.kind.supports_mail_watch()
                || service.kind == ServiceKind::Outlook
                || service.kind == ServiceKind::Nextcloud)
        {
            inner.mail_setup.insert(service.id.clone());
        }
        // WhatsApp no leitor (spec 52, R7): começa por vincular.
        if reader == Some(true) && service.kind == ServiceKind::Whatsapp {
            service.whatsapp_reader = true;
        }
        inner.config.services.push(service);
        Ok(())
    })?;
    crate::whatsapp::sync(&app);
    let result = activate(&app, Some(id.clone()));
    if result.is_err() {
        // A criação falhou antes de abrir o site. Não deixar uma conta
        // duplicada quando a pessoa tentar de novo.
        let removed = state.update(|inner| {
            if inner.config.open.contains(&id)
                || inner.detached.contains(&id)
                || !inner.service(&id).is_ok_and(|s| s.session == session)
            {
                return Ok(false);
            }
            inner.leave_split(&id);
            if inner.active.as_ref() == Some(&id) {
                inner.active = None;
            }
            inner.config.services.retain(|s| s.id != id);
            inner.last_used.remove(&id);
            inner.mail_setup.remove(&id);
            inner.health.remove(&id);
            inner.unread.remove(&id);
            Ok(true)
        });
        if matches!(removed, Ok(true)) {
            crate::sessions::remove_later(&app, vec![session]);
            crate::whatsapp::sync(&app);
        }
        apply_layout(&app);
        publish(&app);
    }
    result
}

#[tauri::command]
pub async fn remove_service(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult {
    ensure_unlocked(&app)?;
    crate::detach::attach_quiet(&app, &id);
    hibernate(&app, &id);
    // Talk: revoga a senha de app no servidor (antes de esquecer a conta).
    crate::talk::forget_remote(&app, &id);
    // WhatsApp no leitor: desvincula o aparelho (spec 52, R17).
    crate::whatsapp::forget_remote(&app, &id);
    crate::cloud::cancel_transfers(&app, Some(&id));
    crate::cloud_work::cancel_account(&app, Some(&id));
    let change = state.update(|inner| {
        let pos = inner
            .config
            .services
            .iter()
            .position(|s| s.id == id)
            .ok_or(tr("Serviço não encontrado."))?;
        inner.leave_split(&id);
        if inner.active.as_deref() == Some(id.as_str()) {
            inner.active = None;
        }
        inner.last_used.remove(&id);
        inner.sleeping_mail.remove(&id);
        inner.forget_recent(&id);
        // A cota da conta sai da preferência (spec 49, R15).
        inner
            .config
            .settings
            .mail_offline_quota
            .accounts
            .remove(&id);
        Ok(inner.config.services.remove(pos))
    });
    crate::mail_view::sync_access(&app);
    let removed = change?;
    // Apaga cookies e dados locais da sessão (pasta e, no macOS, o
    // armazenamento do WebKit), com novas tentativas se ainda estiver em uso.
    crate::sessions::remove_later(&app, vec![removed.session]);
    crate::mail::forget_logged(&app, &id);
    crate::usage::forget_logged(&app, &id);
    crate::mail::sync(&app);
    crate::talk::sync(&app);
    crate::whatsapp::sync(&app);
    apply_layout(&app);
    Ok(publish(&app))
}

/// Nome, cor e emoji do serviço (para diferenciar contas do mesmo mensageiro).
#[tauri::command]
pub async fn customize_service(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    name: String,
    color: Option<String>,
    emoji: Option<String>,
    // Trabalho/pessoal; sem valor, a conta aparece em todos os modos.
    context: Option<papeo_core::ServiceContext>,
) -> CmdResult {
    ensure_unlocked(&app)?;
    let name = papeo_core::normalize_name(&name)?;
    let color = papeo_core::normalize_color(color.as_deref())?;
    let emoji = papeo_core::normalize_emoji(emoji.as_deref())?;
    state.update(|inner| {
        let service = inner.service_mut(&id)?;
        service.name = name;
        service.color = color;
        service.emoji = emoji;
        service.context = context;
        Ok(())
    })?;
    Ok(publish(&app))
}

#[tauri::command]
pub async fn move_service(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    to: usize,
) -> CmdResult {
    ensure_unlocked(&app)?;
    state.update(|inner| {
        let services = &mut inner.config.services;
        let from = services
            .iter()
            .position(|s| s.id == id)
            .ok_or(tr("Serviço não encontrado."))?;
        let service = services.remove(from);
        let to = to.min(services.len());
        services.insert(to, service);
        Ok(())
    })?;
    Ok(publish(&app))
}

#[tauri::command]
pub async fn set_hibernation(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    minutes: u32,
    policy: Option<papeo_core::MemoryPolicy>,
) -> CmdResult {
    ensure_unlocked(&app)?;
    state.update(|inner| {
        let service = inner.service_mut(&id)?;
        service.hibernate_after_minutes = minutes.min(24 * 60);
        if let Some(policy) = policy {
            service.memory_policy = policy;
        }
        Ok(())
    })?;
    let wake = policy == Some(papeo_core::MemoryPolicy::Always) && !state.lock().reader(&id);
    if wake && crate::webviews::load_hidden(&app, &id) {
        apply_layout(&app);
    }
    Ok(publish(&app))
}

/// Avisos por IMAP de uma caixa de e-mail.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailInput {
    host: String,
    port: Option<u16>,
    user: String,
    /// Vazia: mantém a senha guardada (só se servidor e usuário não mudaram).
    password: Option<String>,
    sleep_site: bool,
    #[serde(default)]
    starttls: bool,
    #[serde(default)]
    whole_inbox: bool,
}

/// Liga, altera (`Some`) ou desliga (`None`) os avisos por IMAP da conta.
/// A senha vai para o cofre do sistema (ou arquivo só do usuário), nunca
/// para `services.json`.
#[tauri::command]
pub async fn set_mail_account(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    account: Option<MailInput>,
) -> CmdResult {
    ensure_unlocked(&app)?;
    // Site ↔ leitor numa janela separada: volta à principal antes (spec 32).
    crate::detach::attach_quiet(&app, &id);
    let (kind, previous) = {
        let inner = state.lock();
        let service = inner.service(&id)?;
        (service.kind, service.mail.clone())
    };
    // O site dormia pelo IMAP: volta a avisar quando o IMAP sai de cena.
    let slept = previous.as_ref().is_some_and(|m| m.sleep_site);
    let Some(input) = account else {
        crate::compose_window::can_switch(&id)?;
        let change = state.update(|inner| {
            inner.service_mut(&id)?.mail = None;
            Ok(())
        });
        crate::mail_view::sync_access(&app);
        change?;
        crate::mail::forget_logged(&app, &id);
        crate::mail::sync(&app);
        {
            let mut inner = state.lock();
            inner.site_view.remove(&id);
            inner.mail_setup.remove(&id);
        }
        // Sem o leitor, a conta aberta (ou a outra metade da tela dividida)
        // volta a ser o site.
        if state.lock().on_screen(&id) {
            return crate::webviews::activate(&app, Some(id));
        }
        if slept {
            crate::mail::site_fallback(&app, &id, false);
        }
        return Ok(publish(&app));
    };
    // Login da Microsoft: por aqui só muda o site hibernado (servidor e
    // usuário vêm do login, em `mail_microsoft_login`).
    if let Some(mut account) = previous
        .clone()
        .filter(|m| m.auth == papeo_core::mail::MailAuth::Microsoft)
    {
        account.sleep_site = input.sleep_site;
        state.update(|inner| {
            inner.service_mut(&id)?.mail = Some(account.clone());
            Ok(())
        })?;
        crate::mail::sync(&app);
        if slept && !account.sleep_site {
            crate::mail::site_fallback(&app, &id, false);
        }
        return Ok(publish(&app));
    }
    if !kind.supports_mail_watch() {
        return Err(tr("Esta conta ainda não aceita avisos por IMAP.").into());
    }
    // Pastas de outra conta não servem para as regras (spec 71).
    let rules = previous
        .as_ref()
        .filter(|m| {
            m.user.eq_ignore_ascii_case(input.user.trim())
                && m.host.eq_ignore_ascii_case(input.host.trim())
        })
        .map(|m| m.rules.clone())
        .unwrap_or_default();
    let account = papeo_core::mail::MailAccount {
        host: input.host,
        port: input.port.unwrap_or(if input.starttls {
            papeo_core::mail::IMAP_PORT
        } else {
            papeo_core::mail::IMAPS_PORT
        }),
        user: input.user,
        sleep_site: input.sleep_site,
        starttls: input.starttls,
        whole_inbox: input.whole_inbox,
        auth: papeo_core::mail::MailAuth::Password,
        signature: previous
            .as_ref()
            .map(|m| m.signature.clone())
            .unwrap_or_default(),
        signature_html: previous
            .as_ref()
            .map(|m| m.signature_html.clone())
            .unwrap_or_default(),
        aliases: previous
            .as_ref()
            .map(|m| m.aliases.clone())
            .unwrap_or_default(),
        rules,
    }
    .sanitized()?;
    if previous.as_ref().is_some_and(|old| {
        old.user != account.user || old.host != account.host || old.port != account.port
    }) {
        crate::compose_window::can_switch(&id)?;
    }
    let secret = input.password.filter(|p| !p.is_empty());
    match &secret {
        Some(secret) => papeo_core::mail::check_secret(secret)?,
        None => {
            // Fora do lock: arquivo ou cofre do sistema.
            let kept = crate::secrets::read(&app, &id).is_some_and(|s| s.matches(&account));
            if !kept {
                return Err(tr(
                    "Digite a senha: ela vale só para o servidor e o usuário em que foi informada.",
                )
                .into());
            }
        }
    }
    let sleeps = account.sleep_site;
    // Conta primeiro, senha depois: uma sincronização no meio não apaga a
    // senha nova por ver a conta ainda sem IMAP.
    let change = state.update(|inner| {
        inner.service_mut(&id)?.mail = Some(account.clone());
        Ok(())
    });
    crate::mail_view::sync_access(&app);
    change?;
    if let Some(secret) = secret {
        let saved = crate::secrets::Saved {
            host: account.host.clone(),
            port: account.port,
            user: account.user.clone(),
            secret,
        };
        if let Err(err) = crate::secrets::write(&app, &id, &saved) {
            let _ = state.update(|inner| {
                inner.service_mut(&id)?.mail = previous;
                Ok(())
            });
            crate::mail::sync(&app);
            return Err(err);
        }
    }
    if previous.as_ref().is_some_and(|old| {
        old.host != account.host || old.user != account.user || old.port != account.port
    }) {
        let cleanup = crate::relay::forget(&app, &id)
            .and(crate::communication::forget(&app, &id))
            .and(crate::mail_cache::forget(&app, &id));
        if let Err(e) = cleanup {
            crate::mail::restart(&app, &id);
            return Err(e);
        }
    }
    // Outro servidor, porta ou usuário: o guardado sem rede da conta antiga
    // sai (spec 42, R18).
    crate::mail_offline::forget_if_moved(&app, &id, previous.as_ref(), &account);
    // Salvar de novo tenta já, mesmo com a mesma senha.
    crate::mail::restart(&app, &id);
    if slept && !sleeps {
        crate::mail::site_fallback(&app, &id, false);
    }
    Ok(publish(&app))
}

/// Um login da Microsoft por vez (cada um espera o navegador até 5 min).
static MICROSOFT_LOGIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct LoginBusy;

impl LoginBusy {
    fn take() -> Result<Self, String> {
        use std::sync::atomic::Ordering;
        MICROSOFT_LOGIN
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map(|_| LoginBusy)
            .map_err(|_| tr("Já há um login da Microsoft aberto no navegador.").to_owned())
    }
}

impl Drop for LoginBusy {
    fn drop(&mut self) {
        MICROSOFT_LOGIN.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Avisos do Outlook por IMAP com o login da Microsoft: abre o navegador,
/// guarda o token de renovação (nunca a senha) e liga o vigia.
#[tauri::command]
pub async fn mail_microsoft_login(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    sleep_site: bool,
) -> CmdResult {
    use papeo_core::mail::{MailAccount, MailAuth, IMAPS_PORT, OUTLOOK_HOST};
    ensure_unlocked(&app)?;
    let kind = state.lock().service(&id)?.kind;
    if !kind.accepts_mail(MailAuth::Microsoft) {
        return Err(tr("O login da Microsoft vale só para contas do Outlook.").into());
    }
    crate::compose_window::can_switch(&id)?;
    let _busy = LoginBusy::take()?;
    // Recuperação do PIN ("Esqueci o PIN") durante o login: o resultado não
    // vale mais, mesmo com o app já desbloqueado por ela.
    let wipes = crate::lock::wipes();
    let opener = app.clone();
    let code = tauri::async_runtime::spawn_blocking(move || {
        crate::microsoft::login(|url| {
            use tauri_plugin_opener::OpenerExt;
            opener
                .opener()
                .open_url(url, None::<&str>)
                .map_err(|e| e.to_string())
        })
    })
    .await
    .map_err(|e| e.to_string())??;
    let tokens = crate::microsoft::exchange(code).await?;
    let refresh = tokens.refresh_token.filter(|t| !t.is_empty()).ok_or(tr(
        "A Microsoft não liberou o acesso contínuo. Tente de novo.",
    ))?;
    let user = tokens
        .id_token
        .as_deref()
        .and_then(crate::microsoft::account_email)
        .ok_or(tr(
            "A Microsoft não informou o e-mail da conta. Tente de novo.",
        ))?;
    // O login levou minutos: confere de novo o bloqueio, a recuperação e a
    // conta.
    ensure_unlocked(&app)?;
    if crate::lock::wipes() != wipes {
        return Err(tr("A conta mudou durante o login. Tente de novo.").into());
    }
    let previous = state.lock().service(&id)?.mail.clone();
    let slept = previous.as_ref().is_some_and(|m| m.sleep_site);
    // Pastas de outra conta não servem para as regras (spec 71).
    let rules = previous
        .as_ref()
        .filter(|m| m.auth == MailAuth::Microsoft && m.user.eq_ignore_ascii_case(user.trim()))
        .map(|m| m.rules.clone())
        .unwrap_or_default();
    let account = MailAccount {
        host: OUTLOOK_HOST.to_owned(),
        port: IMAPS_PORT,
        user,
        sleep_site,
        starttls: false,
        whole_inbox: false,
        auth: MailAuth::Microsoft,
        signature: previous
            .as_ref()
            .map(|m| m.signature.clone())
            .unwrap_or_default(),
        signature_html: previous
            .as_ref()
            .map(|m| m.signature_html.clone())
            .unwrap_or_default(),
        aliases: previous
            .as_ref()
            .map(|m| m.aliases.clone())
            .unwrap_or_default(),
        rules,
    }
    .sanitized()?;
    crate::compose_window::can_switch(&id)?;
    // Conta primeiro, token depois (como em `set_mail_account`).
    let change = state.update(|inner| {
        // Sob o lock: bloqueado ou com recuperação desde o começo, não grava.
        if inner.locked || crate::lock::wipes() != wipes {
            return Err(tr("A conta mudou durante o login. Tente de novo.").into());
        }
        inner.service_mut(&id)?.mail = Some(account.clone());
        Ok(())
    });
    crate::mail_view::sync_access(&app);
    change?;
    let saved = crate::secrets::Saved {
        host: account.host.clone(),
        port: account.port,
        user: account.user.clone(),
        secret: refresh,
    };
    if let Err(err) = crate::secrets::write(&app, &id, &saved) {
        // Volta a conta anterior só se nada a apagou no meio (recuperação
        // do PIN ou outra gravação): nunca devolve dados já limpos.
        let _ = state.update(|inner| {
            let service = inner.service_mut(&id)?;
            if crate::lock::wipes() == wipes && service.mail.as_ref() == Some(&account) {
                service.mail = previous;
            }
            Ok(())
        });
        crate::mail::sync(&app);
        return Err(err);
    }
    if previous.as_ref().is_some_and(|old| {
        old.user != account.user
            || old.host != account.host
            || old.port != account.port
            || old.auth != account.auth
    }) {
        let cleanup = crate::relay::forget(&app, &id)
            .and(crate::communication::forget(&app, &id))
            .and(crate::mail_cache::forget(&app, &id));
        if let Err(e) = cleanup {
            crate::mail::restart(&app, &id);
            return Err(e);
        }
    }
    crate::mail_offline::forget_if_moved(&app, &id, previous.as_ref(), &account);
    // Conta removida, com os dados apagados ou recuperação do PIN enquanto
    // gravava: o `forget`/a limpeza do cofre pode ter vindo antes desta
    // gravação (o contador sobe antes de a recuperação apagar o cofre).
    let still = crate::lock::wipes() == wipes
        && state.lock().service(&id).is_ok_and(|s| {
            s.mail
                .as_ref()
                .is_some_and(|m| m.auth == MailAuth::Microsoft && m.user == saved.user)
        });
    if !still {
        let _ = crate::secrets::delete(&app, &id);
        crate::mail::sync(&app);
        return Err(tr("A conta mudou durante o login. Tente de novo.").into());
    }
    crate::mail::restart(&app, &id);
    if slept && !sleep_site {
        crate::mail::site_fallback(&app, &id, false);
    }
    Ok(publish(&app))
}

/// Desiste do login da Microsoft aberto no navegador (diálogo fechado).
#[tauri::command]
pub fn mail_microsoft_cancel() {
    crate::microsoft::cancel_login();
}

#[tauri::command]
pub async fn set_notifications(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> CmdResult {
    state.update(|inner| {
        let service = inner.service_mut(&id)?;
        service.notifications = enabled;
        if enabled {
            service.muted_until = None;
        }
        Ok(())
    })?;
    Ok(publish(&app))
}

/// Silencia um serviço por `minutes` (0 = remove o silêncio temporário).
#[tauri::command]
pub async fn mute_service(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    minutes: u32,
) -> CmdResult {
    state.update(|inner| {
        inner.service_mut(&id)?.muted_until =
            (minutes > 0).then(|| now_secs() + u64::from(minutes.min(7 * 24 * 60)) * 60);
        Ok(())
    })?;
    Ok(publish(&app))
}

#[tauri::command]
pub async fn set_media_policy(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    policy: MediaPolicy,
) -> CmdResult {
    ensure_unlocked(&app)?;
    state.update(|inner| {
        inner.service_mut(&id)?.media = Some(policy);
        Ok(())
    })?;
    Ok(publish(&app))
}

/// Zoom absoluto (`zoom`) ou relativo (`delta`, ex.: +0.1).
#[tauri::command]
pub async fn set_zoom(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    zoom: Option<f64>,
    delta: Option<f64>,
) -> CmdResult {
    let zoom = state.update(|inner| {
        let service = inner.service_mut(&id)?;
        let target = zoom.unwrap_or(service.zoom + delta.unwrap_or(0.0));
        service.zoom = papeo_core::clamp_zoom(target);
        Ok(service.zoom)
    })?;
    if let Some(webview) = app.get_webview(&id) {
        webview.set_zoom(zoom).map_err(|e| e.to_string())?;
    }
    Ok(publish(&app))
}

#[tauri::command]
pub async fn activate_service(app: AppHandle, id: Option<String>) -> CmdResult {
    activate(&app, id)
}

/// Conta em janela separada (spec 32).
#[tauri::command]
pub async fn detach_service(app: AppHandle, id: String) -> CmdResult {
    ensure_unlocked(&app)?;
    crate::detach::detach(&app, &id)
}

/// Fecha a janela separada e mostra a conta na janela principal.
#[tauri::command]
/// `configure`: depois de voltar, a janela principal abre a configuração do
/// e-mail da conta (pedido feito na janela separada, que some aqui; o
/// pedido inteiro fica no backend para não depender dela).
pub async fn attach_service(app: AppHandle, id: String, configure: Option<bool>) -> CmdResult {
    let snap = crate::detach::attach(&app, &id)?;
    if configure == Some(true) {
        let _ = app.emit_to(
            crate::state::UI_WEBVIEW,
            crate::state::COMMAND_EVENT,
            format!("mail-setup:{id}"),
        );
    }
    Ok(snap)
}

/// Tela dividida lado a lado (spec 30; compatibilidade): `id` ao lado da
/// conta aberta.
#[tauri::command]
pub async fn split_open(
    app: AppHandle,
    id: String,
    ratio: f64,
    // Lado em que `id` fica (sem valor: à direita).
    left: Option<bool>,
) -> CmdResult {
    crate::webviews::split_open(&app, &id, ratio, left == Some(true))
}

#[tauri::command]
pub async fn split_close(app: AppHandle) -> CmdResult {
    Ok(crate::webviews::split_close(&app))
}

#[tauri::command]
pub async fn split_ratio(app: AppHandle, ratio: f64) -> CmdResult<()> {
    crate::webviews::split_ratio(&app, ratio);
    Ok(())
}

/// Tela dividida (spec 44): `id` no lado pedido (`left`, `right`, `top`,
/// `bottom`) ou no painel `pane`; `ratios`, as proporções guardadas para a
/// combinação que resulta.
#[tauri::command]
pub async fn split_place(
    app: AppHandle,
    id: String,
    side: crate::state::SplitSide,
    ratios: Option<Vec<f64>>,
    pane: Option<usize>,
) -> CmdResult {
    crate::webviews::split_place(&app, &id, side, ratios, pane)
}

/// Lado a lado (`columns`) ou um sobre o outro (`rows`), sem recarregar.
#[tauri::command]
pub async fn split_dir(
    app: AppHandle,
    dir: crate::state::SplitDir,
    ratios: Option<Vec<f64>>,
) -> CmdResult {
    Ok(crate::webviews::split_dir(&app, dir, ratios))
}

/// Todos os divisores (arraste e teclado), sem publicar.
#[tauri::command]
pub async fn split_ratios(app: AppHandle, ratios: Vec<f64>) -> CmdResult<()> {
    crate::webviews::split_ratios(&app, &ratios);
    Ok(())
}

/// Resposta rápida (mini janela): envia sem trazer o app para frente.
#[tauri::command]
pub async fn send_reply(
    app: AppHandle,
    id: String,
    chat: String,
    text: String,
    // Conversa exata das recentes (`talk:<token>`, spec 43); opcional.
    open: Option<String>,
) -> CmdResult {
    // Espera o site (ou o Talk) enviar: fora da thread principal e do executor.
    tauri::async_runtime::spawn_blocking(move || {
        crate::reply::send(&app, &id, &chat, &text, open.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Da mini janela para o app: mostra a janela principal e, se pedido, a
/// conta ou a conversa. Bloqueado, mostra só a tela de desbloqueio.
#[tauri::command]
pub async fn show_app(app: AppHandle, id: Option<String>, chat: Option<String>) -> CmdResult {
    crate::popover::hide(&app);
    crate::tray::show_main(&app);
    if app.state::<AppState>().lock().locked {
        return Ok(publish(&app));
    }
    match (id, chat) {
        (Some(id), Some(chat)) => crate::webviews::open_chat(&app, &id, &chat, true),
        (Some(id), None) => activate(&app, Some(id)),
        _ => Ok(publish(&app)),
    }
}

#[tauri::command]
pub async fn hide_popover(app: AppHandle) {
    crate::popover::hide(&app);
}

fn central_window(
    webview: &tauri::Webview,
    scope: &papeo_core::communication::Scope,
) -> CmdResult<()> {
    let label = webview.label();
    if label == crate::state::UI_WEBVIEW
        || label.strip_prefix(crate::detach::READER_PREFIX) == Some(&scope.id)
    {
        return Ok(());
    }
    Err(tr("Conta inválida.").into())
}

#[tauri::command]
pub async fn local_assist(
    app: AppHandle,
    webview: tauri::Webview,
    scope: papeo_core::communication::Scope,
    origin: papeo_core::communication::Origin,
    ticket: String,
    request: papeo_core::assistant::Request,
) -> CmdResult<papeo_core::assistant::Response> {
    central_window(&webview, &scope)?;
    crate::assistant::request(&app, &scope, &origin, ticket, request).await
}

#[tauri::command]
pub async fn central_deadlines(
    app: AppHandle,
    webview: tauri::Webview,
    scope: papeo_core::communication::Scope,
) -> CmdResult<Vec<u64>> {
    if webview.label() != crate::state::UI_WEBVIEW {
        return Err(tr("Conta inválida.").into());
    }
    crate::communication::deadlines(app, scope).await
}

#[tauri::command]
pub async fn central_list(
    app: AppHandle,
    webview: tauri::Webview,
    scope: papeo_core::communication::Scope,
) -> CmdResult<Vec<papeo_core::communication::Record>> {
    let templates_only = crate::compose_window::owns(webview.label(), &scope.id);
    if !templates_only {
        central_window(&webview, &scope)?;
    }
    crate::communication::access(app, scope, None, templates_only).await
}

#[tauri::command]
pub async fn central_change(
    app: AppHandle,
    webview: tauri::Webview,
    scope: papeo_core::communication::Scope,
    item: papeo_core::communication::Record,
    remove: bool,
) -> CmdResult<Vec<papeo_core::communication::Record>> {
    let templates_only = crate::compose_window::owns(webview.label(), &scope.id);
    if !templates_only {
        central_window(&webview, &scope)?;
    }
    crate::communication::access(app, scope, Some((item, remove)), templates_only).await
}

#[tauri::command]
pub async fn central_wa_search(
    app: AppHandle,
    webview: tauri::Webview,
    scope: papeo_core::communication::Scope,
    query: String,
    skip: usize,
) -> CmdResult<crate::whatsapp::CentralPage> {
    central_window(&webview, &scope)?;
    tauri::async_runtime::spawn_blocking(move || {
        crate::whatsapp::central_search(&app, &scope, &query, skip)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn central_open_chat(
    app: AppHandle,
    webview: tauri::Webview,
    scope: papeo_core::communication::Scope,
    origin: papeo_core::communication::Origin,
) -> CmdResult {
    central_window(&webview, &scope)?;
    crate::communication::reveal(&app, &scope, &origin)
}

#[tauri::command]
pub async fn central_review(
    app: AppHandle,
    webview: tauri::Webview,
    scope: papeo_core::communication::Scope,
) -> CmdResult<crate::communication::Review> {
    central_window(&webview, &scope)?;
    tauri::async_runtime::spawn_blocking(move || crate::communication::review(&app, &scope))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn central_workspace(
    app: AppHandle,
    webview: tauri::Webview,
    scopes: Vec<papeo_core::communication::Scope>,
    vertical: bool,
) -> CmdResult {
    if webview.label() != crate::state::UI_WEBVIEW || !(2..=3).contains(&scopes.len()) {
        return Err(tr("Conta inválida.").into());
    }
    crate::communication::workspace(&app, &scopes, vertical)
}

#[tauri::command]
pub async fn mail_relay(
    app: AppHandle,
    webview: tauri::Webview,
    scope: papeo_core::communication::Scope,
    action: crate::relay::Action,
) -> CmdResult<crate::relay::View> {
    central_window(&webview, &scope)?;
    tauri::async_runtime::spawn_blocking(move || crate::relay::settings(&app, &scope, action))
        .await
        .map_err(|e| e.to_string())?
}

/// Navega somente a conta à vista. A página remota não recebe a permissão.
#[tauri::command]
pub async fn social_open(
    app: AppHandle,
    webview: tauri::Webview,
    id: String,
    session: String,
    channel: Option<String>,
    external: bool,
) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    if webview.label() != crate::state::UI_WEBVIEW {
        return Err(tr("Serviço não encontrado.").into());
    }
    let view = app.get_webview(&id);
    let url = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        let s = inner.service(&id)?;
        if inner.locked
            || s.session != session
            || inner.active.as_deref() != Some(&id)
            || !inner.current_mode().allows(s.context)
            || inner.reader(&id)
        {
            return Err(tr("Serviço não encontrado.").into());
        }
        papeo_core::social::destination(s, channel.as_deref())
            .ok_or(tr("URL inválida."))?
            .to_owned()
    };
    if external {
        return app
            .opener()
            .open_url(&url, None::<&str>)
            .map_err(|e| e.to_string());
    }
    view.ok_or(tr("Serviço não encontrado."))?
        .navigate(url.parse().map_err(|_| tr("URL inválida."))?)
        .map_err(|e| e.to_string())
}

/// Abre o serviço e procura a conversa pelo nome (busca do próprio site).
#[tauri::command]
pub async fn open_chat(app: AppHandle, id: String, query: String, exact: bool) -> CmdResult {
    ensure_unlocked(&app)?;
    // Abrir pela lista (nome exato, `talk:<token>` ou `wa:<jid>`) conta
    // como ler.
    if exact && crate::state::is_api_key(&query) {
        app.state::<AppState>().lock().mark_read_key(&id, &query);
    } else if exact {
        state_mark_read(&app, &id, &query);
    }
    crate::webviews::open_chat(&app, &id, &query, exact)
}

fn state_mark_read(app: &AppHandle, id: &str, chat: &str) {
    app.state::<AppState>().lock().mark_read(id, chat);
}

#[tauri::command]
pub async fn hibernate_service(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult {
    if state
        .lock()
        .downloads
        .iter()
        .any(|d| d.service_id == id && d.state == crate::state::DownloadState::Downloading)
    {
        return Err(tr("Espere o download terminar antes de hibernar a conta.").into());
    }
    crate::detach::attach_quiet(&app, &id);
    let (was_active, other) = {
        let mut inner = state.lock();
        let was_active = inner.active.as_deref() == Some(id.as_str());
        inner.leave_split(&id);
        let other = inner.active.clone().filter(|a| *a != id);
        (was_active, other)
    };
    hibernate(&app, &id);
    if was_active {
        // Tela dividida: a outra metade fica sozinha (e com o foco).
        return activate(&app, other);
    }
    apply_layout(&app);
    Ok(publish(&app))
}

#[tauri::command]
pub async fn reload_service(app: AppHandle, id: String) -> CmdResult<()> {
    if crate::webviews::restart(&app, &id)? {
        publish(&app);
    }
    Ok(())
}

#[tauri::command]
pub async fn set_content_area(
    app: AppHandle,
    state: State<'_, AppState>,
    area: Area,
) -> CmdResult<()> {
    if !(area.width.is_finite() && area.height.is_finite()) || area.width < 1.0 || area.height < 1.0
    {
        return Ok(());
    }
    state.lock().area = area;
    apply_layout(&app);
    Ok(())
}

#[tauri::command]
pub async fn set_overlay(app: AppHandle, state: State<'_, AppState>, open: bool) -> CmdResult<()> {
    state.lock().overlay = open;
    apply_layout(&app);
    if !open {
        crate::webviews::focus_active(&app);
    }
    Ok(())
}

/// Não perturbe global: `None` desliga, `Some(0)` até reativar, `Some(n)` por n minutos.
#[tauri::command]
pub async fn set_dnd(
    app: AppHandle,
    state: State<'_, AppState>,
    minutes: Option<u32>,
) -> CmdResult {
    state.update(|inner| {
        inner.config.settings.dnd_until = match minutes {
            None => None,
            Some(0) => Some(DND_FOREVER),
            Some(m) => Some(now_secs() + u64::from(m.min(7 * 24 * 60)) * 60),
        };
        Ok(())
    })?;
    crate::silence::check(&app);
    Ok(publish(&app))
}

/// Fecha o cartão do resumo do silêncio (spec 17).
#[tauri::command]
pub async fn dismiss_silence_summary(app: AppHandle, state: State<'_, AppState>) -> CmdResult {
    ensure_unlocked(&app)?;
    state.lock().silence_summary = None;
    Ok(publish(&app))
}

#[tauri::command]
pub async fn set_quiet_hours(
    app: AppHandle,
    state: State<'_, AppState>,
    quiet_hours: QuietHours,
) -> CmdResult {
    state.update(|inner| {
        inner.config.settings.quiet_hours = quiet_hours.sanitized();
        Ok(())
    })?;
    crate::silence::check(&app);
    Ok(publish(&app))
}

/// Troca rápida de modo (barra lateral, atalho, bandeja).
#[tauri::command]
pub async fn set_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: papeo_core::Mode,
) -> CmdResult {
    state.update(|inner| {
        crate::state::choose_mode(inner, mode);
        Ok(())
    })?;
    Ok(publish(&app))
}

/// Escolha do modo e expediente (Configurações); desfaz a troca manual.
#[tauri::command]
pub async fn set_mode_schedule(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: papeo_core::ModeChoice,
    work_hours: papeo_core::WorkHours,
) -> CmdResult {
    ensure_unlocked(&app)?;
    state.update(|inner| {
        inner.config.settings.mode = mode;
        inner.config.settings.work_hours = work_hours.sanitized();
        inner.mode_override = None;
        Ok(())
    })?;
    Ok(publish(&app))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    close_to_tray: Option<bool>,
    start_hidden: Option<bool>,
    open_on_notification_focus: Option<bool>,
    notification_preview: Option<NotificationPreview>,
    protect_screen: Option<bool>,
    reload_above_mb: Option<u32>,
    memory_profile: Option<papeo_core::MemoryProfile>,
    memory_budget_mb: Option<u32>,
    open_links: Option<papeo_core::LinkTarget>,
    attachments: Option<papeo_core::AttachmentMode>,
    sleep_outside_mode: Option<bool>,
    account_frame: Option<bool>,
    diagnostics: Option<bool>,
    mail_undo_secs: Option<u8>,
    mail_compose: Option<papeo_core::ComposeMode>,
    mail_threads: Option<bool>,
    mail_offline: Option<bool>,
    mail_offline_quota: Option<papeo_core::mail_offline::OfflineQuota>,
    silence_summary: Option<bool>,
    usage_tracking: Option<bool>,
    home_order: Option<Vec<String>>,
    home_hidden: Option<Vec<String>>,
    voice_capture: Option<papeo_core::VoiceCapture>,
    language: Option<papeo_core::Language>,
    annotation_author: Option<String>,
    mail_global_search: Option<bool>,
}

#[tauri::command]
pub async fn set_preferences(
    app: AppHandle,
    state: State<'_, AppState>,
    prefs: Preferences,
) -> CmdResult {
    ensure_unlocked(&app)?;
    state.update(|inner| {
        let s = &mut inner.config.settings;
        if let Some(v) = prefs.close_to_tray {
            s.close_to_tray = v;
        }
        if let Some(v) = prefs.start_hidden {
            s.start_hidden = v;
        }
        if let Some(v) = prefs.open_on_notification_focus {
            s.open_on_notification_focus = v;
        }
        if let Some(v) = prefs.notification_preview {
            s.notification_preview = v;
        }
        if let Some(v) = prefs.protect_screen {
            s.protect_screen = v;
        }
        if let Some(v) = prefs.open_links {
            s.open_links = v;
        }
        if let Some(v) = prefs.attachments {
            s.attachments = v;
        }
        if let Some(v) = prefs.sleep_outside_mode {
            s.sleep_outside_mode = v;
        }
        if let Some(v) = prefs.account_frame {
            s.account_frame = v;
        }
        if let Some(v) = prefs.diagnostics {
            s.diagnostics = v;
        }
        if let Some(v) = prefs.voice_capture {
            s.voice_capture = v;
        }
        if let Some(v) = prefs.language {
            s.language = v;
        }
        if let Some(v) = prefs.silence_summary {
            s.silence_summary = v;
            // Desligado: o cartão do último resumo sai também.
            if !v {
                inner.silence_summary = None;
            }
        }
        if let Some(v) = prefs.usage_tracking {
            s.usage_tracking = v;
        }
        if let Some(v) = prefs.mail_global_search {
            s.mail_global_search = v;
        }
        if let Some(v) = prefs.annotation_author {
            s.annotation_author = Some(papeo_core::clean_author(&v));
        }
        // Ids desconhecidos ou repetidos saem no `sanitized` (spec 34 R7).
        let home = prefs.home_order.is_some() || prefs.home_hidden.is_some();
        if let Some(v) = prefs.home_order {
            s.home_order = v;
        }
        if let Some(v) = prefs.home_hidden {
            s.home_hidden = v;
        }
        if home {
            *s = std::mem::take(s).sanitized();
        }
        if let Some(v) = prefs.mail_undo_secs {
            s.mail_undo_secs = v;
            *s = std::mem::take(s).sanitized();
        }
        if let Some(v) = prefs.mail_compose {
            s.mail_compose = v;
        }
        if let Some(v) = prefs.mail_threads {
            s.mail_threads = v;
        }
        if let Some(v) = prefs.mail_offline {
            s.mail_offline = v;
        }
        if let Some(v) = prefs.mail_offline_quota.clone() {
            let ids: Vec<&str> = inner
                .config
                .services
                .iter()
                .map(|x| x.id.as_str())
                .collect();
            s.mail_offline_quota = v.sanitized(&ids);
        }
        if let Some(v) = prefs.memory_profile {
            s.memory_profile = v;
        }
        if let Some(v) = prefs.memory_budget_mb {
            s.memory_budget_mb = v;
        }
        if let Some(v) = prefs.reload_above_mb {
            s.reload_above_mb = v;
        }
        if prefs.memory_budget_mb.is_some() || prefs.reload_above_mb.is_some() {
            *s = std::mem::take(s).sanitized();
        }
        Ok(())
    })?;
    if let Some(v) = prefs.protect_screen {
        if let Some(window) = app.get_window(crate::state::MAIN_WINDOW) {
            window.set_content_protected(v).map_err(|e| e.to_string())?;
        }
        for label in [
            crate::preview::PREVIEW,
            crate::attachment::ATTACHMENT,
            crate::popover::POPOVER,
        ] {
            if let Some(window) = app.get_window(label) {
                let _ = window.set_content_protected(v);
            }
        }
        for window in crate::detach::windows(&app) {
            let _ = window.set_content_protected(v);
        }
        for window in crate::sheets::windows(&app)
            .into_iter()
            .chain(crate::pdf::windows(&app))
            .chain(crate::writer::windows(&app))
            .chain(crate::compose_window::windows(&app))
            .chain(crate::mail_view::windows(&app))
        {
            let _ = window.set_content_protected(v);
        }
        if v {
            crate::mail_view::hide_subjects(&app);
        }
    }
    if prefs.open_links == Some(papeo_core::LinkTarget::Browser) {
        crate::preview::close(&app);
    }
    // "Ler e-mail sem rede" desligado (a tela já confirmou): tudo o que foi
    // guardado sai (spec 42, R19).
    if prefs.mail_offline == Some(false) {
        let handle = app.clone();
        tauri::async_runtime::spawn_blocking(move || crate::mail_offline::clear_all(&handle))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| {
                trf(
                    "Não deu para apagar as mensagens guardadas ({erro}).",
                    &[("erro", &e)],
                )
            })?;
    }
    // Cota nova (a tela já confirmou o que sai, spec 49 R7): o excedente
    // sai agora.
    if prefs.mail_offline_quota.is_some() {
        let handle = app.clone();
        tauri::async_runtime::spawn_blocking(move || crate::mail_offline::trim(&handle, None))
            .await
            .map_err(|e| e.to_string())?;
    }
    if let Some(v) = prefs.voice_capture {
        crate::webviews::set_voice_capture(&app, v);
    }
    if let Some(v) = prefs.language {
        let before = papeo_core::i18n::lang();
        if crate::lang::apply(v) != before {
            crate::notifications::relabel();
            crate::preview::relabel(&app);
            crate::attachment::relabel(&app);
            crate::docs::relabel(&app);
            crate::sheets::relabel(&app);
            crate::pdf::relabel(&app);
            crate::writer::relabel(&app);
            // Menu do macOS na thread principal, fora do lock do estado; a
            // bandeja refaz o menu no `publish`.
            #[cfg(target_os = "macos")]
            {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || {
                    let _ = crate::menu::rebuild(&handle);
                });
            }
        }
    }
    Ok(publish(&app))
}

/// Respostas prontas (lista inteira, já na ordem desejada).
#[tauri::command]
pub async fn set_quick_replies(
    app: AppHandle,
    state: State<'_, AppState>,
    replies: Vec<papeo_core::QuickReply>,
) -> CmdResult {
    ensure_unlocked(&app)?;
    state.update(|inner| {
        let s = &mut inner.config.settings;
        s.quick_replies = replies;
        *s = std::mem::take(s).sanitized();
        Ok(())
    })?;
    Ok(publish(&app))
}

#[tauri::command]
pub async fn set_autostart(app: AppHandle, state: State<'_, AppState>, enabled: bool) -> CmdResult {
    ensure_unlocked(&app)?;
    let launcher = app.autolaunch();
    if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    }
    .map_err(|e| {
        trf(
            "Não foi possível alterar o início automático: {erro}",
            &[("erro", &e)],
        )
    })?;
    state.lock().autostart = launcher.is_enabled().unwrap_or(enabled);
    Ok(publish(&app))
}

/// `path` vem do seletor de pastas nativo; `None` volta à pasta Downloads.
#[tauri::command]
pub async fn set_downloads_dir(
    app: AppHandle,
    state: State<'_, AppState>,
    path: Option<String>,
) -> CmdResult {
    ensure_unlocked(&app)?;
    let dir = match path.map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()) {
        Some(p) => {
            let dir = PathBuf::from(&p);
            if !dir.is_absolute() || !dir.is_dir() {
                return Err(tr("Escolha uma pasta existente.").into());
            }
            Some(p)
        }
        None => None,
    };
    state.update(|inner| {
        inner.config.settings.downloads_dir = dir;
        Ok(())
    })?;
    Ok(publish(&app))
}

#[tauri::command]
pub async fn reveal_download(app: AppHandle, id: u64) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    let path = crate::downloads::path_of(&app, id)?;
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|_| tr("O arquivo não está mais nessa pasta.").to_owned())
}

#[tauri::command]
pub async fn open_downloads_dir(app: AppHandle) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    let dir = crate::downloads::downloads_dir(&app);
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn clear_downloads(app: AppHandle, state: State<'_, AppState>) -> CmdResult {
    state
        .lock()
        .downloads
        .retain(|d| d.state == crate::state::DownloadState::Downloading);
    Ok(publish(&app))
}

#[tauri::command]
pub async fn get_memory(app: AppHandle) -> crate::memory::MemoryReport {
    // Espera a thread principal: fora dos trabalhadores do runtime.
    tauri::async_runtime::spawn_blocking(move || crate::memory::report(&app))
        .await
        .unwrap_or_default()
}

/// `path` vem do diálogo nativo "Salvar como".
#[tauri::command]
pub async fn export_config(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    let (config, organizer) = {
        let inner = state.lock();
        // Tarefas não lidas: um backup sem elas apagaria as de outro computador.
        if let Some(err) = &inner.organizer_error {
            return Err(err.clone());
        }
        (inner.config.clone(), inner.organizer.clone())
    };
    tauri::async_runtime::spawn_blocking(move || {
        papeo_core::export_backup(&PathBuf::from(path), &config, &organizer)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Backup automático deste computador (spec 76).
#[tauri::command]
pub async fn auto_backup_state(app: AppHandle) -> CmdResult<crate::auto_backup::View> {
    ensure_unlocked(&app)?;
    crate::auto_backup::view(&app)
}

/// Liga na pasta escolhida no diálogo nativo, ou desliga (`None`).
#[tauri::command]
pub async fn auto_backup_set(
    app: AppHandle,
    dir: Option<PathBuf>,
) -> CmdResult<crate::auto_backup::View> {
    ensure_unlocked(&app)?;
    tauri::async_runtime::spawn_blocking(move || crate::auto_backup::set(&app, dir))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn auto_backup_now(app: AppHandle) -> CmdResult<crate::auto_backup::View> {
    ensure_unlocked(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        crate::auto_backup::now(&app)?;
        crate::auto_backup::view(&app)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Lê e confere o backup fora dos trabalhadores do runtime (arquivo de até
/// alguns MB, talvez num disco lento ou na rede).
async fn read_backup(path: String) -> CmdResult<papeo_core::Backup> {
    tauri::async_runtime::spawn_blocking(move || {
        papeo_core::read_backup(&PathBuf::from(path), crate::organizer::now_ms())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupPreview {
    services: Vec<String>,
    /// `None`: backup sem tarefas (de uma versão antiga); as atuais ficam.
    tasks: Option<usize>,
    notes: Option<usize>,
}

#[tauri::command]
pub async fn preview_backup(app: AppHandle, path: String) -> CmdResult<BackupPreview> {
    ensure_unlocked(&app)?;
    let backup = read_backup(path).await?;
    Ok(BackupPreview {
        services: backup.config.services.into_iter().map(|s| s.name).collect(),
        tasks: backup.organizer.as_ref().map(|o| o.open_count()),
        notes: backup.organizer.as_ref().map(|o| o.note_count()),
    })
}

/// Substitui serviços e configurações pelos do backup. Sessões que já
/// existirem neste computador continuam logadas; as outras pedem login.
#[tauri::command]
pub async fn import_config(app: AppHandle, state: State<'_, AppState>, path: String) -> CmdResult {
    ensure_unlocked(&app)?;
    let backup = read_backup(path).await?;
    let mut config = backup.config;
    // Mesma conta do Talk (servidor e usuário) na cópia restaurada.
    let same_talk = |old: &papeo_core::Service, services: &[papeo_core::Service]| {
        services.iter().any(|new| {
            new.id == old.id
                && matches!((&old.talk, &new.talk), (Some(a), Some(b))
                    if a.server == b.server && a.user == b.user)
        })
    };
    // Contas que somem com a restauração (ou voltam sem IMAP nem a mesma
    // conta do Talk) levam a senha junto; a do Talk que some é revogada no
    // servidor depois que a restauração der certo (a senha é lida agora,
    // do estado atual).
    let (removed, gone, talk_gone) = {
        let inner = state.lock();
        if inner.locked {
            return Err(tr("Desbloqueie o Papeo primeiro.").into());
        }
        if backup.organizer.is_some() {
            if let Some(err) = &inner.organizer_error {
                return Err(err.clone());
            }
        }
        let olds = &inner.config.services;
        let removed: Vec<String> = olds
            .iter()
            .filter(|old| {
                !same_talk(old, &config.services)
                    && !config
                        .services
                        .iter()
                        .any(|new| new.id == old.id && new.mail.is_some())
            })
            .map(|old| old.id.clone())
            .collect();
        let talk_gone: Vec<String> = olds
            .iter()
            .filter(|old| old.talk.is_some() && !same_talk(old, &config.services))
            .map(|old| old.id.clone())
            .collect();
        // Só a conta que não volta perde o tempo de uso (o IMAP e o Talk
        // acima valem por credencial, não pela conta).
        let gone: Vec<String> = olds
            .iter()
            .filter(|old| !config.services.iter().any(|new| new.id == old.id))
            .map(|old| old.id.clone())
            .collect();
        (removed, gone, talk_gone)
    };
    let revoke: Vec<_> = talk_gone
        .iter()
        .filter_map(|id| crate::talk::revoke_later_of(&app, id))
        .collect();
    close_all(&app);
    // Tarefas e contas trocam juntas, sob um lock só (e com o bloqueio
    // conferido de novo): a restauração nunca fica pela metade na memória.
    // As gravações saem depois, fora do lock. Backup sem tarefas (versão
    // antiga): as atuais continuam.
    let (staged_org, staged_config, old_org, old_config) = {
        let mut inner = state.lock();
        if inner.locked {
            return Err(tr("Desbloqueie o Papeo primeiro.").into());
        }
        // A limpeza pendente é deste computador; o backup não a traz.
        let pending = inner.config.pending_removal.clone();
        // Sessão na fila de remoção (ex.: saída por "Esqueci o PIN") não
        // volta a ser usada: a conta recebe uma sessão nova.
        for service in &mut config.services {
            if pending.contains(&service.session) {
                service.session = papeo_core::new_session();
            }
        }
        config.pending_removal = pending;
        // O aviso e a escolha sobre atualizações valem para este computador.
        config.settings.updates = inner.config.settings.updates;
        // O bloqueio também: o backup nunca traz o PIN, e restaurar não
        // pode desligar a proteção deste computador.
        config.settings.lock = inner.config.settings.lock;
        config.lock_pin = inner.config.lock_pin.clone();
        // Medir o tempo de uso é escolha deste computador (o histórico
        // também fica nele): o backup não liga nem desliga.
        config.settings.usage_tracking = inner.config.settings.usage_tracking;
        // A pasta de downloads é deste computador e só muda pelo seletor
        // (que confere a pasta): um backup de outro computador, ou
        // adulterado, não manda os arquivos dos sites para outro lugar.
        config.settings.downloads_dir = inner.config.settings.downloads_dir.clone();
        let old_org = backup
            .organizer
            .map(|organizer| std::mem::replace(&mut inner.organizer, organizer));
        let staged_org = old_org.as_ref().map(|_| state.stage_organizer(&inner));
        let old_config = std::mem::replace(&mut inner.config, config);
        inner.refresh_mail_access();
        let staged_config = state.stage(&inner);
        inner.last_used.clear();
        inner.sleeping_mail.clear();
        inner.unread.clear();
        inner.page_unread.clear();
        inner.current_chat.clear();
        (staged_org, staged_config, old_org, old_config)
    };
    // Tarefas primeiro, contas depois: se qualquer das duas não gravar (ou
    // nem serializar), tudo volta como estava, na memória e no disco.
    let org_written = match staged_org {
        Some(staged) => staged.and_then(|s| state.write(s)),
        None => Ok(()),
    };
    let written = org_written.and_then(|()| staged_config.and_then(|s| state.write(s)));
    if let Err(err) = written {
        let mut inner = state.lock();
        let had_org = old_org.is_some();
        if let Some(old) = old_org {
            inner.organizer = old;
        }
        inner.config = old_config;
        inner.refresh_mail_access();
        // As versões restauradas podem ter chegado ao disco: grava as de
        // volta (tickets novos vencem os preparados acima).
        let back_org = had_org.then(|| state.stage_organizer(&inner));
        let back_config = state.stage(&inner);
        drop(inner);
        if let Some(Ok(staged)) = back_org {
            let _ = state.write(staged);
        }
        if let Ok(staged) = back_config {
            let _ = state.write(staged);
        }
        apply_layout(&app);
        publish(&app);
        return Err(err);
    }
    crate::talk::revoke_all(revoke);
    // As regras do backup não alcançam o que chegou antes dele (spec 71, R3).
    if let Err(e) = crate::mail_rules::forget_all(&app) {
        eprintln!("papeo: não deu para reiniciar as regras de e-mail: {e}");
    }
    for id in removed {
        crate::mail::forget_logged(&app, &id);
    }
    for id in gone {
        crate::usage::forget_logged(&app, &id);
    }
    crate::mail::sync(&app);
    crate::talk::sync(&app);
    crate::whatsapp::sync(&app);
    crate::sync::mark_dirty(&app);
    crate::organizer::publish_organizer(&app);
    activate(&app, None)
}

/// "Sair da conta e apagar dados": fecha o serviço, troca a sessão por uma
/// nova (vazia) e apaga cookies, cache e conversas guardadas da antiga.
#[tauri::command]
pub async fn clear_service_data(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult {
    ensure_unlocked(&app)?;
    crate::detach::attach_quiet(&app, &id);
    hibernate(&app, &id);
    crate::talk::forget_remote(&app, &id);
    // WhatsApp no leitor: desvincula; a sessão nova começa por vincular.
    crate::whatsapp::forget_remote(&app, &id);
    crate::cloud::cancel_transfers(&app, Some(&id));
    crate::cloud_work::cancel_account(&app, Some(&id));
    let change = state.update(|inner| {
        let was_active = inner.active.as_deref() == Some(id.as_str());
        // Tela dividida com esta conta: fecha. Em foco, ela continua à vista
        // (reabre no login); na outra metade, fica a em foco.
        if inner.split.as_ref().is_some_and(|s| s.has(&id)) {
            if was_active {
                inner.split = None;
            } else {
                inner.leave_split(&id);
            }
        }
        inner.forget_recent(&id);
        let service = inner.service_mut(&id)?;
        let old = std::mem::replace(&mut service.session, papeo_core::new_session());
        // Sair da conta também desliga o IMAP e o Talk e apaga a senha.
        service.mail = None;
        service.talk = None;
        Ok((old, was_active))
    });
    crate::mail_view::sync_access(&app);
    let (old, was_active) = change?;
    crate::sessions::remove_later(&app, vec![old]);
    // A senha do Talk está no mesmo cofre (por conta).
    let forgotten = crate::mail::forget(&app, &id);
    let forgotten = forgotten.and(crate::usage::forget(&app, &id));
    crate::mail::sync(&app);
    crate::talk::sync(&app);
    crate::whatsapp::sync(&app);
    let result = if was_active {
        // Reabre já na tela de login da sessão nova.
        activate(&app, Some(id))
    } else {
        apply_layout(&app);
        Ok(publish(&app))
    };
    // A conta já saiu; o que ficou no disco é avisado.
    forgotten.map_err(|e| {
        trf(
            "A conta saiu, mas alguns dados ficaram no computador: {erro}",
            &[("erro", &e)],
        )
    })?;
    result
}

/// Quantas sessões no disco não pertencem a nenhum serviço.
#[tauri::command]
pub async fn get_orphan_sessions(app: AppHandle) -> usize {
    crate::sessions::orphans(&app).await.len()
}

/// Agenda a remoção das sessões sem serviço. Retorna quantas eram.
#[tauri::command]
pub async fn clean_orphan_sessions(app: AppHandle) -> CmdResult<usize> {
    ensure_unlocked(&app)?;
    let orphans = crate::sessions::orphans(&app).await;
    let count = orphans.len();
    crate::sessions::remove_later(&app, orphans);
    Ok(count)
}

/// Liga/desliga o bloqueio. Ligar com a autenticação do sistema exige
/// autenticar antes, para provar que esta pessoa consegue desbloquear
/// depois (o PIN do Papeo já foi digitado duas vezes ao ser criado).
#[tauri::command]
pub async fn set_lock(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
    after_minutes: u32,
) -> CmdResult {
    let (was_enabled, locked, method) = {
        let inner = state.lock();
        (
            inner.config.settings.lock.enabled,
            inner.locked,
            inner.lock_method(),
        )
    };
    if locked {
        return Err(tr("Desbloqueie o Papeo primeiro.").into());
    }
    if enabled && !was_enabled {
        match method {
            LockMethod::None => return Err(tr(crate::lock::NO_METHOD).into()),
            LockMethod::System => {
                crate::lock::confirm_identity(&app, tr("ativar o bloqueio do Papeo")).await?
            }
            LockMethod::Pin => {}
        }
    }
    state.update(|inner| {
        inner.config.settings.lock = AppLock {
            enabled,
            after_minutes: after_minutes.min(LOCK_MAX_MINUTES),
        };
        Ok(())
    })?;
    Ok(publish(&app))
}

#[tauri::command]
pub async fn lock_now(app: AppHandle) -> CmdResult {
    crate::lock::lock_app(&app);
    Ok(publish(&app))
}

/// Cria, troca (`current` = PIN atual) ou remove (`pin` = None) o PIN do
/// Papeo. Criar liga o bloqueio; remover sem autenticação do sistema o
/// desliga.
#[tauri::command]
pub async fn set_lock_pin(
    app: AppHandle,
    state: State<'_, AppState>,
    current: Option<String>,
    pin: Option<String>,
) -> CmdResult {
    ensure_unlocked(&app)?;
    if let Some(pin) = &pin {
        papeo_core::check_pin(pin)?;
    }
    let method = state.lock().lock_method();
    match method {
        LockMethod::Pin => crate::lock::verify_pin(&app, current).await?,
        LockMethod::System if pin.is_some() => {
            crate::lock::confirm_identity(&app, tr("criar um PIN do Papeo")).await?
        }
        LockMethod::System | LockMethod::None => {}
    }
    let new_pin = match pin {
        Some(pin) => Some(
            tauri::async_runtime::spawn_blocking(move || papeo_core::LockPin::new(&pin))
                .await
                .map_err(|e| e.to_string())??,
        ),
        None => None,
    };
    state.update(|inner| {
        let creating = inner.config.lock_pin.is_none() && new_pin.is_some();
        inner.config.lock_pin = new_pin;
        inner.pin_retry_at = None;
        if creating {
            inner.config.settings.lock.enabled = true;
        } else if inner.lock_method() == LockMethod::None {
            inner.config.settings.lock.enabled = false;
        }
        Ok(())
    })?;
    Ok(publish(&app))
}

/// "Esqueci o PIN" na tela de bloqueio: sai de todas as contas e apaga as
/// tarefas deste computador antes de desbloquear (ver `lock::forget_pin`).
#[tauri::command]
pub async fn forget_lock_pin(app: AppHandle) -> CmdResult {
    crate::lock::forget_pin(&app).await?;
    activate(&app, None)
}

/// Abre as opções de entrada do Windows (para configurar o PIN do Windows
/// Hello, que serve ao bloqueio mesmo sem câmera ou leitor de digital).
#[tauri::command]
pub async fn open_signin_settings(app: AppHandle) -> CmdResult<()> {
    if !cfg!(windows) {
        return Err(tr("Disponível só no Windows.").into());
    }
    app.opener()
        .open_url("ms-settings:signinoptions", None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn unlock(app: AppHandle, state: State<'_, AppState>, pin: Option<String>) -> CmdResult {
    if !state.lock().locked {
        return Ok(publish(&app));
    }
    crate::lock::confirm(&app, tr("desbloquear o Papeo"), pin).await?;
    {
        let mut inner = state.lock();
        inner.locked = false;
        inner.unfocused_since = None;
        if let Some(health) = inner
            .active
            .clone()
            .and_then(|id| inner.health.get_mut(&id))
        {
            health.grace();
        }
    }
    apply_layout(&app);
    Ok(publish(&app))
}

/// Tema da interface e da janela (os sites seguem o claro/escuro da janela).
#[tauri::command]
pub async fn set_appearance(
    app: AppHandle,
    state: State<'_, AppState>,
    appearance: papeo_core::Appearance,
) -> CmdResult {
    state.update(|inner| {
        inner.config.settings.appearance = appearance;
        Ok(())
    })?;
    if let Some(window) = app.get_window(crate::state::MAIN_WINDOW) {
        window
            .set_theme(crate::window_theme(appearance))
            .map_err(|e| e.to_string())?;
    }
    for label in [crate::preview::PREVIEW, crate::attachment::ATTACHMENT] {
        if let Some(window) = app.get_window(label) {
            let _ = window.set_theme(crate::window_theme(appearance));
        }
    }
    for window in crate::detach::windows(&app) {
        let _ = window.set_theme(crate::window_theme(appearance));
    }
    for window in crate::sheets::windows(&app)
        .into_iter()
        .chain(crate::pdf::windows(&app))
        .chain(crate::writer::windows(&app))
        .chain(crate::compose_window::windows(&app))
        .chain(crate::mail_view::windows(&app))
    {
        let _ = window.set_theme(crate::window_theme(appearance));
    }
    Ok(publish(&app))
}

/// Verificação manual (vale mesmo com a automática desligada).
#[tauri::command]
pub async fn check_update(app: AppHandle) -> CmdResult {
    crate::updater::check(&app).await?;
    Ok(publish(&app))
}

/// Instala a versão nova e reinicia o app. Só por clique na interface.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> CmdResult {
    ensure_unlocked(&app)?;
    crate::updater::install(&app).await?;
    Ok(publish(&app))
}

/// Liga/desliga a verificação automática e, com `auto`, a instalação
/// sozinha (spec 10, R8); também registra que o aviso foi visto. Sem
/// `auto`, a escolha anterior continua. Sem a verificação, nada instala
/// sozinho.
#[tauri::command]
pub async fn set_updates(
    app: AppHandle,
    state: State<'_, AppState>,
    check: bool,
    auto: Option<bool>,
) -> CmdResult {
    ensure_unlocked(&app)?;
    state.update(|inner| {
        inner.config.settings.updates = inner.config.settings.updates.chosen(check, auto);
        Ok(())
    })?;
    Ok(publish(&app))
}

/// A interface desta webview tem algo escrito ou anexado ainda não enviado
/// (`hold`), ou deixou de ter: enquanto houver, nada instala sozinho (spec
/// 10, R11). Vale por webview; a que fecha sai da conta sozinha.
#[tauri::command]
pub async fn set_update_hold(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    hold: bool,
) -> CmdResult<()> {
    let label = webview.label().to_owned();
    let mut inner = state.lock();
    if hold {
        inner.update_holds.insert(label);
    } else {
        inner.update_holds.remove(&label);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Leitor de e-mail (IMAP/SMTP), para contas com o e-mail configurado.

#[tauri::command]
pub async fn mail_folders(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    refresh: bool,
) -> CmdResult<Vec<papeo_core::mailbox::Folder>> {
    ensure_unlocked(&app)?;
    crate::mailbox::folders(app, scope, refresh).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn mail_list(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    skip: u32,
    query: String,
    filter: Option<papeo_core::mailbox::Filter>,
    validity: Option<u32>,
    hub: bool,
    terms: Option<papeo_core::mail_search::SearchTerms>,
) -> CmdResult<papeo_core::mailbox::Page> {
    ensure_unlocked(&app)?;
    let terms = checked_terms(terms)?;
    let filter = filter.unwrap_or_default();
    crate::mailbox::list(
        app,
        scope,
        folder,
        skip,
        query,
        crate::mailbox::ListOptions {
            filter,
            terms,
            validity,
            hub,
        },
    )
    .await
}

fn checked_terms(
    terms: Option<papeo_core::mail_search::SearchTerms>,
) -> CmdResult<papeo_core::mail_search::SearchTerms> {
    terms
        .unwrap_or_default()
        .checked()
        .ok_or_else(|| tr("Confira as datas da pesquisa.").into())
}

/// Quantas mensagens de uma pasta batem com a pesquisa (spec 66, R3).
#[tauri::command]
pub async fn mail_search_folder(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    query: String,
    filter: Option<papeo_core::mailbox::Filter>,
    terms: Option<papeo_core::mail_search::SearchTerms>,
) -> CmdResult<u32> {
    ensure_unlocked(&app)?;
    let terms = checked_terms(terms)?;
    let filter = filter.unwrap_or_default();
    crate::mailbox::search_count(app, scope, folder, query, filter, terms).await
}

/// Busca global (spec 47 R9–R12): até 5 mensagens da Caixa de Entrada e
/// dos Enviados da conta, sem gravar nada.
#[tauri::command]
pub async fn mail_search_global(
    app: AppHandle,
    webview: tauri::Webview,
    scope: papeo_core::communication::Scope,
    query: String,
    ticket: u64,
) -> CmdResult<crate::mailbox::GlobalSearch> {
    ensure_unlocked(&app)?;
    if webview.label() != crate::state::UI_WEBVIEW {
        return Err(tr("Conta inválida.").into());
    }
    crate::mailbox::search_global(app, scope, query, ticket).await
}

/// A paleta inicia uma rodada ou cancela só a rodada que ainda lhe pertence.
#[tauri::command]
pub async fn mail_search_session(
    app: AppHandle,
    webview: tauri::Webview,
    end: Option<u64>,
) -> CmdResult<u64> {
    if webview.label() != crate::state::UI_WEBVIEW {
        return Err(tr("Conta inválida.").into());
    }
    let readers = app.state::<crate::mailbox::MailReaders>();
    if let Some(ticket) = end {
        readers.search.end(ticket);
        Ok(0)
    } else {
        ensure_unlocked(&app)?;
        Ok(readers.search.begin())
    }
}

/// Abre o leitor da conta numa mensagem achada pela busca global (spec 47
/// R13): mostra a conta e avisa o leitor (`papeo://mail-reveal`) com a
/// pasta, o UID e a geração; geração diferente cai na busca pelo assunto.
#[tauri::command]
pub async fn mail_reveal(
    app: AppHandle,
    id: String,
    folder: String,
    uid: u32,
    validity: Option<u32>,
    subject: String,
    scope: Option<papeo_core::communication::Scope>,
) -> CmdResult {
    ensure_unlocked(&app)?;
    let verify = || -> CmdResult<()> {
        if let Some(owner) = &scope {
            if id != owner.id || crate::communication::service(&app, owner)?.mail.is_none() {
                return Err(tr("Conta inválida.").into());
            }
        }
        let state = app.state::<AppState>();
        let inner = state.lock();
        let s = inner.service(&id)?;
        if inner.locked || !inner.current_mode().allows(s.context) || s.mail.is_none() {
            return Err(tr("Conta inválida.").into());
        }
        Ok(())
    };
    verify()?;
    if !app.state::<AppState>().lock().reader(&id) {
        return Err(tr("O leitor de e-mail desta conta está desligado.").into());
    }
    let subject: String = subject.chars().filter(|c| !c.is_control()).collect();
    let subject = papeo_core::clip(&subject, 100).to_string();
    if scope.is_some()
        && (validity.is_none_or(|v| v == 0)
            || uid == 0
            || folder.len() > 4096
            || folder.chars().any(char::is_control))
    {
        return Err(tr("Conta inválida.").into());
    }
    let folder = if scope.is_some() {
        folder
    } else {
        papeo_core::clip(&folder, 1000).to_string()
    };
    let snap = crate::webviews::activate(&app, Some(id.clone()))?;
    verify()?;
    let target = if snap
        .services
        .iter()
        .any(|s| s.service.id == id && s.detached)
    {
        format!("{}{id}", crate::detach::READER_PREFIX)
    } else {
        crate::state::UI_WEBVIEW.to_string()
    };
    let _ = app.emit_to(
        target.as_str(),
        "papeo://mail-reveal",
        serde_json::json!({
            "id": id,
            "query": subject,
            "uid": uid,
            "validity": validity,
            "folder": folder,
            "owner": scope,
        }),
    );
    Ok(snap)
}

/// Não lidas por pasta (spec 40). `None`: a conexão estava ocupada e a
/// rodada pulou.
#[tauri::command]
pub async fn mail_folder_counts(
    app: AppHandle,
    id: String,
) -> CmdResult<Option<Vec<papeo_core::mailbox::Folder>>> {
    ensure_unlocked(&app)?;
    crate::mailbox::folder_counts(app, id).await
}

/// Lista guardada da última vez (spec 27), para mostrar antes do servidor.
#[tauri::command]
pub async fn mail_cached(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
) -> CmdResult<papeo_core::mail_cache::MailCache> {
    ensure_unlocked(&app)?;
    crate::mailbox::cached(app, scope).await
}

/// UIDs guardados para ler sem rede, por pasta e geração (spec 42, R9).
#[tauri::command]
pub async fn mail_offline_index(
    app: AppHandle,
    id: String,
) -> CmdResult<Vec<papeo_core::mail_offline::StoredUids>> {
    ensure_unlocked(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let account = app
            .state::<AppState>()
            .lock()
            .service(&id)?
            .mail
            .clone()
            .ok_or_else(|| tr("Esta conta não tem o e-mail por IMAP configurado.").to_string())?;
        Ok(crate::mail_offline::index(&app, &id, &account))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Mensagens e bytes guardados por conta e espaço livre no disco (spec 42,
/// R20; spec 49, R13 e R14).
#[tauri::command]
pub async fn mail_offline_usage(app: AppHandle) -> CmdResult<crate::mail_offline::OfflineUsage> {
    ensure_unlocked(&app)?;
    tauri::async_runtime::spawn_blocking(move || Ok(crate::mail_offline::usage(&app)))
        .await
        .map_err(|e| e.to_string())?
}

/// Apaga as mensagens guardadas de uma conta (spec 42, R20).
#[tauri::command]
pub async fn mail_offline_clear(app: AppHandle, id: String) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        crate::mail_offline::forget(&app, &id).map_err(|e| {
            trf(
                "Não deu para apagar as mensagens guardadas ({erro}).",
                &[("erro", &e)],
            )
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// O que uma cota tiraria de cada conta, sem apagar (spec 49, R7).
#[tauri::command]
pub async fn mail_offline_trim_preview(
    app: AppHandle,
    quota: papeo_core::mail_offline::OfflineQuota,
) -> CmdResult<Vec<crate::mail_offline::Freed>> {
    ensure_unlocked(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        Ok(crate::mail_offline::trim_preview(&app, &quota))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Um passo do adiantamento da Caixa de Entrada para ler sem rede, a partir
/// das `skip` mais novas (spec 49, R8–R11).
#[tauri::command]
pub async fn mail_prefetch(
    app: AppHandle,
    id: String,
    skip: Option<u32>,
) -> CmdResult<crate::mailbox::PrefetchStep> {
    ensure_unlocked(&app)?;
    crate::mailbox::prefetch(app, id, skip.unwrap_or(0)).await
}

#[tauri::command]
pub async fn mail_open(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    uid: u32,
    peek: Option<bool>,
    size: Option<u32>,
    validity: Option<u32>,
) -> CmdResult<papeo_core::mailbox::MessageView> {
    ensure_unlocked(&app)?;
    let peek = peek.unwrap_or(false);
    crate::mailbox::open(app, scope, folder, uid, peek, size, validity).await
}

#[tauri::command]
pub async fn mail_set_flag(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    uids: Vec<u32>,
    flag: String,
    on: bool,
    validity: Option<u32>,
) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    crate::mailbox::set_flag(app, scope, folder, uids, flag, on, validity).await
}

#[tauri::command]
pub async fn mail_move(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    uids: Vec<u32>,
    target: String,
    validity: Option<u32>,
) -> CmdResult<papeo_core::mailbox::Moved> {
    ensure_unlocked(&app)?;
    crate::mailbox::move_to(app, scope, folder, uids, target, validity).await
}

#[tauri::command]
pub async fn mail_delete(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    uids: Vec<u32>,
    validity: Option<u32>,
) -> CmdResult<papeo_core::mailbox::Moved> {
    ensure_unlocked(&app)?;
    crate::mailbox::delete(app, scope, folder, uids, validity).await
}

/// Marca todas as mensagens da pasta como lidas (spec 28).
#[tauri::command]
pub async fn mail_mark_all_read(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    crate::mailbox::mark_all_read(app, scope, folder).await
}

/// Abre o anexo na visualização (spec 21); `false`: tipo sem visualização.
#[tauri::command]
pub async fn mail_preview_attachment(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    uid: u32,
    index: u32,
    validity: Option<u32>,
) -> CmdResult<bool> {
    ensure_unlocked(&app)?;
    crate::mailbox::preview_attachment(app, scope, folder, uid, index, validity).await
}

#[tauri::command]
pub async fn mail_save_attachment(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    uid: u32,
    index: u32,
    validity: Option<u32>,
) -> CmdResult<String> {
    ensure_unlocked(&app)?;
    crate::mailbox::save_attachment(app, scope, folder, uid, index, validity).await
}

/// Anexos da original para encaminhar (spec 42, R27–R29): guardados ou do
/// servidor; sem rede, os não guardados voltam com a razão.
#[tauri::command]
pub async fn mail_forward_attachments(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    uid: u32,
    indices: Vec<u32>,
    validity: Option<u32>,
) -> CmdResult<Vec<crate::mailbox::ForwardAttachment>> {
    ensure_unlocked(&app)?;
    crate::mailbox::forward_attachments(app, scope, folder, uid, indices, validity).await
}

/// Salva vários anexos numa pasta em Downloads (spec 24); devolve a pasta.
#[tauri::command]
pub async fn mail_save_attachments(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    uid: u32,
    indices: Vec<u32>,
    subject: String,
    validity: Option<u32>,
) -> CmdResult<String> {
    ensure_unlocked(&app)?;
    crate::mailbox::save_attachments(app, scope, folder, uid, indices, subject, validity).await
}

/// Endereços conhecidos da conta que combinam com `query` (spec 25).
#[tauri::command]
pub async fn mail_contacts(
    app: AppHandle,
    id: String,
    query: String,
) -> CmdResult<Vec<papeo_core::mailbox::Addr>> {
    ensure_unlocked(&app)?;
    let (found, backfill) = crate::address_book::search(&app, &id, &query);
    if backfill {
        crate::mailbox::backfill_contacts(app, id);
    }
    Ok(found)
}

#[tauri::command]
pub async fn mail_send(app: AppHandle, id: String, draft: crate::mailbox::Draft) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    let draft = crate::mailbox::authorize_draft(&app, &id, draft)?;
    crate::mailbox::send(app, id, draft).await
}

/// Salva o rascunho na pasta Rascunhos do servidor (spec 18).
#[tauri::command]
pub async fn mail_save_draft(
    app: AppHandle,
    id: String,
    draft: crate::mailbox::Draft,
) -> CmdResult<String> {
    // O editor preserva o texto em memória enquanto o acesso está suspenso.
    ensure_unlocked(&app)?;
    let draft = crate::mailbox::authorize_draft(&app, &id, draft)?;
    crate::mailbox::save_draft(app, id, draft).await
}

/// Descarta o rascunho (apaga as versões salvas no servidor).
#[tauri::command]
pub async fn mail_discard_draft(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    token: Option<String>,
    replaces: Option<crate::mailbox::DraftRef>,
) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    crate::mailbox::discard_draft(app, scope, token, replaces).await
}

/// Abre uma mensagem da pasta Rascunhos no editor.
#[tauri::command]
pub async fn mail_open_draft(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    uid: u32,
    validity: Option<u32>,
) -> CmdResult<crate::mailbox::OpenedDraft> {
    ensure_unlocked(&app)?;
    crate::mailbox::open_draft(app, scope, folder, uid, validity).await
}

/// Responde ao pedido de confirmação de leitura de uma mensagem (spec 56):
/// envia a confirmação (`send`) ou só registra que a pessoa não quis.
/// Devolve um texto quando o pedido fica respondido com algo a dizer.
#[tauri::command]
pub async fn mail_receipt(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    uid: u32,
    validity: Option<u32>,
    send: bool,
) -> CmdResult<Option<String>> {
    ensure_unlocked(&app)?;
    crate::mailbox::receipt(app, scope, folder, uid, validity, send).await
}

/// Responde a um convite de reunião (spec 69).
#[tauri::command]
pub async fn mail_invitation_reply(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    uid: u32,
    validity: Option<u32>,
    answer: papeo_core::invitation::Answer,
) -> CmdResult<Option<String>> {
    ensure_unlocked(&app)?;
    crate::mailbox::invitation_reply(app, scope, folder, uid, validity, answer).await
}

/// "Adicionar à agenda" (spec 74). `false`: nenhum programa abriu.
#[tauri::command]
pub async fn mail_invitation_calendar(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    uid: u32,
    validity: Option<u32>,
) -> CmdResult<bool> {
    ensure_unlocked(&app)?;
    crate::mailbox::invitation_calendar(app, scope, folder, uid, validity).await
}

/// Cria uma pasta (spec 73) e devolve o caminho dela.
#[tauri::command]
pub async fn mail_folder_create(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    parent: Option<String>,
    name: String,
) -> CmdResult<String> {
    ensure_unlocked(&app)?;
    crate::mail_folders::create(app, scope, parent, name).await
}

#[tauri::command]
pub async fn mail_folder_rename(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    name: String,
) -> CmdResult<crate::mail_folders::Moved> {
    ensure_unlocked(&app)?;
    let moved = crate::mail_folders::rename(app.clone(), scope, folder, name).await?;
    // As regras podem ter mudado.
    publish(&app);
    Ok(moved)
}

#[tauri::command]
pub async fn mail_folder_delete(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    crate::mail_folders::delete(app, scope, folder).await
}

/// Esvazia a Lixeira ou o Spam (spec 73): sem `seen`, só conta.
#[tauri::command]
pub async fn mail_folder_empty(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    folder: String,
    seen: Option<papeo_core::mailbox::Emptying>,
) -> CmdResult<papeo_core::mailbox::Emptying> {
    ensure_unlocked(&app)?;
    crate::mail_folders::empty(app, scope, folder, seen).await
}

/// Se o remetente pede atenção (spec 70): só olha os contatos guardados.
#[tauri::command]
pub async fn mail_sender_check(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    from: papeo_core::mailbox::Addr,
) -> CmdResult<Option<papeo_core::address_book::Suspicion>> {
    ensure_unlocked(&app)?;
    let account = crate::mailbox::scoped_account(&app, &scope)?;
    if account.owns(&from.email) {
        return Ok(None);
    }
    let (found, backfill) = crate::address_book::suspicion(&app, &scope.id, &from);
    if backfill {
        crate::mailbox::backfill_contacts(app, scope.id);
    }
    Ok(found)
}

/// "Conheço este endereço" (spec 70, R4).
#[tauri::command]
pub async fn mail_sender_known(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    from: papeo_core::mailbox::Addr,
) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    crate::mailbox::scoped_account(&app, &scope)?;
    if crate::address_book::trust(&app, &scope.id, &from) {
        Ok(())
    } else {
        Err(tr("Endereço inválido.").into())
    }
}

/// Envio com espera para desfazer (spec 16): confere, guarda e agenda.
#[tauri::command]
pub async fn mail_send_later(
    app: AppHandle,
    id: String,
    draft: crate::mailbox::Draft,
) -> CmdResult<crate::outbox::Hold> {
    ensure_unlocked(&app)?;
    let draft = crate::mailbox::authorize_draft(&app, &id, draft)?;
    // Montar o e-mail (anexos em base64) e gravá-lo é trabalho de CPU e
    // disco: fora do executor assíncrono.
    tauri::async_runtime::spawn_blocking(move || crate::outbox::hold(&app, id, draft))
        .await
        .map_err(|e| e.to_string())?
}

/// Agenda o envio (spec 41) para `at` (segundos Unix).
#[tauri::command]
pub async fn mail_schedule(
    app: AppHandle,
    id: String,
    draft: crate::mailbox::Draft,
    at: u64,
) -> CmdResult<crate::scheduled::ScheduledView> {
    ensure_unlocked(&app)?;
    let draft = crate::mailbox::authorize_draft(&app, &id, draft)?;
    tauri::async_runtime::spawn_blocking(move || crate::scheduled::schedule(&app, id, draft, at))
        .await
        .map_err(|e| e.to_string())?
}

/// Agendados da conta, pela hora (spec 41, R14).
#[tauri::command]
pub async fn mail_scheduled(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
) -> CmdResult<Vec<crate::scheduled::ScheduledView>> {
    let permit = app.state::<AppState>().lock().mail_permit(&scope)?;
    let list = crate::scheduled::list(&app, &scope.id)?;
    if !permit.active() {
        return Err(tr("Conta inválida.").into());
    }
    Ok(list)
}

#[tauri::command]
pub async fn mail_schedule_cancel(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    sched_id: String,
) -> CmdResult<()> {
    crate::scheduled::take_draft(&app, &sched_id, scope).map(|_| ())
}

/// Editar um agendado: sai da fila e volta ao editor.
#[tauri::command]
pub async fn mail_schedule_edit(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    sched_id: String,
) -> CmdResult<crate::mailbox::Draft> {
    crate::scheduled::take_draft(&app, &sched_id, scope)
}

/// Enviar agora: sai da fila e passa pela espera para desfazer (R17).
#[tauri::command]
pub async fn mail_schedule_now(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
    sched_id: String,
) -> CmdResult<crate::outbox::Hold> {
    let permit = app.state::<AppState>().lock().mail_permit(&scope)?;
    tauri::async_runtime::spawn_blocking(move || {
        crate::scheduled::send_now(&app, &sched_id, scope, permit)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Desfaz um envio em espera; `None` se ele já saiu.
#[tauri::command]
pub async fn mail_send_cancel(
    app: AppHandle,
    hold_id: String,
) -> CmdResult<Option<crate::mailbox::Draft>> {
    ensure_unlocked(&app)?;
    crate::outbox::cancel(&app, &hold_id)
}

/// Envios da conta ainda na espera, para o "Desfazer" de qualquer janela.
#[tauri::command]
pub async fn mail_send_waiting(
    app: AppHandle,
    id: String,
) -> CmdResult<Vec<crate::outbox::WaitingView>> {
    ensure_unlocked(&app)?;
    crate::outbox::waiting(&app, &id)
}

/// E-mails guardados da conta que ainda não voltaram ao editor (desfeitos,
/// com falha ou que ficaram na espera quando o app fechou).
#[tauri::command]
pub async fn mail_unsent(app: AppHandle, id: String) -> CmdResult<Vec<crate::outbox::Unsent>> {
    ensure_unlocked(&app)?;
    // Lê e interpreta os arquivos da fila (anexos em base64): disco e CPU,
    // fora do executor assíncrono.
    tauri::async_runtime::spawn_blocking(move || crate::outbox::unsent(&app, &id))
        .await
        .map_err(|e| e.to_string())?
}

/// O e-mail guardado voltou ao editor: apaga o arquivo.
#[tauri::command]
pub async fn mail_unsent_taken(app: AppHandle, hold_id: String) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    tauri::async_runtime::spawn_blocking(move || crate::outbox::taken(&app, &hold_id))
        .await
        .map_err(|e| e.to_string())?
}

/// Assinatura do leitor de e-mail da conta (spec 16).
#[tauri::command]
pub async fn set_mail_signature(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    signature: String,
    html: Option<String>,
) -> CmdResult {
    ensure_unlocked(&app)?;
    let text = papeo_core::mail::normalize_signature(&signature);
    // Formatada (spec 22): limpa antes de guardar; sem ela, só texto.
    let html = match html {
        Some(html) if !text.is_empty() => papeo_core::signature::sanitize_signature_html(&html)?,
        _ => String::new(),
    };
    state.update(|inner| {
        let mail = inner
            .service_mut(&id)?
            .mail
            .as_mut()
            .ok_or(tr("Esta conta não tem o e-mail por IMAP configurado."))?;
        mail.signature = text;
        mail.signature_html = html.into();
        Ok(())
    })?;
    Ok(publish(&app))
}

/// Outros endereços da pessoa naquela conta (spec 09, R20): ficam fora dos
/// destinatários de "Responder a todos".
#[tauri::command]
pub async fn set_mail_aliases(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    aliases: Vec<String>,
) -> CmdResult {
    ensure_unlocked(&app)?;
    state.update(|inner| {
        let mail = inner
            .service_mut(&id)?
            .mail
            .as_mut()
            .ok_or(tr("Esta conta não tem o e-mail por IMAP configurado."))?;
        mail.aliases = papeo_core::mail::normalize_aliases(&aliases, &mail.user);
        Ok(())
    })?;
    Ok(publish(&app))
}

/// Regras para e-mails novos de uma conta (spec 71).
#[tauri::command]
pub async fn set_mail_rules(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    rules: Vec<papeo_core::mail_rules::MailRule>,
) -> CmdResult {
    ensure_unlocked(&app)?;
    let rules = papeo_core::mail_rules::checked(rules)?;
    let on = rules.iter().any(|r| r.enabled);
    let idle = state.update(|inner| {
        let mail = inner
            .service_mut(&id)?
            .mail
            .as_mut()
            .ok_or(tr("Esta conta não tem o e-mail por IMAP configurado."))?;
        let idle = !mail.rules.iter().any(|r| r.enabled);
        mail.rules = rules;
        Ok(idle)
    })?;
    // Sem regra ligada até agora (ou daqui em diante), ninguém acompanha a
    // pasta: começa do e-mail mais novo (R3).
    crate::mail_rules::changed(&app, &id, idle || !on);
    Ok(publish(&app))
}

/// "Aplicar agora": as regras na Caixa de Entrada inteira (spec 71, R3).
#[tauri::command]
pub async fn mail_apply_rules(
    app: AppHandle,
    scope: papeo_core::communication::Scope,
) -> CmdResult<papeo_core::mailbox::RuleRun> {
    ensure_unlocked(&app)?;
    crate::mailbox::apply_rules(app, scope).await
}

/// Assinatura de uma conta para o editor (spec 22): a formatada não vai no
/// estado publicado.
#[derive(serde::Serialize)]
pub struct MailSignature {
    text: String,
    html: String,
}

#[tauri::command]
pub async fn mail_signature(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<MailSignature> {
    ensure_unlocked(&app)?;
    let inner = state.lock();
    let mail = inner
        .service(&id)?
        .mail
        .as_ref()
        .ok_or(tr("Esta conta não tem o e-mail por IMAP configurado."))?;
    Ok(MailSignature {
        text: mail.signature.clone(),
        html: mail.signature_html.to_string(),
    })
}

/// Conta com o leitor: mostra o site (`true`) ou volta ao leitor.
#[tauri::command]
pub async fn mail_show_site(app: AppHandle, id: String, site: bool) -> CmdResult {
    ensure_unlocked(&app)?;
    crate::webviews::show_site(&app, &id, site)
}

/// Mostra um arquivo salvo pelo leitor (anexo) na pasta dele.
#[tauri::command]
pub async fn mail_reveal_file(app: AppHandle, path: String) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    // Abre o Finder/Explorer por cima de tudo: não com o app bloqueado (o
    // aviso "Mostrar na pasta" pode ser clicado depois do bloqueio).
    ensure_unlocked(&app)?;
    // Só o que está na pasta de downloads (onde o leitor salva). Mostra o
    // caminho já resolvido, o mesmo que foi conferido.
    let dir = crate::downloads::downloads_dir(&app);
    let resolved = std::path::PathBuf::from(path)
        .canonicalize()
        .ok()
        .zip(dir.canonicalize().ok())
        .filter(|(p, d)| p.starts_with(d))
        .map(|(p, _)| p);
    let Some(path) = resolved else {
        return Err(tr("Arquivo fora da pasta de downloads.").into());
    };
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Leitor do Nextcloud Talk (spec 29)

#[tauri::command]
pub async fn talk_login(app: AppHandle, id: String) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    crate::talk::login(app, id, false).await
}

#[tauri::command]
pub async fn talk_login_cancel(app: AppHandle, id: String) -> CmdResult<()> {
    crate::talk::login_cancel(&app, &id);
    Ok(())
}

#[tauri::command]
pub async fn talk_logout(app: AppHandle, id: String) -> CmdResult {
    ensure_unlocked(&app)?;
    crate::talk::logout(app.clone(), id).await?;
    Ok(publish(&app))
}

#[tauri::command]
pub async fn talk_rooms(
    app: AppHandle,
    webview: tauri::Webview,
    scope: papeo_core::communication::Scope,
    generation: u64,
    recent: bool,
) -> CmdResult<Vec<papeo_core::talk::Room>> {
    ensure_unlocked(&app)?;
    central_window(&webview, &scope)?;
    crate::talk::rooms(app, scope, generation, recent).await
}

#[tauri::command]
pub async fn talk_messages(
    app: AppHandle,
    webview: tauri::Webview,
    scope: papeo_core::communication::Scope,
    generation: u64,
    token: String,
    before: Option<i64>,
) -> CmdResult<crate::talk::Chunk> {
    ensure_unlocked(&app)?;
    central_window(&webview, &scope)?;
    crate::talk::messages(app, scope, generation, token, before).await
}

#[tauri::command]
pub async fn talk_wait(
    app: AppHandle,
    id: String,
    token: String,
    after: i64,
) -> CmdResult<crate::talk::Chunk> {
    ensure_unlocked(&app)?;
    crate::talk::wait(app, id, token, after).await
}

#[tauri::command]
pub async fn talk_send(
    app: AppHandle,
    id: String,
    token: String,
    text: String,
    reply_to: Option<i64>,
) -> CmdResult<Option<papeo_core::talk::Message>> {
    ensure_unlocked(&app)?;
    crate::talk::send_message(app, id, token, text, reply_to).await
}

#[tauri::command]
pub async fn talk_read(app: AppHandle, id: String, token: String, last: i64) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    crate::talk::mark_read(app, id, token, last).await
}

#[tauri::command]
pub async fn talk_change(
    app: AppHandle,
    webview: tauri::Webview,
    scope: papeo_core::communication::Scope,
    generation: u64,
    change: papeo_core::talk::changes::Change,
) -> CmdResult<papeo_core::talk::changes::Allowed> {
    central_window(&webview, &scope)?;
    crate::talk::change(&app, &scope, generation, change).await
}

#[tauri::command]
pub async fn talk_react(
    app: AppHandle,
    id: String,
    token: String,
    message: i64,
    emoji: String,
    on: bool,
) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    crate::talk::react(app, id, token, message, emoji, on).await
}

#[tauri::command]
pub async fn talk_mentions(
    app: AppHandle,
    id: String,
    token: String,
    search: String,
) -> CmdResult<Vec<papeo_core::talk::Mention>> {
    ensure_unlocked(&app)?;
    crate::talk::mentions(app, id, token, search).await
}

#[tauri::command]
pub async fn talk_avatar(
    app: AppHandle,
    id: String,
    token: String,
    version: String,
) -> CmdResult<Option<String>> {
    ensure_unlocked(&app)?;
    crate::talk::avatar(app, id, token, version).await
}

#[tauri::command]
pub async fn talk_preview(app: AppHandle, id: String, file: String) -> CmdResult<Option<String>> {
    ensure_unlocked(&app)?;
    crate::talk::preview(app, id, file).await
}

#[tauri::command]
pub async fn talk_file(
    app: AppHandle,
    id: String,
    path: String,
    name: String,
    open: bool,
) -> CmdResult<String> {
    ensure_unlocked(&app)?;
    crate::talk::file(app, id, path, name, open).await
}

#[tauri::command]
pub async fn talk_upload(app: AppHandle, id: String, token: String, path: String) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    crate::talk::upload(app, id, token, path).await
}

/// Envia bytes colados ou arrastados para a conversa (spec 29, R18): o
/// corpo cru traz o cabeçalho (conta, conversa, nome) e o arquivo.
#[tauri::command]
pub async fn talk_upload_bytes(app: AppHandle, request: tauri::ipc::Request<'_>) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    let tauri::ipc::InvokeBody::Raw(body) = request.body() else {
        return Err(tr("Arquivo não encontrado.").into());
    };
    crate::talk::upload_bytes(app, body).await
}

// ---------------------------------------------------------------------------
// WhatsApp pelo leitor do Papeo (spec 52)

#[tauri::command]
pub async fn wa_state(app: AppHandle, id: String) -> CmdResult<crate::whatsapp::LinkState> {
    crate::whatsapp::link_state(&app, &id)
}

#[tauri::command]
pub async fn wa_link(
    app: AppHandle,
    id: String,
    phone: Option<String>,
    verify: Option<bool>,
) -> CmdResult<()> {
    crate::whatsapp::link(&app, &id, phone, verify.unwrap_or(false))
}

#[tauri::command]
pub async fn wa_link_cancel(app: AppHandle, id: String) -> CmdResult<()> {
    crate::whatsapp::link_cancel(&app, &id)
}

#[tauri::command]
pub async fn wa_unlink(app: AppHandle, id: String) -> CmdResult {
    crate::whatsapp::unlink(&app, &id).await?;
    Ok(publish(&app))
}

/// Volta a conta ao site de vez (a sessão nativa para; as chaves ficam).
#[tauri::command]
pub async fn wa_use_site(app: AppHandle, id: String) -> CmdResult {
    ensure_unlocked(&app)?;
    crate::webviews::whatsapp_use_site(&app, &id)
}

#[tauri::command]
pub async fn wa_chats(app: AppHandle, id: String) -> CmdResult<Vec<papeo_whatsapp::ChatView>> {
    crate::whatsapp::chats(&app, &id)
}

#[tauri::command]
pub async fn wa_messages(
    app: AppHandle,
    id: String,
    chat: String,
    before: Option<String>,
) -> CmdResult<Vec<papeo_whatsapp::Msg>> {
    crate::whatsapp::messages(&app, &id, &chat, before.as_deref())
}

#[tauri::command]
pub async fn wa_older(app: AppHandle, id: String, chat: String) -> CmdResult<()> {
    crate::whatsapp::older(&app, &id, &chat).await
}

#[tauri::command]
pub async fn wa_keep_more(app: AppHandle, id: String, chat: String, on: bool) -> CmdResult<()> {
    crate::whatsapp::keep_more(&app, &id, &chat, on)
}

#[tauri::command]
pub async fn wa_open(app: AppHandle, id: String, chat: Option<String>) -> CmdResult<()> {
    crate::whatsapp::set_open(&app, &id, chat)
}

#[tauri::command]
pub async fn wa_read(app: AppHandle, id: String, chat: String) -> CmdResult<()> {
    crate::whatsapp::read(&app, &id, &chat).await
}

#[tauri::command]
pub async fn wa_send(
    app: AppHandle,
    id: String,
    chat: String,
    text: String,
    quote: Option<String>,
    mentions: Option<Vec<String>>,
) -> CmdResult<papeo_whatsapp::Msg> {
    let mentions = mentions.unwrap_or_default();
    crate::whatsapp::send(&app, &id, &chat, &text, quote.as_deref(), &mentions).await
}

/// Envia bytes arrastados, colados ou gravados (spec 52, R47 e R48): o
/// corpo cru traz o cabeçalho (conta, conversa, nome) e o arquivo.
#[tauri::command]
pub async fn wa_upload_bytes(
    app: AppHandle,
    request: tauri::ipc::Request<'_>,
) -> CmdResult<papeo_whatsapp::Msg> {
    let tauri::ipc::InvokeBody::Raw(body) = request.body() else {
        return Err(tr("Arquivo não encontrado.").into());
    };
    crate::whatsapp::upload_bytes(&app, body).await
}

/// Digitando, gravando ou parou (R42).
#[tauri::command]
pub async fn wa_typing(app: AppHandle, id: String, chat: String, state: String) -> CmdResult<()> {
    crate::whatsapp::typing(&app, &id, &chat, &state).await
}

/// Conversa aberta e à vista: aparece disponível (R2, R42).
#[tauri::command]
pub async fn wa_active(app: AppHandle, id: String, active: bool) -> CmdResult<()> {
    crate::whatsapp::set_active(&app, &id, active).await
}

/// Vota numa enquete (R44).
#[tauri::command]
pub async fn wa_poll_vote(
    app: AppHandle,
    id: String,
    chat: String,
    msg: String,
    options: Vec<String>,
) -> CmdResult<papeo_whatsapp::Msg> {
    crate::whatsapp::poll_vote(&app, &id, &chat, &msg, &options).await
}

/// Busca na conversa (R46).
#[tauri::command]
pub async fn wa_search(
    app: AppHandle,
    id: String,
    chat: String,
    query: String,
) -> CmdResult<Vec<papeo_whatsapp::Found>> {
    crate::whatsapp::search(&app, &id, &chat, &query)
}

/// Dados da conversa (R49).
#[tauri::command]
pub async fn wa_chat_info(
    app: AppHandle,
    id: String,
    chat: String,
) -> CmdResult<crate::whatsapp::ChatInfoView> {
    crate::whatsapp::chat_info(&app, &id, &chat).await
}

/// Bloqueia ou desbloqueia o contato (R49).
#[tauri::command]
pub async fn wa_block(app: AppHandle, id: String, chat: String, on: bool) -> CmdResult<()> {
    crate::whatsapp::block(&app, &id, &chat, on).await
}

/// Sai do grupo (R49).
#[tauri::command]
pub async fn wa_leave_group(app: AppHandle, id: String, chat: String) -> CmdResult<()> {
    crate::whatsapp::leave_group(&app, &id, &chat).await
}

/// Mídia de uma mensagem (R19): `view`, `save` ou `data`.
#[tauri::command]
pub async fn wa_media(
    app: AppHandle,
    id: String,
    chat: String,
    msg: String,
    mode: crate::whatsapp::MediaMode,
) -> CmdResult<tauri::ipc::Response> {
    crate::whatsapp::media(&app, &id, &chat, &msg, mode).await
}

/// Envia um arquivo escolhido no diálogo do sistema (R20).
#[tauri::command]
pub async fn wa_upload(
    app: AppHandle,
    id: String,
    chat: String,
    path: String,
    caption: Option<String>,
    quote: Option<String>,
) -> CmdResult<papeo_whatsapp::Msg> {
    crate::whatsapp::upload(
        &app,
        &id,
        &chat,
        &path,
        caption.as_deref(),
        quote.as_deref(),
    )
    .await
}

#[tauri::command]
pub async fn wa_react(
    app: AppHandle,
    id: String,
    chat: String,
    msg: String,
    emoji: String,
) -> CmdResult<papeo_whatsapp::Msg> {
    crate::whatsapp::react(&app, &id, &chat, &msg, &emoji).await
}

/// Organizar a conversa (R26–R31) e lembrar depois (R37).
#[tauri::command]
pub async fn wa_chat_action(
    app: AppHandle,
    id: String,
    chat: String,
    action: crate::whatsapp::ChatAction,
) -> CmdResult<()> {
    crate::whatsapp::chat_action(&app, &id, &chat, action).await
}

/// Editar, apagar e favoritar uma mensagem (R32, R33, R35).
#[tauri::command]
pub async fn wa_msg_action(
    app: AppHandle,
    id: String,
    chat: String,
    msg: String,
    action: crate::whatsapp::MsgAction,
) -> CmdResult<Option<papeo_whatsapp::Msg>> {
    crate::whatsapp::msg_action(&app, &id, &chat, &msg, action).await
}

/// Etiquetas em mensagens da conta (spec 57, R3).
#[tauri::command]
pub async fn wa_labels(app: AppHandle, id: String) -> CmdResult<Vec<papeo_whatsapp::LabelView>> {
    crate::whatsapp::labels(&app, &id)
}

/// Põe ou muda a etiqueta de uma mensagem (spec 57, R1, R2).
#[tauri::command]
pub async fn wa_label_set(
    app: AppHandle,
    id: String,
    chat: String,
    msg: String,
    name: String,
    note: String,
) -> CmdResult<papeo_whatsapp::LabelView> {
    crate::whatsapp::label_set(&app, &id, &chat, &msg, &name, &note).await
}

/// Tira a etiqueta de uma mensagem (spec 57, R2).
#[tauri::command]
pub async fn wa_label_remove(
    app: AppHandle,
    id: String,
    chat: String,
    msg: String,
) -> CmdResult<()> {
    crate::whatsapp::label_remove(&app, &id, &chat, &msg)
}

/// Se a mensagem etiquetada ainda está guardada na conversa (spec 57, R4).
#[tauri::command]
pub async fn wa_label_stored(
    app: AppHandle,
    id: String,
    chat: String,
    msg: String,
) -> CmdResult<bool> {
    crate::whatsapp::label_stored(&app, &id, &chat, &msg)
}

/// A cópia do áudio de uma mensagem etiquetada, em `data:` (spec 57, R5).
#[tauri::command]
pub async fn wa_label_audio(
    app: AppHandle,
    id: String,
    chat: String,
    msg: String,
) -> CmdResult<String> {
    crate::whatsapp::label_audio(&app, &id, &chat, &msg).await
}

/// Transcreve neste computador o áudio de uma mensagem (spec 58, R4–R6);
/// devolve o texto.
#[tauri::command]
pub async fn wa_transcribe(
    app: AppHandle,
    id: String,
    chat: String,
    msg: String,
) -> CmdResult<String> {
    crate::whatsapp::transcribe(&app, &id, &chat, &msg).await
}

/// Cancela a transcrição em andamento (spec 58, R4).
#[tauri::command]
pub async fn wa_transcribe_cancel(app: AppHandle) -> CmdResult<()> {
    crate::speech::cancel(&app);
    Ok(())
}

/// Mensagens etiquetadas da conta do Talk (spec 60, R3).
#[tauri::command]
pub async fn talk_labels(
    app: AppHandle,
    id: String,
) -> CmdResult<Vec<papeo_core::talk_labels::Label>> {
    ensure_unlocked(&app)?;
    crate::talk_labels::list(&app, &id)
}

/// Põe ou muda a etiqueta de uma mensagem do Talk (spec 60, R1 e R2); `msg`
/// é a cópia que a tela mostra, posta nos limites pelo backend.
#[tauri::command]
pub async fn talk_label_set(
    app: AppHandle,
    id: String,
    room: String,
    room_name: String,
    name: String,
    note: String,
    msg: papeo_core::talk_labels::Kept,
) -> CmdResult<Vec<papeo_core::talk_labels::Label>> {
    ensure_unlocked(&app)?;
    crate::talk_labels::set(&app, &id, &room, &room_name, &name, &note, &msg)
}

#[tauri::command]
pub async fn talk_label_remove(
    app: AppHandle,
    id: String,
    room: String,
    msg: i64,
) -> CmdResult<Vec<papeo_core::talk_labels::Label>> {
    ensure_unlocked(&app)?;
    crate::talk_labels::remove(&app, &id, &room, msg)
}

/// Transcreve um arquivo de áudio de uma mensagem do Talk (spec 59, R1); o
/// andamento vai só para a janela que pediu.
#[tauri::command]
pub async fn talk_transcribe(
    app: AppHandle,
    webview: tauri::Webview,
    id: String,
    path: String,
    ticket: u64,
) -> CmdResult<String> {
    ensure_unlocked(&app)?;
    let who = (webview.label().to_owned(), ticket);
    crate::talk::transcribe(app, who, id, path).await
}

/// Cancela o pedido de transcrição `ticket` desta janela (spec 59, R9): em
/// andamento ou ainda por começar. Não atinge o de outra janela.
#[tauri::command]
pub async fn transcribe_cancel(
    app: AppHandle,
    webview: tauri::Webview,
    ticket: u64,
) -> CmdResult<()> {
    crate::speech::cancel_for(&app, (webview.label().to_owned(), ticket));
    Ok(())
}

/// Transcreve um anexo de áudio de um e-mail (spec 59, R2); o andamento vai
/// só para a janela que pediu.
#[tauri::command]
pub async fn mail_transcribe(
    webview: tauri::Webview,
    scope: papeo_core::communication::Scope,
    folder: String,
    uid: u32,
    index: u32,
    validity: Option<u32>,
    ticket: u64,
) -> CmdResult<String> {
    let app = webview.app_handle().clone();
    ensure_unlocked(&app)?;
    let who = (webview.label().to_owned(), ticket);
    crate::mailbox::transcribe(app, who, scope, folder, uid, index, validity).await
}

/// Modelos de transcrição: o instalado e o download (spec 58, R1).
#[tauri::command]
pub async fn speech_state(app: AppHandle) -> CmdResult<crate::speech::StateView> {
    Ok(crate::speech::state(&app))
}

/// Baixa um modelo de transcrição, a pedido da pessoa (spec 58, R2).
#[tauri::command]
pub async fn speech_download(app: AppHandle, model: String) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    crate::speech::download(&app, &model)
}

/// Cancela o download do modelo ou descarta o que parou no meio (spec 58,
/// R2).
#[tauri::command]
pub async fn speech_download_cancel(app: AppHandle) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    crate::speech::download_cancel(&app);
    Ok(())
}

/// Apaga o modelo de transcrição instalado (spec 58, R3).
#[tauri::command]
pub async fn speech_remove(app: AppHandle) -> CmdResult<()> {
    ensure_unlocked(&app)?;
    crate::speech::remove(&app)
}

/// Encaminhar uma mensagem (R34).
#[tauri::command]
pub async fn wa_forward(
    app: AppHandle,
    id: String,
    chat: String,
    msg: String,
    to: Vec<String>,
) -> CmdResult<usize> {
    crate::whatsapp::forward(&app, &id, &chat, &msg, &to).await
}

/// Conversa nova pelo número (R38).
#[tauri::command]
pub async fn wa_new_chat(app: AppHandle, id: String, phone: String) -> CmdResult<String> {
    crate::whatsapp::new_chat(&app, &id, &phone).await
}

/// Cria uma enquete (spec 52, R51).
#[tauri::command]
pub async fn wa_poll_create(
    app: AppHandle,
    id: String,
    chat: String,
    question: String,
    options: Vec<String>,
    multi: bool,
) -> CmdResult<papeo_whatsapp::Msg> {
    crate::whatsapp::poll_create(&app, &id, &chat, &question, &options, multi).await
}

/// Meu perfil (R53).
#[tauri::command]
pub async fn wa_profile(app: AppHandle, id: String) -> CmdResult<crate::whatsapp::ProfileView> {
    crate::whatsapp::profile(&app, &id).await
}

/// Muda o nome, o recado ou tira a foto do perfil (R53).
#[tauri::command]
pub async fn wa_profile_set(
    app: AppHandle,
    id: String,
    change: crate::whatsapp::ProfileChange,
) -> CmdResult<()> {
    crate::whatsapp::profile_set(&app, &id, change).await
}

/// Troca a foto do perfil ou do grupo (R53, R55): corpo cru com o
/// cabeçalho (conta, grupo) e o JPEG.
#[tauri::command]
pub async fn wa_photo_bytes(app: AppHandle, request: tauri::ipc::Request<'_>) -> CmdResult<()> {
    let tauri::ipc::InvokeBody::Raw(body) = request.body() else {
        return Err(tr("Arquivo não encontrado.").into());
    };
    crate::whatsapp::photo_bytes(&app, body).await
}

/// Muda os dados ou as temporárias da conversa (R55).
#[tauri::command]
pub async fn wa_chat_set(
    app: AppHandle,
    id: String,
    chat: String,
    change: crate::whatsapp::ChatChange,
) -> CmdResult<()> {
    crate::whatsapp::chat_set(&app, &id, &chat, change).await
}

/// Cria um grupo (R54).
#[tauri::command]
pub async fn wa_group_create(
    app: AppHandle,
    id: String,
    name: String,
    members: Vec<String>,
) -> CmdResult<crate::whatsapp::GroupCreatedView> {
    crate::whatsapp::group_create(&app, &id, &name, &members).await
}

/// Adiciona, remove, promove, rebaixa, aprova ou recusa participantes
/// (R56, R58).
#[tauri::command]
pub async fn wa_group_members(
    app: AppHandle,
    id: String,
    chat: String,
    action: crate::whatsapp::MemberAction,
    members: Vec<String>,
) -> CmdResult<Vec<crate::whatsapp::MemberFailureView>> {
    crate::whatsapp::group_members(&app, &id, &chat, action, &members).await
}

/// Link de convite do grupo (R57).
#[tauri::command]
pub async fn wa_group_invite(
    app: AppHandle,
    id: String,
    chat: String,
    reset: bool,
) -> CmdResult<String> {
    crate::whatsapp::group_invite(&app, &id, &chat, reset).await
}

/// Pedidos para entrar no grupo (R58).
#[tauri::command]
pub async fn wa_group_requests(
    app: AppHandle,
    id: String,
    chat: String,
) -> CmdResult<Vec<crate::whatsapp::RequestView>> {
    crate::whatsapp::group_requests(&app, &id, &chat).await
}

/// Prévia do grupo pelo link ou entrar nele (R57).
#[tauri::command]
pub async fn wa_group_join(
    app: AppHandle,
    id: String,
    link: String,
    confirm: bool,
) -> CmdResult<crate::whatsapp::JoinView> {
    crate::whatsapp::group_join(&app, &id, &link, confirm).await
}

/// "Trancadas" (R28): situação.
#[tauri::command]
pub async fn wa_locked(app: AppHandle, id: String) -> CmdResult<crate::whatsapp::LockedInfo> {
    crate::whatsapp::locked_info(&app, &id)
}

/// Abre (com o PIN ou o sistema) ou fecha "Trancadas" (R28).
#[tauri::command]
pub async fn wa_locked_open(
    app: AppHandle,
    id: String,
    open: bool,
    pin: Option<String>,
) -> CmdResult<()> {
    crate::whatsapp::locked_open_set(&app, &id, open, pin).await
}

#[tauri::command]
pub async fn wa_avatar(app: AppHandle, id: String, chat: String) -> CmdResult<Option<String>> {
    crate::whatsapp::avatar(&app, &id, &chat).await
}

/// Status dos contatos e os meus (R60, R62).
#[tauri::command]
pub async fn wa_statuses(app: AppHandle, id: String) -> CmdResult<crate::whatsapp::StatusFeedView> {
    crate::whatsapp::statuses(&app, &id)
}

/// Vi um status (R60): avisa quem postou.
#[tauri::command]
pub async fn wa_status_seen(
    app: AppHandle,
    id: String,
    author: String,
    status: String,
) -> CmdResult<()> {
    crate::whatsapp::status_seen(&app, &id, &author, &status).await
}

/// Foto ou vídeo de um status como `data:` (R60).
#[tauri::command]
pub async fn wa_status_media(app: AppHandle, id: String, status: String) -> CmdResult<String> {
    crate::whatsapp::status_media(&app, &id, &status).await
}

/// Para quem vai o próximo status (R61).
#[tauri::command]
pub async fn wa_status_audience(
    app: AppHandle,
    id: String,
) -> CmdResult<crate::whatsapp::AudienceView> {
    crate::whatsapp::status_audience(&app, &id).await
}

/// Publica um status (R61). Corpo cru: cabeçalho, miniatura e mídia.
#[tauri::command]
pub async fn wa_status_post(
    app: AppHandle,
    request: tauri::ipc::Request<'_>,
) -> CmdResult<crate::whatsapp::StatusItemView> {
    let tauri::ipc::InvokeBody::Raw(body) = request.body() else {
        return Err(tr("Arquivo não encontrado.").into());
    };
    crate::whatsapp::status_post(&app, body).await
}

/// Apaga um status meu publicado pelo Papeo (R62).
#[tauri::command]
pub async fn wa_status_delete(app: AppHandle, id: String, status: String) -> CmdResult<()> {
    crate::whatsapp::status_delete(&app, &id, &status).await
}

/// Canais que sigo (R63).
#[tauri::command]
pub async fn wa_channels(
    app: AppHandle,
    id: String,
) -> CmdResult<Vec<crate::whatsapp::ChannelView>> {
    crate::whatsapp::channels(&app, &id).await
}

/// Publicações do canal (R63).
#[tauri::command]
pub async fn wa_channel_messages(
    app: AppHandle,
    id: String,
    channel: String,
    before: Option<u64>,
) -> CmdResult<Vec<crate::whatsapp::ChannelPostView>> {
    crate::whatsapp::channel_messages(&app, &id, &channel, before).await
}

/// Canal aberto (`on`) ou fechado na tela (R63).
#[tauri::command]
pub async fn wa_channel_watch(
    app: AppHandle,
    id: String,
    channel: String,
    on: bool,
) -> CmdResult<()> {
    crate::whatsapp::channel_watch(&app, &id, channel, on)
}

/// Reagir, votar, seguir, deixar de seguir ou silenciar (R64, R65).
#[tauri::command]
pub async fn wa_channel_act(
    app: AppHandle,
    id: String,
    channel: String,
    action: crate::whatsapp::ChannelAction,
) -> CmdResult<()> {
    crate::whatsapp::channel_act(&app, &id, &channel, action).await
}

/// Prévia do canal pelo link (R65).
#[tauri::command]
pub async fn wa_channel_preview(
    app: AppHandle,
    id: String,
    link: String,
) -> CmdResult<crate::whatsapp::ChannelPreviewView> {
    crate::whatsapp::channel_preview(&app, &id, &link).await
}

/// Foto ou vídeo de uma publicação de canal como `data:` (R63).
#[tauri::command]
pub async fn wa_channel_media(
    app: AppHandle,
    id: String,
    channel: String,
    server_id: u64,
) -> CmdResult<String> {
    crate::whatsapp::channel_media(&app, &id, &channel, server_id).await
}

/// Foto do canal como `data:`, ou nada (R63).
#[tauri::command]
pub async fn wa_channel_picture(
    app: AppHandle,
    id: String,
    channel: String,
) -> CmdResult<Option<String>> {
    crate::whatsapp::channel_picture(&app, &id, &channel).await
}

/// Comunidades de que participo (R66).
#[tauri::command]
pub async fn wa_communities(
    app: AppHandle,
    id: String,
) -> CmdResult<Vec<crate::whatsapp::CommunityView>> {
    crate::whatsapp::communities(&app, &id).await
}

/// Grupos de uma comunidade (R66).
#[tauri::command]
pub async fn wa_community_groups(
    app: AppHandle,
    id: String,
    community: String,
) -> CmdResult<Vec<crate::whatsapp::CommunityGroupView>> {
    crate::whatsapp::community_groups(&app, &id, &community).await
}

/// Entra num grupo da comunidade (R66).
#[tauri::command]
pub async fn wa_community_join(
    app: AppHandle,
    id: String,
    community: String,
    group: String,
) -> CmdResult<Option<String>> {
    crate::whatsapp::community_join(&app, &id, &community, &group).await
}

/// Chamadas tocando nas contas do leitor e a em curso (spec 53).
#[tauri::command]
pub async fn wa_calls(app: AppHandle) -> CmdResult<crate::whatsapp::CallsView> {
    Ok(crate::whatsapp::calls(&app))
}

/// Atende com voz; o som da outra pessoa vai por `speaker` (spec 53).
#[tauri::command]
pub async fn wa_call_accept(
    app: AppHandle,
    webview: tauri::Webview,
    id: String,
    call: String,
    speaker: tauri::ipc::Channel,
) -> CmdResult<crate::whatsapp::LiveView> {
    crate::whatsapp::call_accept(&app, &webview, &id, &call, speaker).await
}

/// Liga com voz para uma conversa individual (spec 53).
#[tauri::command]
pub async fn wa_call_start(
    app: AppHandle,
    webview: tauri::Webview,
    id: String,
    chat: String,
    speaker: tauri::ipc::Channel,
) -> CmdResult<crate::whatsapp::LiveView> {
    crate::whatsapp::call_start(&app, &webview, &id, &chat, speaker).await
}

/// Recusa uma chamada que está tocando (spec 53, R5).
#[tauri::command]
pub async fn wa_call_reject(app: AppHandle, id: String, call: String) -> CmdResult<()> {
    crate::whatsapp::call_reject(&app, &id, &call).await
}

/// Desliga a chamada em curso (spec 53).
#[tauri::command]
pub async fn wa_call_end(app: AppHandle) -> CmdResult<()> {
    crate::whatsapp::call_end(&app).await
}

/// Microfone da chamada em curso mudo ou ligado (spec 53).
#[tauri::command]
pub async fn wa_call_mute(app: AppHandle, muted: bool) -> CmdResult<()> {
    crate::whatsapp::call_mute(&app, muted).await
}

/// Blocos do microfone da chamada em curso (corpo cru, spec 53). `async`:
/// fora da thread principal (chega a cada 60 ms).
#[tauri::command]
pub async fn wa_call_mic(
    app: AppHandle,
    webview: tauri::Webview,
    request: tauri::ipc::Request<'_>,
) -> CmdResult<()> {
    let tauri::ipc::InvokeBody::Raw(body) = request.body() else {
        return Err(tr("Áudio inválido.").into());
    };
    crate::whatsapp::call_mic(&app, &webview, body)
}
