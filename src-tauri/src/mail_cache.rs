//! Lista do leitor guardada no disco (spec 27): um arquivo por conta em
//! `mail-cache/<id>.json`, cifrado e fora do backup. Lock
//! próprio, nunca junto de uma conexão de leitura; com ele seguro, o do
//! `AppState` pode ser pego por um instante (`has_mail`), nunca o contrário.

use crate::vault_key::{self, KeySource};
use papeo_core::mail::MailAccount;
use papeo_core::mail_cache::MailCache;
use papeo_core::mailbox::{Folder, Page};
use papeo_core::sync::SyncKey;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

pub struct MailCaches {
    dir: PathBuf,
    key: KeySource,
    /// Um ler-mudar-gravar por vez.
    lock: Mutex<()>,
}

pub fn init(app: &AppHandle, dir: PathBuf) {
    init_with(app, dir, KeySource::Vault("mail-cache-v1"));
}

#[cfg(feature = "selftest")]
pub fn init_test(app: &AppHandle, dir: PathBuf) {
    init_with(app, dir, KeySource::Memory(Mutex::new(None)));
}

fn init_with(app: &AppHandle, dir: PathBuf, key: KeySource) {
    app.manage(MailCaches {
        dir,
        key,
        lock: Mutex::new(()),
    });
}

/// Quem gravou: trocar usuário, servidor ou porta invalida o guardado.
pub(crate) fn owner(account: &MailAccount) -> String {
    format!("{}@{}:{}", account.user, account.host, account.port)
}

fn path(app: &AppHandle, id: &str) -> Option<PathBuf> {
    valid_id(id).then(|| app.state::<MailCaches>().dir.join(format!("{id}.json")))
}

/// O `id` vem só do formato gerado pelo app (`svc-` + hex); confere mesmo
/// assim, porque vira nome de arquivo ou pasta.
pub(crate) fn valid_id(id: &str) -> bool {
    id.len() <= 40
        && id
            .strip_prefix("svc-")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// A conta ainda usa o IMAP (o lock do estado só por um instante).
pub fn has_mail(app: &AppHandle, id: &str) -> bool {
    app.state::<crate::state::AppState>()
        .lock()
        .service(id)
        .is_ok_and(|s| s.mail.is_some())
}

/// A conta `id` ainda usa o IMAP com este dono (`owner`): uma gravação que
/// capturou a conta antes de trocar usuário, servidor ou porta não vale.
pub(crate) fn mail_owned_by(app: &AppHandle, id: &str, owner_now: &str) -> bool {
    app.state::<crate::state::AppState>()
        .lock()
        .service(id)
        .is_ok_and(|s| s.mail.as_ref().is_some_and(|a| owner(a) == owner_now))
}

/// Arquivos anteriores eram JSON em claro. Só um cache com versão e dono
/// válidos pode ser migrado. Um erro do cofre nunca autoriza gravar em claro.
fn read_cache(bytes: &[u8], key: &SyncKey, id: &str, owner: &str) -> Option<(MailCache, bool)> {
    let plain = vault_key::open_bytes(key, &format!("papeo/mail-cache/v1/{id}"), bytes);
    let cache = serde_json::from_slice::<MailCache>(plain.as_deref().unwrap_or(bytes)).ok()?;
    (cache.version == papeo_core::mail_cache::VERSION && cache.account == owner)
        .then_some((cache, plain.is_none()))
}

fn access(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    write: bool,
    f: impl FnOnce(&mut MailCache),
) -> Option<MailCache> {
    let path = path(app, id)?;
    let caches = app.state::<MailCaches>();
    let _lock = caches.lock.lock().unwrap_or_else(|e| e.into_inner());
    let who = owner(account);
    if !mail_owned_by(app, id, &who) {
        return None;
    }
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return None,
    };
    if !write && bytes.is_none() {
        return Some(MailCache::new(&who));
    }
    // Sem chave, um arquivo cifrado existente deve permanecer intacto.
    // Só a primeira gravação ou a migração de JSON podem criar a chave.
    let key = match vault_key::get(app, &caches.key, bytes.is_none()).ok()? {
        Some(key) => key,
        None => {
            // O envelope cifrado também é JSON. Valide o formato legado
            // completo e seu dono antes de criar uma chave para migrar.
            let old = serde_json::from_slice::<MailCache>(bytes.as_deref()?).ok()?;
            if old.version != papeo_core::mail_cache::VERSION || old.account != who {
                return None;
            }
            vault_key::get(app, &caches.key, true).ok()??
        }
    };
    let (mut cache, migrate) = match bytes {
        Some(data) => read_cache(&data, &key, id, &who)?,
        None => (MailCache::new(&who), false),
    };
    let before = write.then(|| cache.clone());
    f(&mut cache);
    if !mail_owned_by(app, id, &who) {
        return None;
    }
    if migrate || before.as_ref().is_some_and(|prior| prior != &cache) {
        let plain = serde_json::to_vec(&cache).ok()?;
        let body =
            vault_key::seal_bytes(&key, &format!("papeo/mail-cache/v1/{id}"), &plain).ok()?;
        if crate::secrets::write_private(&path, &body).is_err() {
            eprintln!("papeo: não deu para guardar a lista do e-mail");
        }
    }
    Some(cache)
}

