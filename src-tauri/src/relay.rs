//! SMTP manual. A senha de leitura nunca é usada para testar um servidor
//! escolhido pela pessoa. Um perfil completo, preso à conta, vive no cofre.
use crate::secrets::{self, Saved};
use crate::state::AppState;
use papeo_core::communication::Scope;
use papeo_core::i18n::tr;
use papeo_core::mail::{check_secret, MailAccount, MailAuth, Relay};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

static WRITE: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Login {
    session: String,
    pub relay: Relay,
    pub password: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    automatic: Relay,
    custom: Option<Relay>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum Action {
    View,
    Automatic,
    Test {
        relay: Option<Relay>,
        password: Option<String>,
    },
    Save {
        relay: Relay,
        password: Option<String>,
    },
}

fn key(id: &str) -> String {
    format!("smtp-{id}")
}
fn mismatch() -> String {
    tr("A conta de envio mudou. Confira o SMTP antes de continuar.").into()
}

fn read(
    app: &AppHandle,
    id: &str,
    a: &MailAccount,
    session: &str,
) -> Result<Option<Login>, String> {
    let Some(value) = secrets::read_checked(app, &key(id))? else {
        return Ok(None);
    };
    if a.auth != MailAuth::Password || !value.matches(a) {
        return Err(mismatch());
    }
    let mut login: Login = serde_json::from_str(&value.secret).map_err(|_| mismatch())?;
    if login.session != session {
        return Err(mismatch());
    }
    login.relay = login.relay.sanitized()?;
    check_secret(&login.password)?;
    Ok(Some(login))
}

fn login(app: &AppHandle, id: &str, a: &MailAccount) -> Result<Option<Login>, String> {
    let session = {
        let state = app.state::<AppState>();
        let inner = state.lock();
        let s = inner.service(id)?;
        if s.mail.as_ref().is_none_or(|b| {
            b.host != a.host || b.port != a.port || b.user != a.user || b.auth != a.auth
        }) {
            return Err(mismatch());
        }
        s.session.clone()
    };
    read(app, id, a, &session)
}

/// Uma falha temporária do cofre não é remoção da conta. O chamador
/// preserva o item e nunca tenta o servidor automático por esse motivo.
pub fn fingerprint(app: &AppHandle, id: &str) -> Result<String, String> {
    let a = app
        .state::<AppState>()
        .lock()
        .service(id)?
        .mail
        .clone()
        .ok_or_else(|| tr("Esta conta não tem o e-mail por IMAP configurado.").to_owned())?;
    let custom = if a.auth == MailAuth::Password {
        login(app, id, &a)?
    } else {
        None
    };
    sender_key(&a, custom.as_ref()).ok_or_else(mismatch)
}

// A sondagem de conectividade e o envio precisam usar o mesmo destino.
// O host personalizado só é aceito com a credencial do próprio perfil.
pub fn resolve(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    expected: Option<&str>,
) -> Result<(papeo_core::mail::SmtpServer, Option<Login>), String> {
    let custom = if account.auth == MailAuth::Microsoft {
        None
    } else {
        login(app, id, account)?
    };
    if expected.is_some() && sender_key(account, custom.as_ref()).as_deref() != expected {
        return Err(mismatch());
    }
    let server = match &custom {
        Some(profile) => profile.relay.server(),
        None => crate::mailbox::smtp_of(account),
    };
    Ok((server, custom))
}

fn sender_key(a: &MailAccount, login: Option<&Login>) -> Option<String> {
    let base = crate::mail_cache::owner(a);
    match login {
        None => Some(base),
        Some(login) => Some(format!(
            "{}|{}",
            base,
            serde_json::to_string(&login.relay).ok()?
        )),
    }
}

pub fn forget(app: &AppHandle, id: &str) -> Result<(), String> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    secrets::delete(app, &key(id))
}

pub fn settings(app: &AppHandle, scope: &Scope, action: Action) -> Result<View, String> {
    let s = crate::communication::service(app, scope)?;
    let a = s
        .mail
        .filter(|a| a.auth == MailAuth::Password)
        .ok_or_else(mismatch)?;
    let automatic = Relay::default_for(&a);
    let id = &scope.id;
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(action, Action::Automatic) {
        crate::communication::service(app, scope)?;
        secrets::delete(app, &key(id))?;
        return Ok(View {
            automatic,
            custom: None,
        });
    }
    let old = read(app, id, &a, &scope.session)?;
    let custom = old.as_ref().map(|v| v.relay.clone());
    let save = matches!(action, Action::Save { .. });
    let (relay, password) = match action {
        Action::View => return Ok(View { automatic, custom }),
        Action::Test { relay: None, .. } => {
            // O servidor padrão vem apenas da configuração validada da conta.
            let saved = secrets::read_checked(app, id)?
                .filter(|v| v.matches(&a))
                .ok_or(tr("Informe a senha."))?;
            drop(_guard);
            crate::mailbox::test_login(&automatic, &a.login_secret(&saved.secret))?;
            crate::communication::service(app, scope)?;
            return Ok(View { automatic, custom });
        }
        Action::Test {
            relay: Some(v),
            password,
        }
        | Action::Save { relay: v, password } => (v.sanitized()?, password),
        Action::Automatic => unreachable!(),
    };
    let password = password
        .filter(|p| !p.is_empty())
        .or_else(|| old.filter(|v| v.relay == relay).map(|v| v.password))
        .ok_or(tr("Digite a senha do SMTP para este servidor e usuário."))?;
    check_secret(&password)?;
    // Nunca segurar o lock do cofre nem o de configurações durante a rede.
    if !save {
        drop(_guard);
        crate::mailbox::test_login(&relay, &password)?;
        crate::communication::service(app, scope)?;
        return Ok(View { automatic, custom });
    }
    crate::communication::service(app, scope)?;
    let login = Login {
        session: scope.session.clone(),
        relay: relay.clone(),
        password,
    };
    let entry = Saved {
        host: a.host,
        port: a.port,
        user: a.user,
        secret: serde_json::to_string(&login).map_err(|_| mismatch())?,
    };
    secrets::write(app, &key(id), &entry)?;
    if let Err(e) = crate::communication::service(app, scope) {
        let _ = secrets::delete(app, &key(id));
        return Err(e);
    }
    Ok(View {
        automatic,
        custom: Some(relay),
    })
}
