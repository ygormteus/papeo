//! Registros da central, locais e cifrados, fora de services.json, do
//! backup e do Drive. A UI nunca recebe um arquivo inteiro de outro modo.
use crate::state::{AppState, UI_WEBVIEW};
use crate::vault_key::{self, KeySource};
use papeo_core::communication::{Board, Conflict, Record, Scope};
use papeo_core::i18n::tr;
use papeo_core::Service;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

struct Boards {
    dir: PathBuf,
    lock: Mutex<()>,
    key: KeySource,
}

pub fn init(app: &AppHandle, dir: PathBuf) {
    #[cfg(not(feature = "selftest"))]
    let key = KeySource::Vault("communication-v1");
    #[cfg(feature = "selftest")]
    let key = KeySource::Memory(Mutex::new(None));
    app.manage(Boards {
        dir,
        lock: Mutex::new(()),
        key,
    });
}

fn error() -> String {
    tr("Não foi possível abrir ou salvar os dados locais da central.").into()
}

fn check_scope<'a>(inner: &'a crate::state::Inner, scope: &Scope) -> Result<&'a Service, String> {
    let s = inner.service(&scope.id)?;
    if !crate::mail_cache::valid_id(&s.id)
        || !scope.permits(s, inner.locked, inner.current_mode().allows(s.context))
    {
        return Err(tr("Conta inválida.").into());
    }
    Ok(s)
}

pub fn service(app: &AppHandle, scope: &Scope) -> Result<Service, String> {
    let state = app.state::<AppState>();
    let inner = state.lock();
    check_scope(&inner, scope).cloned()
}

/// O quadro da conta, já decifrado, com a chave e o lugar dele no disco.
struct Opened {
    board: Board,
    key: papeo_core::sync::SyncKey,
    path: PathBuf,
    aad: String,
}

/// Abre o quadro sob `boards.lock`. Sem arquivo: `None`, ou um novo com
/// `create`. `s` já foi conferido contra `scope`.
fn open_board(
    app: &AppHandle,
    boards: &Boards,
    s: &Service,
    scope: &Scope,
    create: bool,
) -> Result<Option<Opened>, String> {
    // Abrir o site no lugar do leitor ou trocar o endereço não deve
    // sobrescrever os dados de outra conta ou sessão.
    let identity = Sha256::digest(serde_json::to_vec(scope).map_err(|_| error())?);
    let path = boards.dir.join(&s.id).join(format!("{identity:x}.bin"));
    let aad = format!("papeo/communication/v1/{}/{identity:x}", s.id);
    let bytes = match std::fs::read(&path) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(error()),
    };
    if bytes.is_none() && !create {
        return Ok(None);
    }
    let key = vault_key::get(app, &boards.key, bytes.is_none())
        .map_err(|_| error())?
        .ok_or_else(error)?;
    let board = match bytes {
        Some(bytes) => {
            let plain = vault_key::open_bytes(&key, &aad, &bytes).ok_or_else(error)?;
            let board: Board = serde_json::from_slice(&plain).map_err(|_| error())?;
            if !board.current() {
                return Err(error());
            }
            if board.owner != *scope {
                return Err(error());
            }
            board
        }
        None => Board::new(scope.clone()),
    };
    Ok(Some(Opened {
        board,
        key,
        path,
        aad,
    }))
}

impl Opened {
    /// `verify` roda por último, logo antes de gravar.
    fn save(&self, verify: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let plain = serde_json::to_vec(&self.board).map_err(|_| error())?;
        if plain.len() > 4 * 1024 * 1024 {
            return Err(error());
        }
        let sealed = vault_key::seal_bytes(&self.key, &self.aad, &plain).map_err(|_| error())?;
        verify()?;
        crate::secrets::write_private(&self.path, &sealed).map_err(|_| error())
    }
}

/// Lembretes de e-mail (spec 65): lê e muda o quadro também com o Papeo
/// bloqueado ou a conta fora do modo, então confere só a identidade e nada
/// do quadro sai daqui para uma tela. `f` devolve se mudou algo.
pub fn automatic(
    app: &AppHandle,
    scope: &Scope,
    create: bool,
    f: impl FnOnce(&Service, &mut Board) -> Result<bool, Conflict>,
) -> Result<bool, String> {
    let boards = app.state::<Boards>();
    let saved = {
        let _guard = boards.lock.lock().unwrap_or_else(|e| e.into_inner());
        let identity = || {
            let state = app.state::<AppState>();
            let inner = state.lock();
            let s = inner.service(&scope.id)?;
            if !crate::mail_cache::valid_id(&s.id) || *scope != Scope::of(s) {
                return Err(tr("Conta inválida.").to_owned());
            }
            Ok(s.clone())
        };
        let s = identity()?;
        let Some(mut opened) = open_board(app, &boards, &s, scope, create)? else {
            return Ok(false);
        };
        let saved = f(&s, &mut opened.board).map_err(|_| error())?;
        if saved {
            opened.save(|| identity().map(|_| ()))?;
        }
        saved
    };
    if saved {
        changed(app, &scope.id);
    }
    Ok(saved)
}

