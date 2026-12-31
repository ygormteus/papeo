// Autoteste: bandeja, manutenção e sincronização ficam de fora (sem uso).
#![cfg_attr(feature = "selftest", allow(dead_code, unused_imports))]

mod address_book;
mod assistant;
mod attachment;
mod auto_backup;
mod cloud;
mod cloud_share;
mod cloud_work;
mod commands;
mod communication;
mod compose_window;
mod detach;
mod diag;
mod docs;
mod downloads;
mod drive;
mod economy;
#[cfg(any(test, feature = "selftest"))]
mod fake_smtp;
mod idle;
mod lang;
mod lock;
mod mail;
mod mail_cache;
mod mail_folders;
mod mail_offline;
mod mail_rules;
mod mail_view;
mod mailbox;
mod memory;
#[cfg(target_os = "macos")]
mod menu;
mod microsoft;
mod notifications;
mod notify;
mod organizer;
mod outbox;
mod pdf;
mod pdf_positions;
mod pdf_signatures;
mod pdf_worker;
mod popover;
mod preview;
mod relay;
mod reminders;
mod reply;
mod scheduled;
mod secrets;
#[cfg(feature = "selftest")]
mod selftest;
// O autoteste não registra a instância única (ver `run`).
#[cfg(all(windows, feature = "selftest"))]
use tauri_plugin_single_instance as _;
#[cfg(windows)]
mod profiles;
mod resources;
mod sessions;
mod sheets;
mod silence;
mod speech;
mod speech_worker;
mod state;
mod sync;
mod talk;
mod talk_labels;
mod tray;
mod updater;
mod usage;
mod vault_key;
#[cfg(target_os = "macos")]
mod webcrypto;
mod webviews;
mod whatsapp;
mod writer;

use state::{publish, status_of, AppState, Inner, MAIN_WINDOW, UI_WEBVIEW};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use tauri::webview::WebviewBuilder;
use tauri::{AppHandle, LogicalPosition, Manager, WebviewUrl};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

/// Argumento usado pelo início automático com o sistema.
const HIDDEN_ARG: &str = "--hidden";

/// Só recarrega serviço que está em segundo plano há este tempo…
const RELOAD_IDLE: Duration = Duration::from_secs(10 * 60);
/// …e no máximo uma vez neste intervalo.
const RELOAD_COOLDOWN: Duration = Duration::from_secs(60 * 60);
/// Computador sem uso há este tempo: a pessoa saiu.
const AWAY_AFTER: Duration = Duration::from_secs(20 * 60);
/// Com a pessoa fora, o limite cai para a metade (nunca abaixo disto), para
/// a conta estar leve quando ela voltar.
const AWAY_RELOAD_FLOOR: u64 = 1024 * 1024 * 1024;
/// Chamada ou áudio/vídeo há menos que isto: não recarrega. O sinal de vida
/// vem a cada 20 s (mais devagar com o serviço escondido).
const MEDIA_GRACE: Duration = Duration::from_secs(3 * 60);
/// Relógio de parede andou mais que isto entre duas voltas de 15 s: o
/// computador dormiu. Sites que ficam tanto tempo congelados (o WhatsApp
/// Web, por exemplo) costumam não conseguir reconectar sozinhos.
const SLEPT_AFTER: Duration = Duration::from_secs(5 * 60);

/// O computador dormiu entre `before` e `now`? Usa o relógio de parede:
/// no macOS o `Instant` para durante o repouso. Relógio que volta (ajuste
/// manual ou NTP) não conta.
fn slept(before: std::time::SystemTime, now: std::time::SystemTime) -> bool {
    now.duration_since(before)
        .is_ok_and(|gap| gap >= SLEPT_AFTER)
}

/// Pessoa de volta ao computador: mexeu nele há menos que isto, com a tela
/// acesa. As acordadas de manutenção do repouso (Mac de tampa fechada, por
/// exemplo) não contam: recarregar ali, quase sempre sem rede e com o Mac
/// dormindo de novo no meio, deixava o WhatsApp Web preso carregando.
const PRESENT_IDLE: Duration = Duration::from_secs(2 * 60);
/// Com a pessoa de volta, espera a rede até este número de voltas de 15 s;
/// depois reabre assim mesmo (rede que só passa por proxy, por exemplo).
const RESUME_MAX_WAIT_TICKS: u32 = 8;
/// Tempo máximo para checar se os sites das contas respondem.
const NET_CHECK: Duration = Duration::from_secs(4);

