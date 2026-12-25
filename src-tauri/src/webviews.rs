//! Criação, posicionamento e ciclo de vida das webviews dos serviços.

use crate::state::{
    publish, AppState, Area, DownloadState, Health, Snapshot, Split, SplitDir, SplitSide,
    MAIN_WINDOW, UI_WEBVIEW,
};
use papeo_core::i18n::tr;
use papeo_core::{MediaPolicy, Service};
use std::time::Instant;
use tauri::webview::{
    NewWindowResponse, PageLoadEvent, PermissionKind, PermissionResponse, WebviewBuilder,
};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Webview, WebviewUrl};
use tauri_plugin_opener::OpenerExt;

const SERVICE_SCRIPT: &str = include_str!("notification_shim.js");
const VOICE_ENHANCE: &str = include_str!("voice_enhance.js");
const RNNOISE_WASM: &[u8] = include_bytes!("../vendor/rnnoise/rnnoise.wasm");

/// Limpeza das mensagens de voz (só no WhatsApp), com o RNNoise embutido.
fn voice_enhance_script() -> &'static str {
    use base64::Engine;
    static SCRIPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SCRIPT.get_or_init(|| {
        let wasm = base64::engine::general_purpose::STANDARD.encode(RNNOISE_WASM);
        VOICE_ENHANCE.replace("__PAPEO_RNNOISE_WASM__", &wasm)
    })
}

/// WKWebView (macOS) e WebKitGTK (Linux) não trazem o token "Safari" no
/// user-agent padrão, e o WhatsApp Web recusa o navegador sem ele.
#[cfg(not(windows))]
pub(crate) const SAFARI_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.6 Safari/605.1.15";

/// Decide pedidos de permissão do site conforme a política do serviço.
/// Microfone e câmera só valem para o próprio site do serviço: uma página de
/// outro domínio aberta dentro dele recebe "negado".
fn permission_for(webview: &Webview, kind: PermissionKind) -> PermissionResponse {
    match kind {
        PermissionKind::Microphone | PermissionKind::Camera => {
            let page = webview.url().map(|u| u.to_string()).unwrap_or_default();
            let state = webview.state::<AppState>();
            let policy = state
                .lock()
                .service(webview.label())
                .ok()
                .filter(|s| papeo_core::same_site(&s.url, &page))
                .map(|s| s.media_policy())
                .unwrap_or(MediaPolicy::Block);
            match policy {
                MediaPolicy::Allow => PermissionResponse::Allow,
                MediaPolicy::Block => PermissionResponse::Deny,
                MediaPolicy::Ask => PermissionResponse::Default,
            }
        }
        // As notificações passam pelo shim (com "não perturbe"); a notificação
        // própria da webview furaria essas regras.
        PermissionKind::Notifications => PermissionResponse::Deny,
        _ => PermissionResponse::Default,
    }
}

/// Modo da gravação de mensagens de voz lido por `notification_shim.js`.
fn voice_script(mode: papeo_core::VoiceCapture) -> &'static str {
    match mode {
        papeo_core::VoiceCapture::Instant => "window.__papeoVoice = 'instant';",
        papeo_core::VoiceCapture::Enhanced => "window.__papeoVoice = 'enhanced';",
        papeo_core::VoiceCapture::Clean => "window.__papeoVoice = 'clean';",
    }
}

/// A limpeza do Papeo (com o RNNoise, ~150 KB) só entra no WhatsApp e só com
/// esse modo escolhido; o script não roda duas vezes na mesma página.
fn wants_enhance(kind: papeo_core::ServiceKind, mode: papeo_core::VoiceCapture) -> bool {
    kind == papeo_core::ServiceKind::Whatsapp && mode == papeo_core::VoiceCapture::Enhanced
}

/// Aplica o modo de gravação nos serviços já abertos (os novos recebem na criação).
pub fn set_voice_capture(app: &AppHandle, mode: papeo_core::VoiceCapture) {
    let services: Vec<(String, papeo_core::ServiceKind)> = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        inner
            .config
            .services
            .iter()
            .map(|s| (s.id.clone(), s.kind))
            .collect()
    };
    for (id, kind) in services {
        if let Some(webview) = app.get_webview(&id) {
            let _ = webview.eval(voice_script(mode));
            if wants_enhance(kind, mode) {
                let _ = webview.eval(voice_enhance_script());
            }
        }
    }
}

/// Abre no navegador padrão (no autoteste, só anota).
pub fn open_external(app: &AppHandle, url: &str) {
    #[cfg(feature = "selftest")]
    {
        let _ = app;
        crate::selftest::opened(url);
    }
    #[cfg(not(feature = "selftest"))]
    {
        let _ = app.opener().open_url(url, None::<&str>);
    }
}

