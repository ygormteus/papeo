//! Criar, renomear, excluir e esvaziar pastas do e-mail (spec 73). O núcleo
//! (`papeo_core::mailbox::manage`) confere tudo no servidor; aqui ficam as
//! regras, a central e as cópias deste computador.
use crate::mailbox::{blocking, scoped_account, with_scoped_reader};
use crate::state::AppState;
use papeo_core::communication::Scope;
use papeo_core::i18n::{tr, trf};
use papeo_core::mailbox::{Emptying, Renamed};
use serde::Serialize;
use tauri::{AppHandle, Manager};

/// O que muda para quem renomeou.
#[derive(Serialize)]
pub struct Moved {
    pub path: String,
    /// A pasta mudou, mas algo que apontava para ela não acompanhou.
    pub notice: Option<String>,
}

pub async fn create(
    app: AppHandle,
    scope: Scope,
    parent: Option<String>,
    name: String,
) -> Result<String, String> {
    blocking(move || {
        with_scoped_reader(&app, &scope, |r, _, _| {
            r.create_folder(parent.as_deref(), &name)
        })
    })
    .await
}

/// As cópias locais de uma pasta que saiu ou mudou de nome (R7).
fn drop_local(app: &AppHandle, id: &str, folder: &str) {
    crate::mail_cache::drop_list(app, id, folder);
    crate::mail_offline::drop_folder(app, id, folder);
}

pub async fn rename(
    app: AppHandle,
    scope: Scope,
    folder: String,
    name: String,
) -> Result<Moved, String> {
    blocking(move || {
        let (mut before, mut asked) = (Vec::new(), None);
        // Fora do resultado: com o Papeo bloqueado no meio da chamada, a
        // pasta já mudou, e as regras precisam acompanhar.
        let mut done = None;
        let result = with_scoped_reader(&app, &scope, |r, _, last| {
            before = r.folders(false)?;
            let renamed = r.rename_folder(&folder, &name, &mut asked)?;
            *last = None;
            // Com a conexão presa: uma rodada das regras no meio usaria o
            // nome antigo e pularia a mensagem.
            let rules = follow_rules(&app, &scope, &renamed);
            done = Some((renamed, rules));
            Ok(())
        });
        // A resposta pode ter se perdido depois de o servidor renomear (R8).
        if let (Err(_), None, Some(asked)) = (&result, &done, &asked) {
            let checked = with_scoped_reader(&app, &scope, |r, _, last| {
                if r.was_renamed(asked)? {
                    *last = None;
                    done = Some((asked.clone(), follow_rules(&app, &scope, asked)));
                }
                Ok(())
            });
            if checked.is_err() && done.is_none() {
                return Err(tr("A conexão caiu, e não deu para saber se a pasta mudou de nome. Se mudou, confira as regras que levam a ela.").into());
            }
        }
        let Some((renamed, rules)) = done else {
            return Err(result.err().unwrap_or_default());
        };
        if renamed.to == renamed.from {
            return Ok(Moved {
                path: renamed.to,
                notice: None,
            });
        }
        for f in before {
            if renamed.apply(&f.path).is_some() {
                drop_local(&app, &scope.id, &f.path);
            }
        }
        let board = crate::communication::automatic(&app, &scope, false, |_, board| {
            Ok(board.follow_folder(&renamed))
        });
        Ok(Moved {
            path: renamed.to,
            notice: rules.and(board.map(|_| ())).err().map(|e| {
                trf(
                    "A pasta mudou de nome, mas nem todas as regras e pendências acompanharam: {erro}",
                    &[("erro", &e)],
                )
            }),
        })
    })
    .await
}

/// Confere só a identidade da conta: vale também com o Papeo bloqueado ou a
/// conta fora do modo, porque a pasta já mudou no servidor.
fn follow_rules(app: &AppHandle, scope: &Scope, renamed: &Renamed) -> Result<(), String> {
    if renamed.to == renamed.from {
        return Ok(());
    }
    let state = app.state::<AppState>();
    let touches = {
        let inner = state.lock();
        let s = inner.service(&scope.id)?;
        if *scope != Scope::of(s) {
            return Err(tr("Conta inválida.").into());
        }
        let mail = s.mail.as_ref();
        mail.is_some_and(|m| m.rules.iter().any(|r| renamed.apply(&r.folder).is_some()))
    };
    if !touches {
        return Ok(());
    }
    state.update(|inner| {
        let s = inner.service_mut(&scope.id)?;
        if *scope != Scope::of(s) {
            return Err(tr("Conta inválida.").into());
        }
        if let Some(mail) = s.mail.as_mut() {
            papeo_core::mail_rules::follow_folder(&mut mail.rules, renamed);
        }
        Ok(())
    })?;
    crate::mail_rules::changed(app, &scope.id, false);
    Ok(())
}

/// A pasta é destino de uma regra desta conta (R5)?
fn has_rule(app: &AppHandle, scope: &Scope, folder: &str) -> Result<bool, String> {
    Ok(scoped_account(app, scope)?
        .rules
        .iter()
        .any(|r| r.folder == folder))
}

pub async fn delete(app: AppHandle, scope: Scope, folder: String) -> Result<(), String> {
    blocking(move || {
        if has_rule(&app, &scope, &folder)? {
            return Err(tr(
                "Uma regra leva e-mails para esta pasta. Mude ou exclua a regra antes.",
            )
            .into());
        }
        let mut touched = false;
        let result = with_scoped_reader(&app, &scope, |r, _, last| {
            *last = None;
            r.delete_folder(&folder, &mut touched)
        });
        // Também na falha, se parte das mensagens pode ter saído dela. Sem
        // rede, as cópias ficam: são o que resta para ler.
        if touched {
            drop_local(&app, &scope.id, &folder);
        }
        result
    })
    .await
}

/// Sem `seen`: conta o que sairia, sem mudar nada. Com ele: apaga para
/// sempre exatamente o que a pessoa viu na pergunta (R6).
pub async fn empty(
    app: AppHandle,
    scope: Scope,
    folder: String,
    seen: Option<Emptying>,
) -> Result<Emptying, String> {
    blocking(move || {
        let Some(seen) = seen else {
            return with_scoped_reader(&app, &scope, |r, _, _| r.emptying(&folder));
        };
        let mut touched = false;
        let result = with_scoped_reader(&app, &scope, |r, _, last| {
            *last = None;
            r.empty_folder(&folder, &seen, &mut touched)
        });
        if touched {
            drop_local(&app, &scope.id, &folder);
        }
        result.map(|()| seen)
    })
    .await
}