/// Reabre as contas na volta do repouso: a conta à vista na hora; as outras
/// espaçadas, como ao abrir o app, para não disputarem CPU e rede. Num
/// thread à parte, para não atrasar bloqueio, sincronização e o resto da
/// manutenção. Conta aberta pela pessoa enquanto esperava fica como está
/// (se travou, o Recarregar dela também reabre do zero).
fn resume_restart(app: &AppHandle, ids: Vec<String>) {
    // Outra volta do repouso no meio desta (tampa fechada e aberta de novo):
    // só a mais nova continua, sem reabrir a mesma conta duas vezes.
    static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let generation = GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let active = app.state::<AppState>().lock().active.clone();
        let (first, rest): (Vec<_>, Vec<_>) =
            ids.into_iter().partition(|id| Some(id) == active.as_ref());
        let mut previous: Option<String> = None;
        for id in first.into_iter().chain(rest) {
            if let Some(last) = &previous {
                webviews::wait_for_restore(&app, last);
                if GENERATION.load(std::sync::atomic::Ordering::SeqCst) != generation {
                    return;
                }
                let used = {
                    let state = app.state::<AppState>();
                    let inner = state.lock();
                    inner.active.as_deref() == Some(id.as_str())
                        || inner.last_used.get(&id).is_some_and(|t| *t > started)
                };
                if used {
                    continue;
                }
            }
            previous = Some(id.clone());
            if webviews::restart_inner(&app, &id, webviews::Restart::Resume(started))
                .unwrap_or(false)
            {
                publish(&app);
            }
        }
    });
}

fn user_present() -> bool {
    !idle::display_asleep() && idle::system_idle().is_none_or(|t| t < PRESENT_IDLE)
}

/// Algum dos sites responde (conexão TCP na porta do site)? Cada um num
/// thread, com tempo máximo: sem rede, a resolução de nomes pode demorar.
fn reachable(app: &AppHandle, ids: &[String]) -> bool {
    let mut hosts: Vec<(String, u16)> = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        ids.iter()
            .filter_map(|id| inner.service(id).ok())
            .filter_map(|s| url::Url::parse(&s.url).ok())
            .filter_map(|u| Some((u.host_str()?.to_owned(), u.port_or_known_default()?)))
            .collect()
    };
    hosts.sort();
    hosts.dedup();
    hosts.truncate(4);
    if hosts.is_empty() {
        return true;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    for (host, port) in hosts {
        let tx = tx.clone();
        std::thread::spawn(move || {
            use std::net::{TcpStream, ToSocketAddrs};
            let ok = (host.as_str(), port)
                .to_socket_addrs()
                .ok()
                .and_then(|mut addrs| addrs.next())
                .is_some_and(|addr| TcpStream::connect_timeout(&addr, NET_CHECK).is_ok());
            let _ = tx.send(ok);
        });
    }
    drop(tx);
    let deadline = std::time::Instant::now() + NET_CHECK;
    while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(true) => return true,
            Ok(false) => {}
            Err(_) => return false,
        }
    }
    false
}

/// Contas carregadas que podem ser recarregadas na volta do repouso: todas,
/// menos as com atividade ou rascunhos.
fn resume_due(app: &AppHandle) -> Vec<String> {
    let state = app.state::<AppState>();
    let inner = state.lock();
    inner
        .config
        .services
        .iter()
        .map(|s| s.id.clone())
        .filter(|id| app.get_webview(id).is_some())
        .filter(|id| !economy::busy(&inner, id))
        .collect()
}

/// Serviços acima do limite de memória que podem ser recarregados sem
/// atrapalhar: fora de vista, parados há um tempo e sem download em curso.
/// `away`: computador sem uso; o limite cai para a metade (mínimo 1 GB).
fn reload_due(inner: &Inner, id: &str, bytes: u64, away: bool) -> bool {
    let limit_mb = inner.config.settings.reload_above_mb;
    let mut limit = u64::from(limit_mb) * 1024 * 1024;
    if away {
        limit = limit.min((limit / 2).max(AWAY_RELOAD_FLOOR));
    }
    limit_mb != 0
        && bytes > limit
        && !inner.on_screen(id)
        && !economy::busy(inner, id)
        && !inner.pending_chat.contains_key(id)
        && inner
            .last_used
            .get(id)
            .is_none_or(|t| t.elapsed() >= RELOAD_IDLE)
        && inner
            .last_reload
            .get(id)
            .is_none_or(|t| t.elapsed() >= RELOAD_COOLDOWN)
}