/// Link de fora das janelas do app (contas, leitor de PDF): navegador
/// padrão ou, se escolhido, a prévia do Papeo (só páginas web); `mailto` no
/// programa padrão; outros esquemas são ignorados.
pub fn open_link(app: &AppHandle, url: tauri::Url) {
    let preview = matches!(url.scheme(), "http" | "https")
        && app.state::<AppState>().lock().config.settings.open_links
            == papeo_core::LinkTarget::Preview;
    if preview {
        // Fora da thread principal: criar a janela espera por ela.
        let app = app.clone();
        tauri::async_runtime::spawn(async move { crate::preview::open(&app, url) });
    } else if matches!(url.scheme(), "http" | "https" | "mailto") {
        open_external(app, url.as_str());
    }
}

/// Teto das não lidas vindas do site (título ou página).
pub const UNREAD_MAX: u32 = 999_999;

pub fn create_service_webview(
    app: &AppHandle,
    service: &Service,
    area: Area,
) -> Result<Webview, String> {
    #[cfg(windows)]
    let _opening = crate::profiles::reserve(Some(service))?;
    build_service_webview(app, service, area)
}

fn build_service_webview(
    app: &AppHandle,
    service: &Service,
    area: Area,
) -> Result<Webview, String> {
    let window = app
        .get_window(MAIN_WINDOW)
        .ok_or(tr("Janela principal indisponível."))?;
    let url: tauri::Url = service
        .url
        .parse()
        .map_err(|_| tr("URL inválida.").to_owned())?;
    let state = app.state::<AppState>();
    let voice = state.lock().config.settings.voice_capture;
    let kind = service.kind;

    #[cfg(windows)]
    let named = service.webview_profile;
    #[cfg(not(windows))]
    let named = false;
    #[cfg(windows)]
    if named && !crate::profiles::supported() {
        return Err(crate::profiles::unavailable());
    }
    let initial = if named {
        tauri::Url::parse("about:blank").expect("about:blank")
    } else {
        url.clone()
    };
    let health = Health::new();
    let page_loaded = health.page_loaded.clone();
    let mut builder = WebviewBuilder::new(&service.id, WebviewUrl::External(initial))
        .initialization_script(voice_script(voice))
        .initialization_script(SERVICE_SCRIPT)
        // O script de inicialização guarda o modo de quando a webview nasceu;
        // a cada página carregada (o site ou o Papeo recarregam), vale o atual.
        // A limpeza escolhida depois da criação também entra a cada página.
        .on_page_load(move |webview, payload| {
            if payload.event() == PageLoadEvent::Finished {
                if matches!(payload.url().scheme(), "http" | "https") {
                    page_loaded.store(true, std::sync::atomic::Ordering::Release);
                }
                let mode = webview
                    .state::<AppState>()
                    .lock()
                    .config
                    .settings
                    .voice_capture;
                let _ = webview.eval(voice_script(mode));
                if wants_enhance(kind, mode) {
                    let _ = webview.eval(voice_enhance_script());
                }
            }
        })
        // Sem isto o Tauri captura arquivos soltos na janela e o site
        // (WhatsApp, Telegram) nunca recebe o arrastar e soltar.
        .disable_drag_drop_handler()
        .on_document_title_changed(|webview, title| {
            let app = webview.app_handle().clone();
            let count = papeo_core::parse_unread(&title).min(UNREAD_MAX);
            let changed = {
                let state = app.state::<AppState>();
                let mut inner = state.lock();
                let id = webview.label();
                !inner.page_unread.contains(id)
                    && inner.unread.insert(id.to_owned(), count) != Some(count)
            };
            if changed {
                publish(&app);
            }
        })
        .on_permission_request(|webview, kind| permission_for(&webview, kind))
        .on_download(|webview, event| crate::downloads::handle(&webview, event))
        // Página remota não abre arquivos do computador (`file:`). Os
        // esquemas de outros programas (reunião, telefone) seguem com o
        // aviso do próprio WebView.
        .on_navigation(|url| url.scheme() != "file")
        .on_new_window({
            let app = app.clone();
            move |url, _features| {
                open_link(&app, url);
                NewWindowResponse::Deny
            }
        });

    if !named {
        builder = builder.data_directory(state.sessions_dir.join(&service.session));
    }
    #[cfg(target_os = "macos")]
    {
        builder = builder.profile_identifier(service.session_bytes());
    }
    #[cfg(windows)]
    if named {
        builder = builder.profile_identifier(service.session_bytes());
        #[cfg(feature = "selftest")]
        {
            builder = builder.data_directory(crate::selftest::base_dir().join("ui"));
        }
    }

    if wants_enhance(kind, voice) {
        builder = builder.initialization_script(voice_enhance_script());
    }

    match &service.user_agent {
        Some(ua) => builder = builder.user_agent(ua),
        #[cfg(not(windows))]
        None => builder = builder.user_agent(SAFARI_UA),
        #[cfg(windows)]
        None => {}
    }

    let webview = match window.add_child(
        builder,
        LogicalPosition::new(area.x, area.y),
        LogicalSize::new(area.width, area.height),
    ) {
        Ok(webview) => webview,
        // Outra thread criou a mesma conta ao mesmo tempo (ex.: clique
        // durante a abertura escalonada): usa a dela.
        Err(err) => {
            // Um perfil ainda em fechamento pode continuar registrado.
            // Não reutilizar uma página que falhou na verificação.
            if named {
                return Err(err.to_string());
            }
            let webview = app
                .get_webview(&service.id)
                .ok_or_else(|| err.to_string())?;
            crate::detach::adopt(app, &webview);
            return Ok(webview);
        }
    };
    #[cfg(windows)]
    if named {
        if let Err(error) = crate::profiles::verify(&webview, &service.session)
            .and_then(|()| webview.navigate(url).map_err(|e| e.to_string()))
        {
            let _ = webview.close();
            return Err(error);
        }
    }
    #[cfg(target_os = "macos")]
    crate::webcrypto::attach(&webview);
    if (service.zoom - 1.0).abs() > f64::EPSILON {
        let _ = webview.set_zoom(service.zoom);
    }
    // Lembra que o serviço está carregado, para reabri-lo ao iniciar o app.
    let _ = state.update(|inner| {
        inner.sleeping_mail.remove(&service.id);
        inner.health.insert(service.id.clone(), health);
        if !inner.config.open.contains(&service.id) {
            inner.config.open.push(service.id.clone());
        }
        Ok(())
    });
    // Conta em janela separada (spec 32): a webview nova vai para lá.
    crate::detach::adopt(app, &webview);
    Ok(webview)
}

