//! Menu nativo do macOS: atalhos que funcionam mesmo com o foco dentro de um
//! serviço. No Windows os atalhos são tratados pela interface.

use crate::state::{AppState, COMMAND_EVENT, UI_WEBVIEW};
use crate::webviews::activate;
use papeo_core::i18n::{tr, trf};
use tauri::menu::{Menu, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};
use tauri::{AppHandle, Emitter, Manager};

pub fn install(app: &AppHandle) -> tauri::Result<()> {
    rebuild(app)?;
    app.on_menu_event(|app, event| {
        let id = event.id().as_ref().to_owned();
        if !(id.starts_with("go:") || id.starts_with("zoom:")) {
            return;
        }
        let app = app.clone();
        // Fora da thread principal: criar webview bloqueia esperando por ela.
        tauri::async_runtime::spawn(async move { handle(&app, &id) });
    });
    Ok(())
}

/// Monta o menu no idioma atual (na abertura e ao trocar o idioma).
pub fn rebuild(app: &AppHandle) -> tauri::Result<()> {
    let item = |id: &str, label: &str, accel: &str| {
        MenuItemBuilder::with_id(id, label)
            .accelerator(accel)
            .build(app)
    };
    let mut go =
        SubmenuBuilder::new(app, tr("Ir")).item(&item("go:home", tr("Início"), "CmdOrCtrl+0")?);
    for i in 1..=9 {
        go = go.item(&item(
            &format!("go:{i}"),
            &trf("Serviço {n}", &[("n", &i)]),
            &format!("CmdOrCtrl+{i}"),
        )?);
    }
    let go = go
        .item(&PredefinedMenuItem::separator(app)?)
        .item(&item("go:reload", tr("Recarregar serviço"), "CmdOrCtrl+R")?)
        .item(&item("go:search", tr("Buscar serviço…"), "CmdOrCtrl+K")?)
        .item(&item(
            "go:search-all",
            tr("Busca global…"),
            "CmdOrCtrl+Shift+F",
        )?)
        .item(&item(
            "go:panel",
            tr("Tarefas e anotações do contato"),
            "CmdOrCtrl+Shift+N",
        )?)
        .item(&MenuItemBuilder::with_id("go:tasks", tr("Tarefas")).build(app)?)
        .item(&item(
            "go:mode",
            tr("Alternar trabalho e pessoal"),
            "CmdOrCtrl+Shift+M",
        )?)
        .item(&item("go:settings", tr("Configurações…"), "CmdOrCtrl+,")?)
        .build()?;
    let view = SubmenuBuilder::new(app, tr("Zoom"))
        .item(&item("zoom:in", tr("Aumentar"), "CmdOrCtrl+=")?)
        .item(&item("zoom:out", tr("Diminuir"), "CmdOrCtrl+-")?)
        .item(&item(
            "zoom:reset",
            tr("Tamanho real"),
            "CmdOrCtrl+Shift+0",
        )?)
        .build()?;

    // O menu padrão traz Editar (copiar/colar), necessário dentro das webviews.
    let menu = Menu::default(app)?;
    let position = menu.items()?.len().saturating_sub(1);
    menu.insert(&view, position)?;
    menu.insert(&go, position)?;
    app.set_menu(menu)?;
    Ok(())
}

fn handle(app: &AppHandle, id: &str) {
    let state = app.state::<AppState>();
    let active = state.lock().active.clone();
    match id {
        "go:home" => {
            let _ = activate(app, None);
        }
        "go:reload" => {
            // A conta em foco: a da janela separada, se é ela que está em
            // foco; senão, a aberta na principal. Conta no leitor: o site
            // escondido não é o que está à vista, então nada recarrega.
            let target = {
                let inner = state.lock();
                if inner.locked {
                    None
                } else {
                    inner
                        .detached_focus
                        .clone()
                        .or(active)
                        .filter(|id| !inner.reader(id))
                }
            };
            // Fora da thread principal: criar a webview nova espera por ela.
            if let Some(id) = target {
                let app = app.clone();
                std::thread::spawn(move || {
                    if crate::webviews::restart(&app, &id).unwrap_or(false) {
                        crate::state::publish(&app);
                    }
                });
            }
        }
        "go:search" => {
            let _ = app.emit_to(UI_WEBVIEW, COMMAND_EVENT, "search");
        }
        // Busca global (spec 47 R1): a mesma janela, já em modo "tudo".
        "go:search-all" => {
            let _ = app.emit_to(UI_WEBVIEW, COMMAND_EVENT, "search-all");
        }
        "go:panel" => {
            let _ = app.emit_to(UI_WEBVIEW, COMMAND_EVENT, "panel");
        }
        "go:tasks" => {
            crate::organizer::show_tasks(app);
        }
        "go:mode" => {
            // Como o atalho da interface: só desbloqueado e com os modos em uso.
            let next = {
                let inner = state.lock();
                let in_use = inner.config.settings.mode != papeo_core::ModeChoice::All
                    || inner.config.services.iter().any(|s| s.context.is_some());
                if inner.locked || !in_use {
                    return;
                }
                match inner.current_mode() {
                    papeo_core::Mode::Work => papeo_core::Mode::Personal,
                    _ => papeo_core::Mode::Work,
                }
            };
            let _ = state.update(|inner| {
                crate::state::choose_mode(inner, next);
                Ok(())
            });
            crate::state::publish(app);
        }
        "go:settings" => {
            let _ = activate(app, None);
            let _ = app.emit_to(UI_WEBVIEW, COMMAND_EVENT, "settings");
        }
        "zoom:in" | "zoom:out" | "zoom:reset" => {
            let _ = app.emit_to(UI_WEBVIEW, COMMAND_EVENT, id);
        }
        other => {
            let Some(index) = other
                .strip_prefix("go:")
                .and_then(|n| n.parse::<usize>().ok())
            else {
                return;
            };
            // Mesma numeração da barra lateral: só as contas do modo atual.
            let target = {
                let inner = state.lock();
                let mode = inner.current_mode();
                inner
                    .config
                    .services
                    .iter()
                    .filter(|s| mode.allows(s.context))
                    .nth(index.saturating_sub(1))
                    .map(|s| s.id.clone())
            };
            if let Some(target) = target {
                let _ = activate(app, Some(target));
            }
        }
    }
}