fn read_write(
    app: &AppHandle,
    scope: &Scope,
    change: Option<(Record, bool)>,
    templates_only: bool,
) -> Result<Vec<Record>, String> {
    let boards = app.state::<Boards>();
    let _guard = boards.lock.lock().unwrap_or_else(|e| e.into_inner());
    let s = service(app, scope)?;
    let Some(mut opened) = open_board(app, &boards, &s, scope, change.is_some())? else {
        return Ok(vec![]);
    };
    let allowed = |row: &Record| {
        (!templates_only || matches!(row.data, papeo_core::communication::Data::Template { .. }))
            && row
                .wa_chat()
                .is_none_or(|chat| crate::whatsapp::public_chat(app, &s.id, chat))
    };
    if let Some((item, remove)) = change {
        if !remove {
            if let papeo_core::communication::Data::Workspace { panes, .. } = &item.data {
                let state = app.state::<AppState>();
                validate_workspace(&state.lock(), panes)?;
            }
        }
        opened
            .board
            .change(&s, item, remove, allowed)
            .map_err(|e| match e {
                Conflict::Changed => {
                    tr("Este item mudou. Reabra a central antes de continuar.").to_owned()
                }
                Conflict::Full => {
                    tr("A central atingiu o limite desta conta. Remova itens concluídos.")
                        .to_owned()
                }
                _ => tr("Conta inválida.").to_owned(),
            })?;
        opened.save(|| service(app, scope).map(|_| ()))?;
    }
    // Só trava o estado depois de terminar as consultas ao WhatsApp.
    // A mesma visão valida o dono e todos os painéis retornados.
    let state = app.state::<AppState>();
    let mut selection = None;
    let rows = opened.board.into_visible(allowed, |pane| {
        workspace_pane(selection.get_or_insert_with(|| state.lock()), pane)
    });
    check_scope(selection.get_or_insert_with(|| state.lock()), scope)?;
    Ok(rows)
}

pub fn changed(app: &AppHandle, id: &str) {
    let _ = app.emit_to(UI_WEBVIEW, "papeo://central-changed", id);
    let _ = app.emit_to(
        format!("{}{id}", crate::detach::READER_PREFIX).as_str(),
        "papeo://central-changed",
        id,
    );
}

pub async fn access(
    app: AppHandle,
    scope: Scope,
    change: Option<(Record, bool)>,
    templates_only: bool,
) -> Result<Vec<Record>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let notify = change.is_some();
        let out = read_write(&app, &scope, change, templates_only)?;
        if notify {
            changed(&app, &scope.id);
        }
        Ok(out)
    })
    .await
    .map_err(|_| error())?
}

/// A janela recebe só datas. Não leva textos, nomes ou mensagens ao
/// sino de prazos quando a central está fechada.
pub async fn deadlines(app: AppHandle, scope: Scope) -> Result<Vec<u64>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let rows = read_write(&app, &scope, None, false)?;
        let list = rows
            .into_iter()
            .filter_map(|row| match row.data {
                papeo_core::communication::Data::Follow { state, due, .. }
                    if state != papeo_core::communication::Phase::Done =>
                {
                    due
                }
                _ => None,
            })
            .collect();
        service(&app, &scope)?;
        Ok(list)
    })
    .await
    .map_err(|_| error())?
}