/// Só na thread de restauração. A interação direta não entra na fila.
pub fn wait_for_restore(app: &AppHandle, previous: &str) {
    crate::resources::wait_for_slot(|| {
        app.state::<AppState>()
            .lock()
            .health
            .get(previous)
            .is_none_or(|h| h.page_loaded.load(std::sync::atomic::Ordering::Acquire))
    });
}

/// Restaura primeiro as contas fixas e depois as permitidas pelo perfil.
pub fn restore_open(app: &AppHandle) {
    let ids = crate::economy::restore_ids(&app.state::<AppState>().lock());
    let Some((first, rest)) = ids.split_first() else {
        return;
    };
    restore_one(app, first);
    apply_layout(app);
    if rest.is_empty() {
        return;
    }
    let app = app.clone();
    let mut previous = first.clone();
    let rest = rest.to_vec();
    std::thread::spawn(move || {
        for id in rest {
            wait_for_restore(&app, &previous);
            if restore_one(&app, &id) {
                previous = id;
                apply_layout(&app);
                publish(&app);
            }
        }
    });
}

/// Cria a webview de uma conta a reabrir, se ainda fizer sentido.
fn restore_one(app: &AppHandle, id: &str) -> bool {
    let restore = crate::economy::restore_ids(&app.state::<AppState>().lock());
    restore.iter().any(|item| item == id) && load_hidden(app, id)
}

/// Carrega a conta escondida (fora de vista), se ainda não está aberta.
pub fn load_hidden(app: &AppHandle, id: &str) -> bool {
    load_hidden_if(app, id, |_, _| true).is_some()
}

/// A operação que pediu a abertura pode exigir que a sessão e o modo
/// continuem os mesmos. Retorna o instante para desfazer só esta preparação.
pub(crate) fn load_hidden_if(
    app: &AppHandle,
    id: &str,
    allowed: impl FnOnce(&crate::state::Inner, &Service) -> bool,
) -> Option<Instant> {
    let state = app.state::<AppState>();
    let (service, area) = {
        let inner = state.lock();
        // Já aberta pelo usuário enquanto esperava.
        if app.get_webview(id).is_some() {
            return None;
        }
        let service = inner.service(id).ok()?.clone();
        if !allowed(&inner, &service) {
            return None;
        }
        (service, inner.area)
    };
    // Nasce fora de vista (o layout decide se aparece): não cobre a tela atual.
    let offscreen = Area {
        x: -(area.width + 100.0),
        ..area
    };
    // Sem o lock: add_child espera a thread principal.
    create_service_webview(app, &service, offscreen).ok()?;
    let mut inner = state.lock();
    // Removida, com os dados apagados ou trocada por um backup durante a
    // criação: desfaz.
    if inner.service(&service.id).map(|s| &s.session) != Ok(&service.session) {
        inner.config.open.retain(|o| o != &service.id);
        drop(inner);
        if let Some(webview) = app.get_webview(&service.id) {
            let _ = webview.close();
        }
        return None;
    }
    // Conta como usado agora, para a hibernação automática esperar.
    let started = Instant::now();
    inner.last_used.insert(service.id, started);
    Some(started)
}

/// Desfaz apenas páginas abertas por uma tentativa que não se completou.
/// Um clique, outra sessão ou um download em andamento têm precedência.
pub(crate) fn discard_prepared(
    app: &AppHandle,
    owner: &papeo_core::communication::Scope,
    at: Instant,
) {
    let state = app.state::<AppState>();
    let id = &owner.id;
    let staged = {
        let mut inner = state.lock();
        if inner.last_used.get(id) != Some(&at)
            || inner.on_screen(id)
            || inner.detached.contains(id)
            || inner.reader(id)
            || !inner
                .service(id)
                .is_ok_and(|s| *owner == papeo_core::communication::Scope::of(s))
            || inner
                .downloads
                .iter()
                .any(|d| d.service_id == *id && d.state == DownloadState::Downloading)
        {
            return;
        }
        let Some(view) = app.get_webview(id) else {
            return;
        };
        if view.close().is_err() {
            return;
        }
        mark_closed(&state, &mut inner, id)
    };
    if let Some(staged) = staged {
        let _ = state.write(staged);
    }
}

