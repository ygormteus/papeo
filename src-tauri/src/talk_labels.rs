//! Etiquetas em mensagens do leitor do Talk (spec 60): o livro de cada conta
//! na memória, as guardas de conta e as limpezas. O formato, os limites e o
//! que o servidor diz das mensagens ficam em `papeo_core::talk_labels`.
//!
//! Um mutex só cobre ler, mudar e gravar. A conta (sessão, servidor e
//! usuário) é lida do `AppState` dentro dele, por um instante, e conferida
//! de novo depois de gravar. Quem limpa (`forget`, `prune`, `drop_all`)
//! nunca chama com o `AppState::lock()` na mão.

use crate::state::AppState;
use papeo_core::i18n::{tr, trf};
use papeo_core::talk::TalkAccount;
use papeo_core::talk_labels::{observe, Book, Kept, Label, LabelError, Owner, DIR};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use tauri::{AppHandle, Manager};

struct Held {
    session: String,
    book: Book,
}

/// O livro de etiquetas de cada conta do Talk, pelo id do serviço.
#[derive(Default)]
pub struct TalkLabels(Mutex<HashMap<String, Held>>);

/// De qual conta e em que pasta são as etiquetas de um serviço agora.
#[derive(PartialEq, Eq)]
struct Ctx {
    session: String,
    owner: Owner,
    dir: PathBuf,
}

pub(crate) fn owner_of(account: &TalkAccount) -> Owner {
    Owner {
        server: account.server.clone(),
        // Conta gravada antes de haver o id: vale o nome de login.
        uid: if account.uid.is_empty() {
            account.user.clone()
        } else {
            account.uid.clone()
        },
    }
}

/// A conta do serviço agora. `unlocked`: recusa com o app bloqueado (R9);
/// sem isso, só diz de quem é a pasta (para conferir depois de gravar).
fn ctx(app: &AppHandle, id: &str, unlocked: bool) -> Result<Ctx, String> {
    let state = app.state::<AppState>();
    let inner = state.lock();
    if unlocked && inner.locked {
        return Err(tr("Desbloqueie o Papeo primeiro.").into());
    }
    let service = inner.service(id)?;
    let account = service
        .talk
        .as_ref()
        .ok_or(tr("Conecte o Talk primeiro."))?;
    // Só o formato gerado pelo app: vira nome de pasta.
    if !papeo_core::is_session_id(&service.session) {
        return Err(tr("Serviço não encontrado.").into());
    }
    Ok(Ctx {
        dir: state.sessions_dir.join(&service.session).join(DIR),
        session: service.session.clone(),
        owner: owner_of(account),
    })
}

fn message(e: LabelError) -> String {
    match e {
        LabelError::NotAllowed => tr("Esta mensagem não pode receber etiqueta."),
        LabelError::Full => tr("Limite de 500 etiquetas nesta conta. Tire alguma para pôr outra."),
        LabelError::NoName => tr("Dê um nome à etiqueta."),
        LabelError::Newer => {
            tr("As etiquetas desta conta foram gravadas por um Papeo mais novo. Atualize o Papeo.")
        }
        LabelError::Unreadable => {
            tr("Não deu para ler as etiquetas desta conta. Feche o Papeo e abra de novo.")
        }
    }
    .into()
}

fn lock(labels: &TalkLabels) -> MutexGuard<'_, HashMap<String, Held>> {
    labels.0.lock().unwrap_or_else(|e| e.into_inner())
}

/// Roda `change` no livro da conta e grava se ele disser que mudou.
/// `only`: a conta de quem pede; se a conectada já for outra, nada é feito.
fn with_book<R>(
    app: &AppHandle,
    id: &str,
    only: Option<&Owner>,
    change: impl FnOnce(&mut Book) -> Result<(R, bool), LabelError>,
) -> Result<R, String> {
    let labels = app.state::<TalkLabels>();
    let mut held = lock(&labels);
    let wipes = crate::lock::wipes();
    let now = match ctx(app, id, true) {
        Ok(now) => now,
        Err(e) => {
            // Bloqueado ou sem a conta: nada dela fica na memória.
            held.remove(id);
            return Err(e);
        }
    };
    if only.is_some_and(|o| *o != now.owner) {
        return Err(tr("Conecte o Talk de novo neste computador.").into());
    }
    let cached = held
        .get(id)
        .is_some_and(|h| h.session == now.session && *h.book.owner() == now.owner);
    if !cached {
        held.insert(
            id.to_owned(),
            Held {
                session: now.session.clone(),
                book: Book::load(&now.dir, &now.owner),
            },
        );
    }
    let book = &mut held.get_mut(id).expect("recém-posto").book;
    let (out, dirty) = match change(book) {
        Ok(done) => done,
        Err(e) => return Err(message(e)),
    };
    let saved = if dirty { book.save(&now.dir) } else { Ok(()) };
    // A conta saiu, mudou ou foi limpa no meio ("Esqueci o PIN"): o que
    // este pedido gravou sai, e a memória não fica com a conta antiga.
    // Só bloquear o app no meio não é mudar de conta: o gravado fica.
    let after = ctx(app, id, false).ok();
    if crate::lock::wipes() != wipes || after.as_ref() != Some(&now) {
        held.remove(id);
        if dirty {
            let _ = std::fs::remove_dir_all(&now.dir);
            // A sessão já não é a da conta: a pasta dela, recriada por esta
            // gravação depois da limpeza, sai se ficou vazia.
            if after.is_none_or(|a| a.session != now.session) {
                if let Some(session) = now.dir.parent() {
                    let _ = std::fs::remove_dir(session);
                }
            }
        }
        return Err(tr("A conta mudou no meio. Tente de novo.").into());
    }
    if let Err(e) = saved {
        // A memória ficou à frente do disco: relê na próxima vez.
        held.remove(id);
        return Err(trf(
            "Não deu para gravar a etiqueta ({erro}).",
            &[("erro", &papeo_core::clip(&e, 200))],
        ));
    }
    Ok(out)
}

