//! Proteção da cópia gravada (spec 46 R15–R18): manter a do original, tirar
//! ou proteger com senha nova, sempre AES-256 (V5, revisão 6).

use super::{pages, EditError};
use crate::document::Document;
use crate::protection::{self, Password, Permissions, Protection};
use lopdf::encryption::crypt_filters::{Aes256CryptFilter, CryptFilter};
use lopdf::{EncryptionState, EncryptionVersion};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use zeroize::Zeroizing;

/// Bytes de uma senha nova em UTF-8 (o PDF 2.0 usa até 127).
pub const MAX_PASSWORD: usize = 127;

/// Proteção da cópia.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum Protect {
    /// A do arquivo montado (a do original; sem proteção, sem).
    #[default]
    Keep,
    /// Sem proteção (R18): só com o documento liberado como dono.
    None,
    /// Senha nova, AES-256 (R16). `user` vazia: abre sem senha; `owner`
    /// vazia: a mesma de `user` (só sem restrições).
    New {
        #[serde(default)]
        user: Password,
        #[serde(default)]
        owner: Password,
        permissions: Permissions,
    },
    /// A mesma proteção (as duas senhas e as permissões) refeita em AES-256:
    /// para arquivos RC4 ou AES-128 liberados como dono.
    Upgrade,
}

impl Protect {
    /// A cópia sai com outra proteção que a do documento `current` (`None`:
    /// sem proteção). `Keep`, "sem proteção" de um PDF sem proteção e
    /// "atualizar" do que já é AES-256 (ou não tem proteção) não mudam nada:
    /// a janela continua com o mesmo trabalhador e o mesmo histórico.
    pub fn changes(&self, current: Option<&Protection>) -> bool {
        match self {
            Protect::Keep => false,
            Protect::None => current.is_some(),
            Protect::Upgrade => current.is_some_and(|p| p.algorithm != "aes-256"),
            Protect::New { .. } => true,
        }
    }
}

/// Aplica `protect` a `bytes`, um arquivo montado a partir de `from` (com a
/// mesma senha e proteção dele). Tirar ou trocar a proteção de um PDF
/// protegido pede `from` liberado como dono (R18).
pub fn apply(from: &Document, bytes: Vec<u8>, protect: &Protect) -> Result<Vec<u8>, EditError> {
    if !protect.changes(from.protection()) {
        return Ok(bytes);
    }
    if !from.protection().is_none_or(|p| p.owner) {
        return Err(EditError::OwnerRequired);
    }
    match protect {
        Protect::Keep => Ok(bytes),
        Protect::None => strip(from, bytes),
        Protect::New {
            user,
            owner,
            permissions,
        } => protect_new(from, &bytes, user, owner, *permissions),
        Protect::Upgrade => {
            // A senha de abertura sai do `/O` e precisa abrir o original
            // como a digitada (senão a cópia teria outra senha); a de dono
            // igual à de abertura com restrições não vira proteção nova.
            if let Some(why) = from.protection().and_then(|p| p.upgrade_blocked.as_deref()) {
                return Err(EditError::UpgradeBlocked(blocked_code(why)));
            }
            let user = protection::user_password(from.bytes(), from.password().as_str())
                .ok_or(EditError::UpgradeBlocked("password"))?;
            let permissions = from
                .protection()
                .map_or(Permissions::ALL, |p| p.permissions);
            protect_new(from, &bytes, &user, from.password(), permissions).map_err(|e| match e {
                // SASLprep recusou a senha tirada do `/O`.
                EditError::Invalid(_) => EditError::UpgradeBlocked("password"),
                other => other,
            })
        }
    }
}

fn blocked_code(why: &str) -> &'static str {
    if why == "samePassword" {
        "samePassword"
    } else {
        "password"
    }
}

/// `bytes` (montado a partir de `from`) sem proteção, conferido. Quem chama
/// decide se pode (dono, R18; juntar, R20).
pub(crate) fn strip(from: &Document, bytes: Vec<u8>) -> Result<Vec<u8>, EditError> {
    let d = load(&bytes, from.password())?;
    let pages = d.get_pages().len();
    let out = pages::save_with(d, None)?;
    check(&out, &Password::default(), pages, None)?;
    Ok(out)
}