/// Recarrega o site do serviço (zera a memória acumulada pela página).
pub fn reload(app: &AppHandle, id: &str) -> Result<bool, String> {
    let Some(webview) = app.get_webview(id) else {
        return Ok(false);
    };
    {
        let state = app.state::<AppState>();
        let mut inner = state.lock();
        if let Some(health) = inner.health.get_mut(id) {
            *health = Health::new();
        }
        // A página volta a informar o contador (ou o título, se não informar).
        inner.page_unread.remove(id);
    }
    webview.reload().map_err(|e| e.to_string())?;
    Ok(true)
}

/// Reabre a conta do zero: fecha a webview e cria outra, como ao reabrir o
/// app. Recarregar a página mantém o processo do site e o estado da conta, e
/// depois de horas parado o WhatsApp Web pode carregar a página mas ficar
/// preso na tela de carregamento, sem nunca conectar.
/// Com download em curso, só recarrega a página (fechar o interromperia).
pub fn restart(app: &AppHandle, id: &str) -> Result<bool, String> {
    restart_inner(app, id, Restart::Manual)
}

pub enum Restart {
    Manual,
    Resume(Instant),
    Memory { bytes: u64, away: bool },
}

/// A retomada também alcança janelas separadas. Fecha fora do lock,
/// como o comando manual, para não concorrer com o reparent da janela.
pub fn restart_inner(app: &AppHandle, id: &str, reason: Restart) -> Result<bool, String> {
    let state = app.state::<AppState>();
    let (service, area, shown, focus) = {
        let mut inner = state.lock();
        let Some(old) = app.get_webview(id) else {
            return Ok(false);
        };
        match reason {
            Restart::Resume(started)
                if crate::economy::busy(&inner, id)
                    || inner.last_used.get(id).is_some_and(|t| *t > started) =>
            {
                return Ok(false)
            }
            Restart::Memory { bytes, away } if !crate::reload_due(&inner, id, bytes, away) => {
                return Ok(false)
            }
            _ => {}
        }
        let downloading = inner
            .downloads
            .iter()
            .any(|d| d.service_id == id && d.state == DownloadState::Downloading);
        if downloading {
            drop(inner);
            return reload(app, id);
        }
        let service = inner.service(id)?.clone();
        if matches!(reason, Restart::Memory { .. }) {
            // Fora da thread principal, close só enfileira e retira o label
            // do registro Tauri. A ativação seguinte já verá o site fechado.
            old.close().map_err(|e| e.to_string())?;
        }
        // Na janela principal (a separada recebe a webview pelo `adopt`).
        let shown = inner.shown_in_main(id) && !inner.overlay && !inner.locked;
        // A página nova volta a informar o contador (ou o título).
        inner.page_unread.remove(id);
        inner.last_reload.insert(id.to_owned(), Instant::now());
        // Foco só com a janela em foco: escondida (bandeja), nada aparece.
        let focus = shown && inner.window_focused && inner.active.as_deref() == Some(id);
        (
            service,
            inner.pane_area(id).unwrap_or(inner.area),
            shown,
            focus,
        )
    };
    if !matches!(reason, Restart::Memory { .. }) {
        if let Some(old) = app.get_webview(id) {
            old.close().map_err(|e| e.to_string())?;
        }
    }
    // Escondida, nasce fora de vista (o layout decide se aparece).
    let area = if shown {
        area
    } else {
        Area {
            x: -(area.width + 100.0),
            ..area
        }
    };
    // Sem o lock: add_child espera a thread principal.
    let webview = create_service_webview(app, &service, area)?;
    // Removida, com os dados apagados ou trocada por um backup durante a
    // criação: desfaz.
    let changed = state.lock().service(id).map(|s| &s.session) != Ok(&service.session);
    if changed {
        hibernate(app, id);
        return Ok(false);
    }
    apply_layout(app);
    if focus {
        let _ = webview.set_focus();
    }
    Ok(true)
}