fn update(app: &AppHandle, id: &str, account: &MailAccount, f: impl FnOnce(&mut MailCache)) {
    access(app, id, account, true, f);
}

pub fn put_folders(app: &AppHandle, id: &str, account: &MailAccount, folders: &[Folder]) {
    update(app, id, account, |c| c.set_folders(folders.to_vec()));
}

/// Pastas com os números de uma rodada de não lidas (spec 40, R7).
pub fn put_counts(app: &AppHandle, id: &str, account: &MailAccount, folders: &[Folder]) {
    update(app, id, account, |c| c.set_counts(folders.to_vec()));
}

pub fn put_list(app: &AppHandle, id: &str, account: &MailAccount, folder: &str, page: &Page) {
    update(app, id, account, |c| c.set_list(folder, page));
}

/// A lista guardada de `folder` deixou de valer (a pasta mudou no
/// servidor): sai do disco. Sem a conta configurada, nada a fazer.
pub fn drop_list(app: &AppHandle, id: &str, folder: &str) {
    let account = app
        .state::<crate::state::AppState>()
        .lock()
        .service(id)
        .ok()
        .and_then(|s| s.mail.clone());
    if let Some(account) = account {
        update(app, id, &account, |c| c.drop_list(folder));
    }
}

/// Ausência é uma lista vazia. Falhas de disco, formato, dono e cofre são
/// distintas de uma caixa sem mensagens e não autorizam sobrescrever o arquivo.
pub fn get(app: &AppHandle, id: &str, account: &MailAccount) -> Result<MailCache, String> {
    access(app, id, account, false, |_| {}).ok_or_else(|| {
        papeo_core::i18n::tr("Não foi possível ler a lista local. Verifique o disco e o cofre do sistema ou atualize a conta.").into()
    })
}

/// Conta removida ou sem o IMAP: o arquivo sai. `Err`: ficou no disco.
pub fn forget(app: &AppHandle, id: &str) -> Result<(), String> {
    let Some(path) = path(app, id) else {
        return Ok(());
    };
    let caches = app.state::<MailCaches>();
    let _lock = caches.lock.lock().unwrap_or_else(|e| e.into_inner());
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// "Esqueci o PIN": a pasta inteira (todas as contas) sai.
pub fn forget_all(app: &AppHandle) -> Result<(), String> {
    let Some(caches) = app.try_state::<MailCaches>() else {
        return Ok(());
    };
    let _lock = caches.lock.lock().unwrap_or_else(|e| e.into_inner());
    let key = vault_key::delete(app, &caches.key);
    match std::fs::remove_dir_all(&caches.dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_plain_list_and_rejects_another_account() {
        let key = SyncKey::from_bytes([7; 32]);
        let mut cache = MailCache::new("eu");
        cache.lists.push(papeo_core::mail_cache::CachedList {
            path: "INBOX".into(),
            ..Default::default()
        });
        let old = serde_json::to_vec(&cache).unwrap();
        assert_eq!(
            read_cache(&old, &key, "svc-a", "eu"),
            Some((cache.clone(), true))
        );
        let body = vault_key::seal_bytes(&key, "papeo/mail-cache/v1/svc-a", &old).unwrap();
        assert_eq!(read_cache(&body, &key, "svc-a", "eu"), Some((cache, false)));
        assert!(read_cache(&body[..body.len() - 1], &key, "svc-a", "eu").is_none());
        assert!(read_cache(b"{", &key, "svc-a", "eu").is_none());
        assert!(read_cache(&body, &key, "svc-b", "eu").is_none());
        assert!(read_cache(&body, &key, "svc-a", "outro").is_none());
        assert!(read_cache(&old, &key, "svc-b", "outro").is_none());
    }
}