fn protect_new(
    from: &Document,
    bytes: &[u8],
    user: &Password,
    owner: &Password,
    permissions: Permissions,
) -> Result<Vec<u8>, EditError> {
    if user.as_str().len() > MAX_PASSWORD || owner.as_str().len() > MAX_PASSWORD {
        return Err(EditError::Invalid("password"));
    }
    if user.is_empty() && owner.is_empty() {
        return Err(EditError::Invalid("password"));
    }
    // Restringir sem senha de dono (ou com a mesma de abertura) deixaria
    // quem abre com liberar tudo (R16).
    if !permissions.is_all() && (owner.is_empty() || owner == user) {
        return Err(EditError::Invalid("owner password"));
    }
    let owner = if owner.is_empty() { user } else { owner };
    let mut d = load(bytes, from.password())?;
    ensure_id(&mut d)?;
    let pages = d.get_pages().len();
    let mut key = Zeroizing::new([0u8; 32]);
    getrandom::fill(key.as_mut_slice()).map_err(|_| EditError::Verify("random".into()))?;
    let mut filters: BTreeMap<Vec<u8>, Arc<dyn CryptFilter>> = BTreeMap::new();
    filters.insert(b"StdCF".to_vec(), Arc::new(Aes256CryptFilter));
    let state = EncryptionState::try_from(EncryptionVersion::V5 {
        encrypt_metadata: true,
        crypt_filters: filters,
        file_encryption_key: key.as_slice(),
        stream_filter: b"StdCF".to_vec(),
        string_filter: b"StdCF".to_vec(),
        owner_password: owner.as_str(),
        user_password: user.as_str(),
        permissions: permissions.to_lopdf(),
    })
    .map_err(|_| EditError::Invalid("password"))?;
    let out = pages::save_with(d, Some(&state))?;
    // Abre com a senha nova, como AES-256 (R13, R16).
    let opener = if user.is_empty() { owner } else { user };
    check(&out, opener, pages, Some("aes-256"))?;
    Ok(out)
}

/// O arquivo cifrado precisa do `/ID` no trailer (ISO 32000, 7.5.5): sem
/// ele, ou inválido, entra um aleatório de 16 bytes, igual nas duas partes.
fn ensure_id(d: &mut lopdf::Document) -> Result<(), EditError> {
    let valid = d
        .trailer
        .get(b"ID")
        .and_then(|o| o.as_array())
        .is_ok_and(|a| a.len() == 2 && a.iter().all(|x| x.as_str().is_ok_and(|s| !s.is_empty())));
    if valid {
        return Ok(());
    }
    let mut id = [0u8; 16];
    getrandom::fill(&mut id).map_err(|_| EditError::Verify("random".into()))?;
    let part = || lopdf::Object::String(id.to_vec(), lopdf::StringFormat::Hexadecimal);
    d.trailer
        .set("ID", lopdf::Object::Array(vec![part(), part()]));
    Ok(())
}

/// O `lopdf` com `bytes` decifrado por `password`.
fn load(bytes: &[u8], password: &Password) -> Result<lopdf::Document, EditError> {
    let options = if password.is_empty() {
        lopdf::LoadOptions::default()
    } else {
        lopdf::LoadOptions::with_password(password.as_str())
    };
    let d = lopdf::Document::load_mem_with_options(bytes, options)
        .map_err(|_| EditError::Unsupported)?;
    if d.trailer.has(b"Encrypt") {
        return Err(EditError::Unsupported);
    }
    Ok(d)
}

/// Releitura antes de devolver (R13): abre com `password`, com `pages`
/// páginas e o algoritmo esperado (`None`: sem proteção).
fn check(
    out: &[u8],
    password: &Password,
    pages: usize,
    algorithm: Option<&str>,
) -> Result<(), EditError> {
    let doc = Document::open_with_password(out.to_vec(), password)
        .map_err(|e| EditError::Verify(e.to_string()))?;
    if doc.page_count() != pages {
        return Err(EditError::Verify(format!(
            "{} pages instead of {pages}",
            doc.page_count()
        )));
    }
    if doc.protection().map(|p| p.algorithm.as_str()) != algorithm {
        return Err(EditError::Verify("protection".into()));
    }
    Ok(())
}