/// Posiciona e exibe o serviço ativo (e a outra metade da tela dividida);
/// os demais carregados ficam ocultos.
pub fn apply_layout(app: &AppHandle) {
    let state = app.state::<AppState>();
    let (ids, overlay, docs_area) = {
        let inner = state.lock();
        // Contas no leitor de e-mail: o site (se carregado para os avisos)
        // fica escondido; a tela é do Papeo.
        // Contas em janela separada ficam com a janela delas (spec 32).
        let ids: Vec<(String, bool, Option<Area>)> = inner
            .config
            .services
            .iter()
            // (no leitor, o site carregado para os avisos continua aqui, escondido).
            .filter(|s| !inner.detached.contains(&s.id) || inner.reader(&s.id))
            .map(|s| (s.id.clone(), inner.reader(&s.id), inner.pane_area(&s.id)))
            .collect();
        // Bloqueado: nenhuma conversa aparece.
        let overlay = inner.overlay || inner.locked;
        // Tela Documentos (camada própria): só sem conta aberta.
        let docs_area = (!overlay && inner.active.is_none()).then_some(inner.area);
        (ids, overlay, docs_area)
    };
    let hidden = app
        .get_window(MAIN_WINDOW)
        .is_some_and(|w| crate::memory::hidden(&w));
    for (id, reader, pane) in ids {
        let Some(webview) = app.get_webview(&id) else {
            continue;
        };
        if let Some(area) = pane.filter(|_| !overlay && !reader) {
            let _ = webview.set_position(LogicalPosition::new(area.x, area.y));
            let _ = webview.set_size(LogicalSize::new(area.width, area.height));
            let _ = webview.show();
            crate::memory::background(&webview, hidden);
        } else {
            let _ = webview.hide();
            crate::memory::background(&webview, true);
        }
    }
    crate::detach::sync_lock(app);
    crate::sheets::sync_lock(app);
    crate::compose_window::sync_lock(app);
    crate::mail_view::sync_lock(app);
    crate::pdf::sync_lock(app);
    crate::writer::sync_lock(app);
    crate::docs::sync_view(app, docs_area);
}

/// A criação e o layout podem ter cedido a vez a outro clique ou modal.
/// Só o painel ainda visível pode receber o teclado e nunca sob o PIN.
pub(crate) fn focus_active(app: &AppHandle) {
    let target = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        if inner.overlay {
            return;
        }
        inner
            .active
            .clone()
            .filter(|id| !inner.locked && !inner.reader(id))
    };
    if let Some(webview) = target.and_then(|id| app.get_webview(&id)) {
        let _ = webview.set_focus();
    } else if let Some(ui) = app.get_webview(UI_WEBVIEW) {
        let _ = ui.set_focus();
    }
}

/// Mostra um serviço (criando a webview se estiver hibernado) ou o Início.
pub fn activate(app: &AppHandle, id: Option<String>) -> Result<Snapshot, String> {
    // Conta em janela separada: a janela dela vem para a frente (spec 32).
    if let Some(id) = id.as_deref() {
        let (detached, locked) = {
            let state = app.state::<AppState>();
            let inner = state.lock();
            (inner.detached.contains(id), inner.locked)
        };
        if detached {
            // Bloqueado, a janela separada está escondida: trazê-la (`show`)
            // mostraria a conta por cima da tela de bloqueio.
            if !locked {
                crate::detach::focus(app, id);
            }
            return Ok(publish(app));
        }
    }
    let state = app.state::<AppState>();
    #[cfg(windows)]
    let _opening;
    let (to_create, area, rollback) = {
        let mut inner = state.lock();
        let service = match &id {
            Some(id) => Some(inner.service(id)?.clone()),
            None => None,
        };
        #[cfg(windows)]
        {
            let site = service.as_ref().filter(|s| !inner.reader(&s.id));
            _opening = crate::profiles::reserve(site)?;
            if site.is_some_and(|s| {
                s.webview_profile
                    && !inner.health.contains_key(&s.id)
                    && app.get_webview(&s.id).is_some()
            }) {
                return Err(crate::profiles::unavailable());
            }
        }
        let now = Instant::now();
        let prev = inner.active.take();
        let rollback = (prev.clone(), inner.split.clone(), inner.overlay, now);
        // Tela dividida: conta fora da divisão troca o painel em foco; uma
        // dos painéis só muda o foco; o Início fecha a divisão.
        match (&id, inner.split.as_mut()) {
            (Some(new), Some(split)) if !split.has(new) => {
                let at = prev.as_deref().and_then(|p| split.index(p)).unwrap_or(0);
                split.panes[at] = new.clone();
            }
            (None, Some(_)) => inner.split = None,
            _ => {}
        }
        if let Some(prev) = prev {
            inner.last_used.insert(prev, now);
        }
        if let Some(id) = &id {
            inner.last_used.insert(id.clone(), now);
            if let Some(health) = inner.health.get_mut(id) {
                health.grace();
            }
        }
        inner.active = id.clone();
        inner.overlay = false;
        let to_create = service
            .filter(|s| app.get_webview(&s.id).is_none())
            .filter(|s| !inner.reader(&s.id));
        let area = id
            .as_deref()
            .and_then(|id| inner.pane_area(id))
            .unwrap_or(inner.area);
        (to_create, area, rollback)
    };
    // Sem o lock: add_child espera a thread principal, que também usa o estado.
    if let Some(service) = to_create {
        if let Err(error) = build_service_webview(app, &service, area) {
            // A seleção muda antes de add_child. Não deixar o site anterior
            // visível sob o nome da conta que falhou nem desfazer outro clique.
            let (previous, split, overlay, started) = rollback;
            {
                let mut inner = state.lock();
                if inner.active == id && inner.last_used.get(&service.id) == Some(&started) {
                    let valid = |other: &String| {
                        other != &service.id
                            && inner.service(other).is_ok()
                            && !inner.detached.contains(other)
                    };
                    let restored = previous.filter(&valid);
                    let prior = split.filter(|s| {
                        s.panes.iter().all(valid) && restored.as_deref().is_some_and(|v| s.has(v))
                    });
                    inner.split = prior;
                    inner.active = restored;
                    inner.overlay |= overlay;
                }
            }
            apply_layout(app);
            publish(app);
            return Err(error);
        }
    }
    apply_layout(app);
    focus_active(app);
    Ok(publish(app))
}