/// A cada 15 s: hiberna serviços parados, reavalia "não responde", aplica o
/// bloqueio automático e agenda a verificação de atualizações. A cada
/// minuto, recarrega serviços que passaram do limite de memória. Na volta
/// do repouso do computador, reabre do zero as contas abertas quando a
/// pessoa está de volta e os sites respondem (ou após ~2 min esperando a
/// rede), nunca nas acordadas de manutenção com a tela apagada.
fn spawn_maintenance(app: AppHandle) {
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let mut last_status = HashMap::new();
        let mut last_mode = None;
        let mut tick: u64 = 0;
        let mut wall = std::time::SystemTime::now();
        let mut pressure = resources::Pressure::default();
        let mut resume_pending = false;
        // Voltas com a pessoa presente esperando a rede para reabrir.
        let mut resume_waited: u32 = 0;
        loop {
            std::thread::sleep(Duration::from_secs(15));
            tick += 1;
            let now = std::time::SystemTime::now();
            let mut woke = false;
            // Uma volta depois de acordar, no mínimo, para a rede voltar.
            if resume_pending && user_present() {
                let ids = resume_due(&app);
                resume_waited += 1;
                if resume_waited > RESUME_MAX_WAIT_TICKS || reachable(&app, &ids) {
                    resume_pending = false;
                    resume_waited = 0;
                    woke = true;
                    resume_restart(&app, ids);
                }
            }
            let just_slept = slept(wall, now);
            if just_slept {
                resume_pending = true;
                resume_waited = 0;
                // Conexões IMAP de antes do repouso costumam estar mortas.
                mail::kick(&app);
            }
            wall = now;
            // Saída do não perturbe/horário silencioso: resumo (spec 17).
            silence::check(&app);
            let state = app.state::<AppState>();
            // Uma medição por minuto compartilhada pelas duas políticas.
            // Fora do lock: o relatório espera pela thread principal.
            let measure = tick.is_multiple_of(4) && {
                let inner = state.lock();
                let settings = &inner.config.settings;
                settings.memory_budget_mb > 0 || settings.reload_above_mb > 0
            };
            let report = measure.then(|| memory::report(&app));
            let (status, mode) = {
                let mut inner = state.lock();
                // A troca manual do automático acaba quando o expediente
                // começa ou termina.
                if inner
                    .mode_override
                    .is_some_and(|o| !o.holds(state::now_secs()))
                {
                    inner.mode_override = None;
                }
                inner.refresh_mail_access();
                let mode = inner.current_mode();
                let status: HashMap<String, _> = inner
                    .config
                    .services
                    .iter()
                    .map(|s| {
                        let loaded = app.get_webview(&s.id).is_some();
                        (s.id.clone(), status_of(&inner, &s.id, loaded))
                    })
                    .collect();
                (status, mode)
            };
            let due = economy::enforce(
                &app,
                report.as_ref(),
                pressure.observe(resources::low_memory()),
            );
            if !due.is_empty() || status != last_status || Some(mode) != last_mode {
                last_status = status;
                last_mode = Some(mode);
                publish(&app);
            }
            // Fora do lock: `is_visible` espera a thread principal.
            // Minimizada conta como escondida (no Windows ela segue "visível").
            let shown = |w: tauri::Window| {
                w.is_visible().unwrap_or(true) && !w.is_minimized().unwrap_or(false)
            };
            let visible = app.get_window(MAIN_WINDOW).is_none_or(shown);
            // Uma janela separada à vista também é o Papeo à vista (spec 05).
            // Planilhas e PDFs à vista também.
            let any_visible = visible
                || detach::windows(&app).into_iter().any(shown)
                || sheets::windows(&app)
                    .into_iter()
                    .chain(pdf::windows(&app))
                    .chain(writer::windows(&app))
                    .any(|w| w.is_visible().unwrap_or(true) && !w.is_minimized().unwrap_or(false));
            let lock_due = {
                let inner = state.lock();
                // Em uso numa janela separada: nunca está parado.
                lock::auto_lock_due(
                    inner.config.settings.lock,
                    inner.locked,
                    inner.detached_focus.is_some(),
                    any_visible,
                    inner.unfocused_since,
                )
            };
            if lock_due {
                lock::lock_app(&app);
            }
            // Tempo de uso por conta (spec 33).
            usage::tick(&app, tick, just_slept, visible);
            if let Some(report) = &report {
                let away = idle::system_idle().is_some_and(|t| t >= AWAY_AFTER);
                // Reabrir do zero: a recarga simples mantém o processo do
                // site, e a memória quase não baixa.
                for (id, &bytes) in &report.services {
                    if !due.contains(id) {
                        let _ = webviews::restart_inner(
                            &app,
                            id,
                            webviews::Restart::Memory { bytes, away },
                        );
                    }
                }
            }
            organizer::tick(&app);
            // Envio agendado (spec 41): também bloqueado.
            scheduled::tick(&app);
            // Lembrete sem resposta (spec 65): também bloqueado.
            reminders::tick(&app);
            // Regras para e-mails novos (spec 71): também bloqueado.
            mail_rules::tick(&app);
            // Backup semanal (spec 76): só desbloqueado.
            auto_backup::tick(&app);
            sync::tick(&app, woke);
            updater::tick(&app, started);
        }
    });
}

