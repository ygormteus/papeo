//! Lista do leitor guardada no disco (spec 27): um arquivo por conta em
//! `mail-cache/<id>.json`, só do usuário (0600), fora do backup. Lock
//! próprio, nunca junto de uma conexão de leitura; com ele seguro, o do
//! `AppState` pode ser pego por um instante (`has_mail`), nunca o contrário.

use papeo_core::mail::MailAccount;
use papeo_core::mail_cache::MailCache;
use papeo_core::mailbox::{Folder, Page};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

pub struct MailCaches {
    dir: PathBuf,
    /// Um ler-mudar-gravar por vez.
    lock: Mutex<()>,
}

pub fn init(app: &AppHandle, dir: PathBuf) {
    app.manage(MailCaches {
        dir,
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

fn update(app: &AppHandle, id: &str, account: &MailAccount, f: impl FnOnce(&mut MailCache)) {
    let Some(path) = path(app, id) else {
        return;
    };
    let caches = app.state::<MailCaches>();
    let _lock = caches.lock.lock().unwrap_or_else(|e| e.into_inner());
    // Conferido sob o lock do arquivo: um `forget` que veio antes desta
    // gravação (conta saiu do IMAP no meio da leitura) não é desfeito.
    if !has_mail(app, id) {
        return;
    }
    let old = std::fs::read(&path).ok();
    let mut cache = MailCache::read(old.as_deref(), &owner(account));
    f(&mut cache);
    if let Ok(body) = serde_json::to_vec(&cache) {
        // Nada mudou (atualização sem e-mail novo): não grava nem força o
        // disco à toa.
        if old.as_deref() == Some(body.as_slice()) {
            return;
        }
        if let Err(err) = crate::secrets::write_private(&path, &body) {
            eprintln!("papeo: não deu para guardar a lista do e-mail: {err}");
        }
    }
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

/// O guardado da conta (vazio se não há ou é de outra).
pub fn get(app: &AppHandle, id: &str, account: &MailAccount) -> MailCache {
    let caches = app.state::<MailCaches>();
    let _lock = caches.lock.lock().unwrap_or_else(|e| e.into_inner());
    let bytes = path(app, id).and_then(|p| std::fs::read(p).ok());
    MailCache::read(bytes.as_deref(), &owner(account))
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
    match std::fs::remove_dir_all(&caches.dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}