/// Tela dividida (specs 30 e 44): põe `id` no lado pedido (ou no painel
/// `pane`) e a deixa em foco. As regras ficam em `Inner::split_place`.
pub fn split_place(
    app: &AppHandle,
    id: &str,
    side: SplitSide,
    ratios: Option<Vec<f64>>,
    pane: Option<usize>,
) -> Result<Snapshot, String> {
    app.state::<AppState>()
        .lock()
        .split_place(id, side, ratios.as_deref(), pane)?;
    activate(app, Some(id.to_owned()))
}

/// Compatibilidade (spec 30): `id` à esquerda ou à direita, lado a lado.
pub fn split_open(
    app: &AppHandle,
    id: &str,
    ratio: f64,
    left_side: bool,
) -> Result<Snapshot, String> {
    let side = if left_side {
        SplitSide::Left
    } else {
        SplitSide::Right
    };
    split_place(app, id, side, Some(vec![ratio]), None)
}

/// Volta a uma conta só (a em foco).
pub fn split_close(app: &AppHandle) -> Snapshot {
    app.state::<AppState>().lock().split = None;
    apply_layout(app);
    publish(app)
}

/// Troca a orientação sem recarregar as contas (spec 44, R4).
pub fn split_dir(app: &AppHandle, dir: SplitDir, ratios: Option<Vec<f64>>) -> Snapshot {
    if let Some(split) = app.state::<AppState>().lock().split.as_mut() {
        let n = split.panes.len();
        split.dir = dir;
        split.ratios = Split::fit_ratios(ratios.as_deref().unwrap_or(&split.ratios), n);
    }
    apply_layout(app);
    publish(app)
}

/// Divisores arrastados: só reposiciona (sem publicar a cada quadro).
/// Proporções de outro número de painéis (estado velho) são ignoradas.
pub fn split_ratios(app: &AppHandle, ratios: &[f64]) {
    if let Some(split) = app.state::<AppState>().lock().split.as_mut() {
        if ratios.len() + 1 == split.panes.len() {
            split.ratios = Split::fit_ratios(ratios, split.panes.len());
        }
    }
    apply_layout(app);
}

/// Compatibilidade (spec 30): só o primeiro divisor.
pub fn split_ratio(app: &AppHandle, ratio: f64) {
    if let Some(split) = app.state::<AppState>().lock().split.as_mut() {
        let mut ratios = split.ratios.clone();
        if let Some(first) = ratios.first_mut() {
            *first = ratio;
        }
        split.ratios = Split::fit_ratios(&ratios, split.panes.len());
    }
    apply_layout(app);
}

/// A página de um painel de trás ganhou foco (clique): vira a em foco.
pub fn split_focus(app: &AppHandle, id: &str) {
    let changed = {
        let state = app.state::<AppState>();
        let mut inner = state.lock();
        let switch =
            inner.split.as_ref().is_some_and(|s| s.has(id)) && inner.active.as_deref() != Some(id);
        if switch {
            if let Some(prev) = inner.active.replace(id.to_owned()) {
                inner.last_used.insert(prev, Instant::now());
            }
        }
        switch
    };
    if changed {
        publish(app);
    }
}