pub fn forget(app: &AppHandle, id: &str) -> Result<(), String> {
    if !crate::mail_cache::valid_id(id) {
        return Err(error());
    }
    let Some(boards) = app.try_state::<Boards>() else {
        return Ok(());
    };
    let result = {
        let _guard = boards.lock.lock().unwrap_or_else(|e| e.into_inner());
        match std::fs::remove_dir_all(boards.dir.join(id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(error()),
            _ => Ok(()),
        }
    };
    changed(app, id);
    result
}

pub fn forget_all(app: &AppHandle) -> Result<(), String> {
    let Some(boards) = app.try_state::<Boards>() else {
        return Ok(());
    };
    let _guard = boards.lock.lock().unwrap_or_else(|e| e.into_inner());
    let forgotten = vault_key::delete(app, &boards.key);
    match std::fs::remove_dir_all(&boards.dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(error()),
        _ => forgotten,
    }
}

pub fn reveal(
    app: &AppHandle,
    scope: &Scope,
    origin: &papeo_core::communication::Origin,
) -> Result<crate::state::Snapshot, String> {
    use papeo_core::communication::Origin;
    let id = &scope.id;
    let verify = || -> Result<(), String> {
        let s = service(app, scope)?;
        let reader = app.state::<AppState>().lock().reader(id);
        match origin {
            Origin::Talk { room, .. } if reader && s.talk_reader() => {
                crate::talk::check_token(room)
            }
            Origin::Whatsapp { chat, .. }
                if reader && s.wa_reader() && crate::whatsapp::public_chat(app, id, chat) =>
            {
                Ok(())
            }
            _ => Err(tr("Conversa não encontrada.").into()),
        }
    };
    verify()?;
    let snap = crate::webviews::activate(app, Some(id.clone()))?;
    verify()?;
    let target = if snap
        .services
        .iter()
        .any(|s| &s.service.id == id && s.detached)
    {
        format!("{}{id}", crate::detach::READER_PREFIX)
    } else {
        UI_WEBVIEW.to_owned()
    };
    let (event, data) = match origin {
        Origin::Whatsapp { chat, message } => (
            crate::whatsapp::REVEAL_EVENT,
            serde_json::json!({"id":id,"chat":chat,"message":message,"owner":scope}),
        ),
        Origin::Talk { room, message } => (
            crate::talk::REVEAL_EVENT,
            serde_json::json!({"id":id,"token":room,"message":message,"owner":scope}),
        ),
        _ => return Err(tr("Conversa não encontrada.").into()),
    };
    app.emit_to(target.as_str(), event, data)
        .map_err(|e| e.to_string())?;
    Ok(snap)
}

/// Não envia o corpo, os destinatários ou os anexos à central.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    waiting: Vec<crate::outbox::WaitingView>,
    scheduled: Vec<crate::scheduled::ScheduledView>,
    returned: Vec<ReviewItem>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ReviewItem {
    hold_id: String,
    subject: String,
    maybe_sent: bool,
    failed: bool,
}
pub fn review(app: &AppHandle, scope: &Scope) -> Result<Review, String> {
    let id = &scope.id;
    if service(app, scope)?.mail.is_none() {
        return Err(tr("Conta inválida.").into());
    }
    let waiting = crate::outbox::waiting(app, id)?;
    let mut scheduled = crate::scheduled::list(app, id)?;
    for row in &mut scheduled {
        row.to.clear();
        row.error = None;
    }
    let returned = crate::outbox::unsent(app, id)?
        .into_iter()
        .map(|row| ReviewItem {
            hold_id: row.hold_id,
            subject: row.draft.subject,
            maybe_sent: row.maybe_sent,
            failed: row.error.is_some(),
        })
        .collect();
    service(app, scope)?;
    Ok(Review {
        waiting,
        scheduled,
        returned,
    })
}

fn workspace_pane(inner: &crate::state::Inner, pane: &Scope) -> bool {
    !inner.detached.contains(&pane.id) && check_scope(inner, pane).is_ok()
}

/// O conjunto inteiro é validado de novo antes da única mudança visível.
fn validate_workspace(inner: &crate::state::Inner, scopes: &[Scope]) -> Result<(), String> {
    if !(2..=3).contains(&scopes.len())
        || scopes.iter().enumerate().any(|(i, scope)| {
            !workspace_pane(inner, scope) || scopes[..i].iter().any(|other| other.id == scope.id)
        })
    {
        return Err(tr("Conta inválida.").into());
    }
    Ok(())
}

fn unavailable() -> String {
    tr("Não foi possível abrir todos os painéis. A divisão anterior foi mantida.").into()
}

fn commit_workspace(
    inner: &mut crate::state::Inner,
    scopes: &[Scope],
    vertical: bool,
    ready: impl Fn(&str) -> bool,
) -> Result<(), String> {
    use crate::state::{Split, SplitDir};
    validate_workspace(inner, scopes)?;
    if scopes.iter().any(|p| !inner.reader(&p.id) && !ready(&p.id)) {
        return Err(unavailable());
    }
    let now = std::time::Instant::now();
    if let Some(prev) = inner.active.replace(scopes[0].id.clone()) {
        inner.last_used.insert(prev, now);
    }
    for scope in scopes {
        inner.last_used.insert(scope.id.clone(), now);
        if let Some(health) = inner.health.get_mut(&scope.id) {
            health.grace();
        }
    }
    let dir = if vertical {
        SplitDir::Rows
    } else {
        SplitDir::Columns
    };
    inner.split = Some(Split::new(
        dir,
        scopes.iter().map(|s| s.id.clone()).collect(),
        &[],
    ));
    Ok(())
}

pub fn workspace(
    app: &AppHandle,
    scopes: &[Scope],
    vertical: bool,
) -> Result<crate::state::Snapshot, String> {
    let state = app.state::<AppState>();
    let (active, split, mode) = {
        let inner = state.lock();
        validate_workspace(&inner, scopes)?;
        (
            inner.active.clone(),
            inner.split.clone(),
            inner.current_mode(),
        )
    };
    let unchanged = |inner: &crate::state::Inner| {
        inner.active == active && inner.split == split && inner.current_mode() == mode
    };
    let mut opened = Vec::new();
    let mut prepare = || -> Result<(), String> {
        for scope in scopes {
            {
                let inner = state.lock();
                validate_workspace(&inner, scopes)?;
                if !unchanged(&inner) {
                    return Err(unavailable());
                }
                if inner.reader(&scope.id) || app.get_webview(&scope.id).is_some() {
                    continue;
                }
            }
            // add_child aguarda a thread principal. A seleção original segue
            // intacta e o site nasce fora da área visível, sem lock do estado.
            let at = crate::webviews::load_hidden_if(app, &scope.id, |inner, s| {
                unchanged(inner)
                    && !inner.reader(&scope.id)
                    && !inner.detached.contains(&scope.id)
                    && scope.permits(s, inner.locked, inner.current_mode().allows(s.context))
            })
            .ok_or_else(unavailable)?;
            opened.push((scope, at));
        }
        let mut inner = state.lock();
        if !unchanged(&inner) {
            return Err(unavailable());
        }
        // Uma webview com perfil ainda em verificação não está pronta.
        let ready: Vec<_> = scopes
            .iter()
            .filter(|s| inner.health.contains_key(&s.id) && app.get_webview(&s.id).is_some())
            .map(|s| s.id.as_str())
            .collect();
        commit_workspace(&mut inner, scopes, vertical, |id| ready.contains(&id))
    };
    if let Err(err) = prepare() {
        for (scope, at) in opened {
            crate::webviews::discard_prepared(app, scope, at);
        }
        crate::webviews::apply_layout(app);
        crate::state::publish(app);
        return Err(err);
    }
    crate::webviews::apply_layout(app);
    crate::webviews::focus_active(app);
    Ok(crate::state::publish(app))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Inner, Split, SplitDir};
    use papeo_core::{Config, ServiceKind};

    #[test]
    fn workspace_failure_or_session_change_does_not_replace_any_pane() {
        let services: Vec<_> = (0..3)
            .map(|_| Service::new(ServiceKind::Discord, None, None).unwrap())
            .collect();
        let scopes: Vec<_> = services.iter().map(Scope::of).collect();
        let mut inner = Inner::new(Config {
            services,
            ..Config::default()
        });
        inner.active = Some(scopes[2].id.clone());
        inner.split = Some(Split::new(
            SplitDir::Rows,
            vec![scopes[2].id.clone(), scopes[1].id.clone()],
            &[0.4],
        ));
        let before = (inner.active.clone(), inner.split.clone());
        assert!(commit_workspace(&mut inner, &scopes, false, |id| id != scopes[1].id).is_err());
        assert_eq!(before, (inner.active.clone(), inner.split.clone()));
        assert!(workspace_pane(&inner, &scopes[1]));
        inner.detached.insert(scopes[1].id.clone());
        assert!(!workspace_pane(&inner, &scopes[1]));
        assert!(commit_workspace(&mut inner, &scopes, false, |_| true).is_err());
        assert_eq!(before, (inner.active.clone(), inner.split.clone()));
        inner.detached.clear();
        let mut stale = scopes.clone();
        stale[2].session.push('b');
        assert!(commit_workspace(&mut inner, &stale, false, |_| true).is_err());
        assert_eq!(before, (inner.active.clone(), inner.split.clone()));
        commit_workspace(&mut inner, &scopes, false, |_| true).unwrap();
        assert_eq!(inner.active.as_ref(), Some(&scopes[0].id));
        assert_eq!(inner.split.unwrap().panes.len(), 3);
    }
}