/// Tema da janela nativa conforme a aparência escolhida (`None` = sistema).
/// As webviews dos sites herdam esse tema como `prefers-color-scheme`.
pub fn window_theme(appearance: papeo_core::Appearance) -> Option<tauri::Theme> {
    appearance.dark().map(|dark| {
        if dark {
            tauri::Theme::Dark
        } else {
            tauri::Theme::Light
        }
    })
}

fn build_main_window(
    app: &AppHandle,
    visible: bool,
    protected: bool,
    appearance: papeo_core::Appearance,
) -> tauri::Result<()> {
    let builder = tauri::window::WindowBuilder::new(app, MAIN_WINDOW)
        .title("Papeo")
        .inner_size(1280.0, 820.0)
        .min_inner_size(960.0, 600.0)
        // Fora de capturas e do compartilhamento de tela, se pedido.
        .content_protected(protected)
        .theme(window_theme(appearance))
        .visible(visible);
    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true);
    let window = builder.build()?;
    let size = window
        .inner_size()?
        .to_logical::<f64>(window.scale_factor()?);
    let ui = WebviewBuilder::new(UI_WEBVIEW, WebviewUrl::App(Default::default()))
        .auto_resize()
        // Arrastar para reordenar usa o drag and drop do HTML.
        .disable_drag_drop_handler();
    #[cfg(all(windows, feature = "selftest"))]
    let ui = ui.data_directory(selftest::base_dir().join("ui"));
    window.add_child(ui, LogicalPosition::new(0.0, 0.0), size)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Trabalhador do leitor de PDF (spec 36): o mesmo executável, sem
    // webview nem instância única. Fica antes de tudo o mais.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == pdf_worker::WORKER_ARG)
    {
        std::process::exit(pdf_worker::run());
    }
    // Trabalhador da transcrição de áudio (spec 58), do mesmo jeito.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == speech_worker::WORKER_ARG)
    {
        std::process::exit(speech_worker::run());
    }
    #[cfg(feature = "selftest")]
    let started = selftest::prepare();
    let builder = tauri::Builder::default();
    // Uma instância só (spec 35 R28; o plugin vem antes dos outros): a
    // segunda execução entrega os argumentos a esta e sai. Arquivo de
    // planilha abre; sem arquivo, a janela principal aparece. Fora do
    // autoteste, que não pode entregar para um Papeo de verdade aberto.
    #[cfg(all(windows, not(feature = "selftest")))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
        let files = sheets::files_in_args(&args, std::path::Path::new(&cwd));
        if files.is_empty() {
            tray::show_main(app);
        } else {
            sheets::open_requested(app, files);
        }
    }));
    let app = builder
        // Imagens das páginas do leitor de PDF (só para a janela dona).
        .register_asynchronous_uri_scheme_protocol(pdf::SCHEME, pdf::protocol)
        // Sem o script que o plugin injeta em toda webview para abrir links
        // de nova aba pelo app: nas contas (sem permissão para o plugin) ele
        // cancelava o clique e o link não abria. Os links das contas vão pelo
        // `on_new_window` (navegador ou prévia).
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![HIDDEN_ARG]),
        ))
        .setup(move |app| {
            diag::init();
            let handle = app.handle();
            // Autoteste: tudo numa pasta temporária, nada dos dados reais.
            #[cfg(feature = "selftest")]
            let (config_dir, data_dir) = (selftest::base_dir(), selftest::base_dir());
            #[cfg(not(feature = "selftest"))]
            let (config_dir, data_dir) = (app.path().app_config_dir()?, app.path().app_data_dir()?);
            let mut store_path = config_dir.join("services.json");
            let (config, writable) = papeo_core::load_guarded(&store_path);
            // services.json existe, não abre e não saiu do caminho (preso por
            // outro programa): esta sessão grava ao lado, sem substituir as
            // contas reais; ao reabrir, o app lê o original de novo.
            if !writable {
                store_path = config_dir.join(state::FALLBACK_STORE);
            }
            // Reaberto por uma instalação sozinha feita com a janela
            // escondida: volta escondido (spec 10, R13).
            let returned_hidden = updater::take_hidden_mark(&config_dir);
            let started_hidden = returned_hidden
                || (config.settings.start_hidden && std::env::args().any(|a| a == HIDDEN_ARG));
            let protected = config.settings.protect_screen;
            let appearance = config.settings.appearance;
            lang::apply(config.settings.language);
            let organizer_path = config_dir.join("organizer.json");
            let organizer = papeo_core::load_organizer(&organizer_path, organizer::now_ms());
            let state = AppState {
                store_path,
                organizer_path,
                sessions_dir: data_dir.join("sessions"),
                inner: Mutex::new(Inner::new(config)),
                config_disk: Default::default(),
                organizer_disk: Default::default(),
            };
            {
                let mut inner = state.lock();
                match organizer {
                    Ok(organizer) => inner.organizer = organizer,
                    Err(err) => {
                        eprintln!("papeo: {err}");
                        inner.organizer_error = Some(err);
                    }
                }
                inner.autostart = handle.autolaunch().is_enabled().unwrap_or(false);
                inner.window_focused = !started_hidden;
                // Já em silêncio ao abrir: a contagem do resumo começa agora.
                let (now, minute) = (state::now_secs(), state::local_minute_of_day());
                if inner.config.settings.dnd_active(now, minute) {
                    inner.silence_active = true;
                    inner.silence.start(now);
                }
                if started_hidden {
                    inner.unfocused_since = Some(std::time::Instant::now());
                }
                state.persist(&inner)?;
            }
            app.manage(state);
            #[cfg(feature = "selftest")]
            communication::init(handle, selftest::base_dir().join("communication"));
            #[cfg(not(feature = "selftest"))]
            communication::init(
                handle,
                app.path().app_local_data_dir()?.join("communication"),
            );
            app.manage(assistant::Assistant::default());
            app.manage(speech::Speech::default());
            build_main_window(handle, !started_hidden, protected, appearance)?;
            // Autoteste: só a janela e a conta de teste; sem chaveiro, bandeja,
            // sincronização ou manutenção.
            #[cfg(feature = "selftest")]
            selftest::start(handle, started);
            #[cfg(not(feature = "selftest"))]
            {
                // Chave do WebCrypto fora das Chaves do macOS (antes de qualquer
                // webview de serviço): sem pedido de senha a cada atualização.
                #[cfg(target_os = "macos")]
                webcrypto::init(&app.path().app_data_dir()?, &app.config().identifier);
                // Contas que estavam carregadas ao fechar voltam carregadas.
                webviews::restore_open(handle);
                lock::check_availability(handle);
                // Anexos visualizados numa sessão anterior (pasta temporária).
                if let Err(err) = attachment::clear_temp(handle) {
                    eprintln!("papeo: sobras de anexos ficaram no disco: {err}");
                }
                // Termina de apagar sessões de serviços removidos (nada está aberto ainda).
                let cleanup = handle.clone();
                tauri::async_runtime::spawn(async move {
                    sessions::retry_pending(&cleanup).await;
                });
                sync::init(handle, app.path().app_local_data_dir()?);
                secrets::init(handle, &app.path().app_local_data_dir()?);
                pdf_signatures::init(handle, &app.path().app_local_data_dir()?);
                mail::init(handle);
                mailbox::init(handle);
                address_book::init(
                    handle,
                    app.path().app_local_data_dir()?.join("mail-contacts.json"),
                );
                mail_rules::init(
                    handle,
                    app.path().app_local_data_dir()?.join("mail-rules.json"),
                );
                auto_backup::init(
                    handle,
                    app.path().app_local_data_dir()?.join("auto-backup.json"),
                );
                outbox::init(handle, &app.path().app_local_data_dir()?);
                scheduled::init(handle, &app.path().app_local_data_dir()?);
                mail_cache::init(handle, app.path().app_local_data_dir()?.join("mail-cache"));
                mail_offline::init(
                    handle,
                    app.path().app_local_data_dir()?.join("mail-offline"),
                );
                usage::init(handle, app.path().app_local_data_dir()?.join("usage.json"));
                talk::init(handle);
                whatsapp::init(handle);
                cloud::init(handle);
                cloud_work::init(handle);
                notifications::init(handle);
                tray::install(handle)?;
                #[cfg(target_os = "macos")]
                menu::install(handle)?;
                spawn_maintenance(handle.clone());
                // Marca deixada por uma atualização: sem ela, a próxima abertura
                // não cai na cópia temporária do Gatekeeper.
                std::thread::spawn(updater::clear_quarantine);
            }
            Ok(())
        })
        .on_window_event(tray::on_window_event)
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::add_service,
            commands::remove_service,
            commands::customize_service,
            commands::move_service,
            commands::set_hibernation,
            commands::set_mail_account,
            commands::mail_microsoft_login,
            commands::mail_microsoft_cancel,
            commands::mail_folders,
            commands::mail_folder_counts,
            commands::mail_offline_index,
            commands::mail_offline_usage,
            commands::mail_offline_clear,
            commands::mail_offline_trim_preview,
            commands::mail_prefetch,
            commands::mail_list,
            commands::mail_cached,
            commands::mail_search_session,
            commands::mail_search_global,
            commands::mail_reveal,
            commands::mail_open,
            commands::mail_set_flag,
            commands::mail_move,
            commands::mail_delete,
            commands::mail_mark_all_read,
            commands::talk_login,
            commands::talk_login_cancel,
            commands::talk_logout,
            commands::talk_rooms,
            commands::talk_messages,
            commands::talk_wait,
            commands::talk_send,
            commands::talk_read,
            commands::talk_change,
            commands::talk_react,
            commands::talk_mentions,
            commands::talk_avatar,
            commands::talk_preview,
            commands::talk_file,
            commands::talk_transcribe,
            commands::talk_labels,
            commands::talk_label_set,
            commands::talk_label_remove,
            commands::transcribe_cancel,
            commands::talk_upload,
            commands::talk_upload_bytes,
            commands::wa_state,
            commands::wa_link,
            commands::wa_link_cancel,
            commands::wa_unlink,
            commands::wa_use_site,
            commands::wa_chats,
            commands::wa_messages,
            commands::wa_older,
            commands::wa_keep_more,
            commands::wa_open,
            commands::wa_read,
            commands::wa_send,
            commands::wa_media,
            commands::wa_upload,
            commands::wa_react,
            commands::wa_chat_action,
            commands::wa_msg_action,
            commands::wa_labels,
            commands::wa_label_set,
            commands::wa_label_remove,
            commands::wa_label_audio,
            commands::wa_label_stored,
            commands::wa_transcribe,
            commands::wa_transcribe_cancel,
            commands::speech_state,
            commands::speech_download,
            commands::speech_download_cancel,
            commands::speech_remove,
            commands::wa_forward,
            commands::wa_new_chat,
            commands::wa_locked,
            commands::wa_locked_open,
            commands::wa_upload_bytes,
            commands::wa_typing,
            commands::wa_active,
            commands::wa_poll_vote,
            commands::wa_search,
            commands::wa_chat_info,
            commands::wa_block,
            commands::wa_leave_group,
            commands::wa_poll_create,
            commands::wa_profile,
            commands::wa_profile_set,
            commands::wa_photo_bytes,
            commands::wa_chat_set,
            commands::wa_group_create,
            commands::wa_group_members,
            commands::wa_group_invite,
            commands::wa_group_requests,
            commands::wa_group_join,
            commands::wa_avatar,
            commands::wa_statuses,
            commands::wa_status_seen,
            commands::wa_status_media,
            commands::wa_status_audience,
            commands::wa_status_post,
            commands::wa_status_delete,
            commands::wa_channels,
            commands::wa_channel_messages,
            commands::wa_channel_watch,
            commands::wa_channel_act,
            commands::wa_channel_preview,
            commands::wa_channel_media,
            commands::wa_channel_picture,
            commands::wa_communities,
            commands::wa_community_groups,
            commands::wa_community_join,
            commands::wa_calls,
            commands::wa_call_accept,
            commands::wa_call_start,
            commands::wa_call_reject,
            commands::wa_call_end,
            commands::wa_call_mute,
            commands::wa_call_mic,
            cloud::cloud_accounts,
            cloud::cloud_login,
            cloud::cloud_login_cancel,
            cloud::cloud_logout,
            cloud::cloud_list,
            cloud::cloud_favorites,
            cloud::cloud_shared,
            cloud::cloud_search,
            cloud::cloud_thumb,
            cloud::cloud_open,
            cloud::cloud_download,
            cloud::cloud_reveal,
            cloud::cloud_pick,
            cloud::cloud_upload,
            cloud::cloud_transfer_cancel,
            cloud::cloud_mkdir,
            cloud::cloud_move,
            cloud::cloud_delete,
            cloud_work::cloud_edit,
            cloud_share::cloud_share_policy,
            cloud_share::cloud_share_list,
            cloud_share::cloud_share_create,
            cloud_share::cloud_share_delete,
            cloud_share::cloud_share_room,
            cloud_share::cloud_attach,
            cloud_work::cloud_work_info,
            cloud_work::cloud_work_retry,
            cloud_work::cloud_work_copy,
            cloud_work::cloud_work_discard,
            cloud_work::cloud_work_stay,
            commands::mail_save_attachment,
            commands::mail_transcribe,
            commands::mail_save_attachments,
            commands::mail_forward_attachments,
            commands::mail_contacts,
            commands::mail_preview_attachment,
            commands::mail_signature,
            commands::mail_send,
            commands::mail_save_draft,
            compose_window::mail_compose_window,
            compose_window::mail_compose_start,
            compose_window::mail_compose_close,
            compose_window::mail_compose_dirty,
            mail_view::mail_view_window,
            mail_view::mail_view_start,
            mail_view::mail_view_print,
            commands::mail_discard_draft,
            commands::mail_open_draft,
            commands::mail_receipt,
            commands::mail_search_folder,
            commands::mail_invitation_reply,
            commands::mail_sender_check,
            commands::mail_sender_known,
            commands::set_mail_rules,
            commands::mail_apply_rules,
            commands::mail_invitation_calendar,
            commands::mail_folder_create,
            commands::mail_folder_rename,
            commands::mail_folder_delete,
            commands::mail_folder_empty,
            commands::auto_backup_state,
            commands::auto_backup_set,
            commands::auto_backup_now,
            commands::mail_send_later,
            commands::mail_send_cancel,
            commands::mail_send_waiting,
            commands::mail_unsent,
            commands::mail_unsent_taken,
            commands::mail_schedule,
            commands::mail_scheduled,
            commands::mail_schedule_cancel,
            commands::mail_schedule_edit,
            commands::mail_schedule_now,
            commands::dismiss_silence_summary,
            commands::set_mail_signature,
            commands::set_mail_aliases,
            commands::mail_show_site,
            commands::mail_reveal_file,
            commands::set_notifications,
            commands::mute_service,
            commands::set_media_policy,
            commands::set_zoom,
            commands::activate_service,
            commands::hibernate_service,
            commands::social_open,
            commands::local_assist,
            commands::central_deadlines,
            commands::central_list,
            commands::central_change,
            commands::central_wa_search,
            commands::central_open_chat,
            commands::central_review,
            commands::central_workspace,
            commands::mail_relay,
            commands::open_chat,
            commands::send_reply,
            commands::show_app,
            commands::hide_popover,
            commands::reload_service,
            commands::set_content_area,
            commands::set_overlay,
            commands::detach_service,
            commands::attach_service,
            commands::split_open,
            commands::split_close,
            commands::split_ratio,
            commands::split_place,
            commands::split_dir,
            commands::split_ratios,
            commands::set_dnd,
            commands::set_quiet_hours,
            commands::set_mode,
            commands::set_mode_schedule,
            commands::set_preferences,
            commands::set_quick_replies,
            commands::set_autostart,
            commands::set_downloads_dir,
            commands::reveal_download,
            commands::open_downloads_dir,
            commands::clear_downloads,
            commands::get_memory,
            commands::export_config,
            commands::preview_backup,
            commands::import_config,
            commands::clear_service_data,
            commands::get_orphan_sessions,
            commands::clean_orphan_sessions,
            commands::set_lock,
            commands::lock_now,
            commands::unlock,
            commands::set_lock_pin,
            commands::forget_lock_pin,
            commands::open_signin_settings,
            commands::set_appearance,
            commands::check_update,
            commands::install_update,
            commands::set_updates,
            commands::set_update_hold,
            organizer::get_organizer,
            organizer::save_task,
            organizer::set_task_done,
            organizer::snooze_task,
            organizer::delete_task,
            organizer::reply_later,
            organizer::save_note,
            organizer::show_task,
            sync::sync_status,
            sync::sync_connect,
            sync::sync_passphrase,
            sync::sync_now,
            sync::sync_reset,
            sync::sync_disconnect,
            notify::service_notify,
            notify::service_status,
            preview::preview_state,
            preview::preview_open_browser,
            preview::preview_close,
            attachment::attachment_state,
            attachment::attachment_save,
            attachment::attachment_open_app,
            attachment::attachment_reveal,
            attachment::attachment_close,
            attachment::attachment_edit,
            attachment::attachment_pdf,
            attachment::attachment_writer,
            writer::writer_new,
            writer::writer_open,
            writer::writer_meta,
            writer::writer_doc,
            writer::writer_image,
            writer::writer_open_link,
            writer::writer_edit,
            writer::writer_save_download,
            writer::writer_open_app,
            writer::writer_apply,
            writer::writer_pick_image,
            writer::writer_fonts,
            writer::writer_export_pdf,
            writer::writer_open_export,
            writer::writer_print,
            writer::writer_save,
            writer::writer_save_as,
            writer::writer_close,
            writer::writer_cancel_close,
            sheets::sheet_new,
            sheets::sheet_open,
            sheets::sheet_meta,
            sheets::sheet_view,
            sheets::sheet_input,
            sheets::sheet_set,
            sheets::sheet_clear,
            sheets::sheet_format,
            sheets::sheet_warnings,
            sheets::sheet_structure,
            sheets::sheet_col_width,
            sheets::sheet_row_height,
            sheets::sheet_freeze,
            sheets::sheet_merge,
            sheets::sheet_unmerge,
            sheets::sheet_add_tab,
            sheets::sheet_rename_tab,
            sheets::sheet_move_tab,
            sheets::sheet_delete_tab,
            sheets::sheet_undo,
            sheets::sheet_redo,
            sheets::sheet_copy,
            sheets::sheet_paste,
            sheets::sheet_save,
            sheets::sheet_save_as,
            sheets::sheet_close,
            sheets::sheet_cancel_close,
            pdf::pdf_meta,
            pdf::pdf_close,
            pdf::pdf_text,
            pdf::pdf_find,
            pdf::pdf_outline,
            pdf::pdf_links,
            pdf::pdf_open_link,
            pdf::pdf_open,
            pdf::pdf_position,
            pdf::pdf_print,
            pdf::pdf_save_copy,
            pdf::pdf_edit,
            pdf::pdf_undo,
            pdf::pdf_redo,
            pdf::pdf_save,
            pdf::pdf_save_as,
            pdf::pdf_cancel_close,
            pdf::pdf_annots,
            pdf::pdf_fields,
            pdf::pdf_text_runs,
            pdf::pdf_insert_from,
            pdf::pdf_extract,
            pdf::pdf_merge,
            pdf::pdf_unlock,
            pdf::pdf_unlock_owner,
            pdf::pdf_author,
            pdf::pdf_set_author,
            pdf::pdf_signatures,
            pdf::pdf_signature_save,
            pdf::pdf_signature_delete,
            docs::docs_recent,
            diag::diagnostic_report,
            diag::diagnostic_save,
            docs::docs_forget,
            docs::docs_clear,
            docs::docs_reveal,
            docs::docs_open,
            docs::docs_view,
            docs::docs_ready,
            usage::get_usage,
            usage::clear_usage,
        ])
        .build({
            let context = tauri::generate_context!();
            #[cfg(all(windows, feature = "selftest"))]
            let context = {
                // Isolar também o diretório padrão consultado pelas APIs de perfis.
                let mut context = context;
                context.config_mut().identifier =
                    format!("org.papeo.selftest.{}", papeo_core::new_item_id());
                context
            };
            context
        })
        .expect("erro ao iniciar o Papeo");

    app.run(|_app, _event| {
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Destroyed,
            ..
        } = &_event
        {
            detach::release_native_identity(label);
        }
        // ⌘Q (macOS) com planilhas modificadas: pergunta antes (spec 35
        // R15). `app.exit` traz código e passa direto.
        if let tauri::RunEvent::ExitRequested {
            api, code: None, ..
        } = &_event
        {
            if !sheets::request_quit(_app) {
                api.prevent_exit();
            }
        }
        if let tauri::RunEvent::Exit = _event {
            usage::save(_app);
            whatsapp::flush_all(_app);
        }
        // Aberto por duplo clique ou "Abrir com" (R28): o arquivo vem nos
        // argumentos (Windows) ou no evento `Opened` (macOS).
        if let tauri::RunEvent::Ready = _event {
            // `args_os`: nome de arquivo fora do Unicode não derruba o app.
            let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
            let cwd = std::env::current_dir().unwrap_or_default();
            sheets::open_requested(_app, sheets::files_in_args(&args, &cwd));
        }
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Opened { urls } = &_event {
            let files = urls
                .iter()
                .filter_map(|u| u.to_file_path().ok())
                .filter(|p| sheets::is_document(p))
                .collect();
            sheets::open_requested(_app, files);
        }
        // macOS: clicar no ícone do Dock com a janela escondida a reabre.
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = _event {
            tray::show_main(_app);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::slept;
    use std::time::{Duration, SystemTime};

    #[test]
    fn detects_sleep_by_wall_clock_gap() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        assert!(!slept(t, t + Duration::from_secs(15)));
        assert!(!slept(t, t + Duration::from_secs(4 * 60)));
        assert!(slept(t, t + Duration::from_secs(5 * 60)));
        assert!(slept(t, t + Duration::from_secs(6 * 60 * 60)));
        // Relógio voltou: não é repouso.
        assert!(!slept(t, t - Duration::from_secs(60 * 60)));
    }
}