/// Mostra o serviço e procura uma conversa nele (busca do próprio site).
/// Se a página ainda não está pronta, a busca espera o primeiro sinal de vida
/// dela (`service_status`).
/// `exact`: o nome inteiro da conversa (mensagens recentes); senão, abre só
/// se a busca achar uma única conversa.
pub fn open_chat(app: &AppHandle, id: &str, query: &str, exact: bool) -> Result<Snapshot, String> {
    let query: String = query.chars().filter(|c| !c.is_control()).collect();
    let query = papeo_core::clip(&query, 100);
    let snap = activate(app, Some(id.to_owned()))?;
    if query.is_empty() {
        return Ok(snap);
    }
    // WhatsApp no leitor (spec 52): o aviso traz o JID da conversa; pelo
    // nome (tarefa "Responder depois"), a chave vem das recentes.
    let wa = app
        .state::<AppState>()
        .lock()
        .service(id)
        .is_ok_and(|s| s.wa_reader());
    if wa {
        let key = match query.strip_prefix(crate::whatsapp::OPEN_PREFIX) {
            Some(_) => Some(query.clone()),
            None => app
                .state::<AppState>()
                .lock()
                .recent_key(id, &query)
                .filter(|k| k.starts_with(crate::whatsapp::OPEN_PREFIX)),
        };
        let reader = app.state::<AppState>().lock().reader(id);
        if let Some(chat) = key
            .as_deref()
            .and_then(|k| k.strip_prefix(crate::whatsapp::OPEN_PREFIX))
            .filter(|_| reader)
        {
            crate::whatsapp::reveal(app, id, chat);
        }
        if key.is_some() || reader {
            return Ok(snap);
        }
    }
    // Leitor do Talk (spec 29): o aviso traz o token da conversa.
    let nextcloud = app
        .state::<AppState>()
        .lock()
        .service(id)
        .is_ok_and(|s| s.kind == papeo_core::ServiceKind::Nextcloud);
    // Pelo nome (tarefa "Responder depois", spec 43, R10): o token vem das
    // recentes, se só uma sala tem esse nome.
    let token = if nextcloud {
        match query.strip_prefix(crate::talk::OPEN_PREFIX) {
            Some(token) => Some(token.to_owned()),
            None => app
                .state::<AppState>()
                .lock()
                .recent_key(id, &query)
                .and_then(|k| k.strip_prefix(crate::talk::OPEN_PREFIX).map(str::to_owned)),
        }
    } else {
        None
    };
    if nextcloud && (token.is_some() || query.starts_with(crate::talk::OPEN_PREFIX)) {
        if let Some(token) = token.filter(|_| app.state::<AppState>().lock().reader(id)) {
            let _ = app.emit(
                crate::talk::REVEAL_EVENT,
                serde_json::json!({ "id": id, "token": token }),
            );
        }
        // Pelo site: só mostra a conta (o token não serve para a busca dele).
        return Ok(snap);
    }
    // Leitor de e-mail: a tela do Papeo procura (pelo assunto).
    if app.state::<AppState>().lock().reader(id) {
        // Aviso de e-mail novo: o UID abre a mensagem direto (spec 28), só
        // na geração (UIDVALIDITY) em que foi visto.
        let notice = crate::mail::notified_uid(id, &query);
        let _ = app.emit(
            "papeo://mail-reveal",
            serde_json::json!({
                "id": id,
                "query": query,
                "uid": notice.map(|n| n.uid),
                "validity": notice.and_then(|n| n.validity),
            }),
        );
        return Ok(snap);
    }
    let ready = {
        let state = app.state::<AppState>();
        let mut inner = state.lock();
        let ready = inner.health.get(id).is_some_and(|h| h.last_beat.is_some());
        if !ready {
            inner
                .pending_chat
                .insert(id.to_owned(), (query.clone(), exact));
        }
        ready
    };
    if ready {
        if let Some(webview) = app.get_webview(id) {
            run_open_chat(&webview, &query, exact);
        }
    }
    Ok(snap)
}

/// Pede ao script do serviço (`notification_shim.js`) para buscar a conversa.
/// O texto vai como JSON: não é interpretado como código.
pub fn run_open_chat(webview: &Webview, query: &str, exact: bool) {
    let Ok(arg) = serde_json::to_string(query) else {
        return;
    };
    let _ = webview.eval(format!(
        "window.__papeoOpenChat && window.__papeoOpenChat({arg}, {exact})"
    ));
}

/// Conta com o leitor de e-mail: mostra o site (`true`, carregando-o) ou
/// volta ao leitor (`false`, descarregando o site).
pub fn show_site(app: &AppHandle, id: &str, site: bool) -> Result<Snapshot, String> {
    // Trocar entre site e leitor numa janela separada: volta à principal.
    crate::detach::attach_quiet(app, id);
    let whatsapp_to_reader = {
        let state = app.state::<AppState>();
        let mut inner = state.lock();
        let service = inner.service(id)?;
        // Nextcloud ainda sem o Talk pela API: o leitor começa pelo
        // "Conectar ao Talk" (spec 29).
        let talk_setup =
            service.kind == papeo_core::ServiceKind::Nextcloud && service.talk.is_none();
        // WhatsApp pelo site passando ao leitor (spec 52, R7): fica gravado.
        let whatsapp = service.kind == papeo_core::ServiceKind::Whatsapp && !service.wa_reader();
        if site {
            inner.site_view.insert(id.to_owned());
            inner.mail_setup.remove(id);
            inner.refresh_mail_access();
        } else {
            inner.site_view.remove(id);
            if talk_setup {
                inner.mail_setup.insert(id.to_owned());
            }
        }
        whatsapp
    };
    if !site && whatsapp_to_reader {
        app.state::<AppState>().update(|inner| {
            inner.service_mut(id)?.whatsapp_reader = true;
            Ok(())
        })?;
        crate::whatsapp::sync(app);
    }
    if !site {
        // Conectada só para os arquivos (spec 51, P2): passar ao leitor
        // liga o Talk pela API com a mesma senha de app.
        let state = app.state::<AppState>();
        let files_only = state
            .lock()
            .service(id)
            .is_ok_and(|s| s.talk.as_ref().is_some_and(|t| t.site));
        if files_only {
            state.update(|inner| {
                if let Some(t) = inner.service_mut(id)?.talk.as_mut() {
                    t.site = false;
                }
                Ok(())
            })?;
            crate::talk::restart(app, id);
        }
        hibernate(app, id);
    }
    activate(app, Some(id.to_owned()))
}