/// Todas as etiquetas da conta, das postas por último para as primeiras.
pub fn list(app: &AppHandle, id: &str) -> Result<Vec<Label>, String> {
    with_book(app, id, None, |book| Ok((book.labels(), false)))
}

/// Põe ou muda a etiqueta de uma mensagem (R1, R2) e devolve a lista.
pub fn set(
    app: &AppHandle,
    id: &str,
    room: &str,
    room_name: &str,
    name: &str,
    note: &str,
    msg: &Kept,
) -> Result<Vec<Label>, String> {
    let now = crate::state::now_secs() as i64;
    with_book(app, id, None, |book| {
        book.set(room, room_name, name, note, msg, now)?;
        Ok((book.labels(), true))
    })
}

/// Tira a etiqueta de uma mensagem e devolve a lista.
pub fn remove(app: &AppHandle, id: &str, room: &str, msg: i64) -> Result<Vec<Label>, String> {
    with_book(app, id, None, |book| {
        let had = book.remove(room, msg)?;
        Ok((book.labels(), had))
    })
}

/// O servidor respondeu com mensagens de `room` para a conta `account`
/// (R6): a etiquetada que foi apagada perde a cópia, a editada a atualiza.
/// Melhor esforço: falha aqui não atrapalha a conversa.
pub fn seen(app: &AppHandle, id: &str, room: &str, data: &Value, account: &TalkAccount) {
    let _ = with_book(app, id, Some(&owner_of(account)), |book| {
        if !book.has_room(room) {
            return Ok(((), false));
        }
        let changed = book.sync(room, &observe(data, &account.uid));
        Ok(((), changed))
    });
}

/// Sair da conta do Talk (R7): as etiquetas somem da memória e do disco.
/// Chamar depois de a conta sair do estado, sem o lock do estado na mão.
pub fn forget(app: &AppHandle, id: &str) {
    let labels = app.state::<TalkLabels>();
    let mut held = lock(&labels);
    held.remove(id);
    // Lido com o mutex das etiquetas na mão: quem grava também o segura,
    // então a pasta apagada é a da conta que saiu. Se outra conta já
    // tiver entrado, a pasta fica (o arquivo de outro dono sai ao ser lido).
    let state = app.state::<AppState>();
    let dir = {
        let inner = state.lock();
        inner
            .service(id)
            .ok()
            .filter(|s| s.talk.is_none() && papeo_core::is_session_id(&s.session))
            .map(|s| state.sessions_dir.join(&s.session).join(DIR))
    };
    if let Some(dir) = dir {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A conta conectada passou a ser outra (R7): o que a anterior deixou na
/// pasta sai agora, sem esperar a próxima leitura. `same`: é a mesma
/// pessoa, que só ganhou o id (conta gravada antes de ele existir) e era
/// este o dono; as etiquetas seguem com ela. Chamado pelo login, sem o
/// lock do estado na mão.
pub fn account_changed(app: &AppHandle, id: &str, same: Option<Owner>) {
    let labels = app.state::<TalkLabels>();
    let mut held = lock(&labels);
    let Ok(now) = ctx(app, id, false) else {
        held.remove(id);
        return;
    };
    // A conta nova já passou por aqui (leu e limpou o arquivo da outra): a
    // pasta é dela. Sai só o que a anterior tinha posto de lado e, se o
    // arquivo ficou bloqueado (mais novo ou ilegível, da anterior), tudo.
    let theirs = held
        .get(id)
        .filter(|h| h.session == now.session && *h.book.owner() == now.owner)
        .map(|h| h.book.is_blocked());
    match (theirs, same) {
        (Some(false), _) => {
            let _ = std::fs::remove_file(now.dir.join("labels.json.bad"));
        }
        (None, Some(was)) => {
            held.remove(id);
            let mut book = Book::load(&now.dir, &was);
            book.set_owner(now.owner.clone());
            let _ = book.save(&now.dir);
        }
        _ => {
            held.remove(id);
            let _ = std::fs::remove_dir_all(&now.dir);
        }
    }
}

/// Contas que saíram (removidas, sessão trocada, Talk desconectado): a
/// pasta sai com a sessão; aqui, a memória. Chamado a cada mudança de
/// contas (`talk::sync`), sem o lock do estado na mão. Com o mutex
/// ocupado (uma gravação em curso), fica para a próxima: quem usa o livro
/// confere a conta de qualquer jeito.
pub fn prune(app: &AppHandle) {
    let Some(labels) = app.try_state::<TalkLabels>() else {
        return;
    };
    let mut held = match labels.0.try_lock() {
        Ok(held) => held,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return,
    };
    let state = app.state::<AppState>();
    let inner = state.lock();
    held.retain(|id, h| {
        inner
            .service(id)
            .is_ok_and(|s| s.talk.is_some() && s.session == h.session)
    });
}

/// "Esqueci o PIN": nada das contas fica na memória.
pub fn drop_all(app: &AppHandle) {
    if let Some(labels) = app.try_state::<TalkLabels>() {
        lock(&labels).clear();
    }
}