/// WhatsApp de volta ao site de vez (spec 52, R7): a sessão nativa para (as
/// chaves ficam, para voltar ao leitor sem vincular de novo).
pub fn whatsapp_use_site(app: &AppHandle, id: &str) -> Result<Snapshot, String> {
    crate::detach::attach_quiet(app, id);
    app.state::<AppState>().update(|inner| {
        let service = inner.service_mut(id)?;
        if service.kind != papeo_core::ServiceKind::Whatsapp {
            return Err(tr("Serviço não encontrado.").into());
        }
        service.whatsapp_reader = false;
        inner.site_view.remove(id);
        Ok(())
    })?;
    crate::whatsapp::sync(app);
    activate(app, Some(id.to_owned()))
}

/// Descarrega a webview (libera a memória); a sessão continua salva.
pub fn hibernate(app: &AppHandle, id: &str) {
    if let Some(webview) = app.get_webview(id) {
        let _ = webview.close();
    }
    let state = app.state::<AppState>();
    let staged = mark_closed(&state, &mut state.lock(), id);
    if let Some(staged) = staged {
        let _ = state.write(staged);
    }
}

/// A manutenção e o autoteste rodam fora da thread principal. No Wry,
/// close nessa thread apenas envia o evento, sem esperar a janela. Assim
/// a última conferência e a retirada do label são atômicas para activate.
/// Nunca criar uma webview nem esperar pela thread principal neste trecho.
pub fn hibernate_idle(app: &AppHandle, id: &str, planned: Instant) -> bool {
    let state = app.state::<AppState>();
    let staged = {
        let mut inner = state.lock();
        if !crate::economy::still_idle(&inner, id, planned) {
            return false;
        }
        let Some(view) = app.get_webview(id) else {
            return false;
        };
        if view.close().is_err() {
            return false;
        }
        if inner.config.settings.memory_profile != papeo_core::MemoryProfile::Performance {
            inner.site_view.remove(id);
        }
        if inner.mail_live(id) && inner.service(id).is_ok_and(|s| s.mail.is_some()) {
            inner.sleeping_mail.insert(id.to_owned());
        }
        mark_closed(&state, &mut inner, id)
    };
    if let Some(staged) = staged {
        let _ = state.write(staged);
    }
    true
}

fn mark_closed(
    state: &AppState,
    inner: &mut crate::state::Inner,
    id: &str,
) -> Option<crate::state::Staged> {
    inner.unread.remove(id);
    inner.page_unread.remove(id);
    inner.health.remove(id);
    inner.last_reload.remove(id);
    inner.pending_chat.remove(id);
    let staged = inner
        .config
        .open
        .iter()
        .position(|s| s == id)
        .and_then(|pos| {
            inner.config.open.remove(pos);
            state.stage(inner).ok()
        });
    // Downloads em andamento são interrompidos junto com a webview.
    for d in inner.downloads.iter_mut() {
        if d.service_id == id && d.state == DownloadState::Downloading {
            d.state = DownloadState::Failed;
        }
    }
    staged
}

/// Hiberna tudo e volta ao Início (usado ao restaurar um backup).
pub fn close_all(app: &AppHandle) {
    crate::detach::attach_all(app);
    crate::compose_window::close_all(app);
    crate::mail_view::close_all(app);
    let state = app.state::<AppState>();
    let ids: Vec<String> = state
        .lock()
        .config
        .services
        .iter()
        .map(|s| s.id.clone())
        .collect();
    for id in ids {
        hibernate(app, &id);
    }
    let mut inner = state.lock();
    inner.active = None;
    inner.split = None;
}

#[cfg(test)]
mod voice_tests {
    use super::*;
    use base64::Engine;

    #[test]
    fn voice_enhance_embeds_rnnoise() {
        let script = voice_enhance_script();
        assert!(!script.contains("__PAPEO_RNNOISE_WASM__"));
        let start = script.find("const WASM_BASE64 = \"").unwrap() + 21;
        let end = start + script[start..].find('"').unwrap();
        let wasm = base64::engine::general_purpose::STANDARD
            .decode(&script[start..end])
            .unwrap();
        assert_eq!(wasm, RNNOISE_WASM);
    }

    #[test]
    fn enhance_only_for_whatsapp_with_cleaning() {
        use papeo_core::{ServiceKind, VoiceCapture};
        assert!(wants_enhance(ServiceKind::Whatsapp, VoiceCapture::Enhanced));
        assert!(!wants_enhance(ServiceKind::Whatsapp, VoiceCapture::Instant));
        assert!(!wants_enhance(ServiceKind::Whatsapp, VoiceCapture::Clean));
        assert!(!wants_enhance(
            ServiceKind::Telegram,
            VoiceCapture::Enhanced
        ));
    }

    #[test]
    fn voice_script_per_mode() {
        use papeo_core::VoiceCapture::*;
        assert!(voice_script(Instant).contains("'instant'"));
        assert!(voice_script(Enhanced).contains("'enhanced'"));
        assert!(voice_script(Clean).contains("'clean'"));
    }
}
