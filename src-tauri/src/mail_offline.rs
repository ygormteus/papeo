//! E-mail guardado para ler sem rede (spec 42): por conta em
//! `mail-offline/<id>/`, um arquivo cifrado por mensagem (`<nome>.bin`) e
//! por anexo (`<nome>-<n>.bin`) e o índice cifrado (`index.bin`). O nome é
//! aleatório e só o índice cifrado o liga à mensagem (nada de pasta, UID ou
//! um resumo deles que a lista guardada da spec 27 permita conferir).
//! XChaCha20-Poly1305 com uma chave aleatória no cofre de senhas
//! (`vault_key.rs`); no macOS a chave fica num arquivo 0600 da mesma pasta
//! de dados. As regras (limites, ordem de saída, validade) ficam em
//! `papeo_core::mail_offline`.
//!
//! Só com a opção ligada (`Settings.mail_offline`), conferida sob o lock a
//! cada leitura ou gravação: desligar e apagar (`clear_all`) não é desfeito
//! por uma gravação que já estava a caminho. Fora do backup e da
//! sincronização. Lock próprio, nunca junto de uma conexão de leitura; com
//! ele seguro, o do `AppState` pode ser pego por um instante (`has_mail`,
//! `enabled`), nunca o contrário. Nada de assunto, remetente ou corpo no log.

use crate::secrets;
use crate::vault_key::{self, KeySource};
use papeo_core::mail::MailAccount;
use papeo_core::mail_offline::{
    self as rules, Entry, OfflineIndex, StoredAttachment, StoredMessage, StoredUids,
};
use papeo_core::mailbox::MessageView;
use papeo_core::sync::SyncKey;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

const INDEX: &str = "index.bin";
/// Nome da chave no cofre de senhas.
const KEY_ID: &str = "mail-offline";
/// Dados associados: os arquivos não servem a outro uso da mesma chave.
const AAD: &str = "papeo/mail-offline/v1";

pub struct OfflineStore {
    dir: PathBuf,
    key: KeySource,
    /// Um ler-mudar-gravar por vez.
    lock: Mutex<()>,
    /// Conta as ações da pessoa no leitor: o adiantamento (R3) para quando
    /// muda.
    activity: AtomicU64,
    /// Um adiantamento por vez.
    prefetching: AtomicBool,
}

/// Chamar no `setup`. `dir`: `mail-offline` na pasta local do app.
pub fn init(app: &AppHandle, dir: PathBuf) {
    app.manage(OfflineStore {
        dir,
        key: KeySource::Vault(KEY_ID),
        lock: Mutex::new(()),
        activity: AtomicU64::new(0),
        prefetching: AtomicBool::new(false),
    });
}

/// Autoteste: pasta temporária e chave só na memória.
#[cfg(feature = "selftest")]
pub fn init_test(app: &AppHandle, dir: PathBuf) {
    app.manage(OfflineStore {
        dir,
        key: KeySource::Memory(Mutex::new(None)),
        lock: Mutex::new(()),
        activity: AtomicU64::new(0),
        prefetching: AtomicBool::new(false),
    });
}

/// A opção está ligada (o lock do estado só por um instante).
pub fn enabled(app: &AppHandle) -> bool {
    app.state::<crate::state::AppState>()
        .lock()
        .config
        .settings
        .mail_offline
}

/// Uma ação da pessoa no leitor (o adiantamento cede, R3).
pub fn note_activity(app: &AppHandle) {
    if let Some(store) = app.try_state::<OfflineStore>() {
        store.activity.fetch_add(1, Ordering::Relaxed);
    }
}

fn activity(app: &AppHandle) -> u64 {
    app.try_state::<OfflineStore>()
        .map(|s| s.activity.load(Ordering::Relaxed))
        .unwrap_or(0)
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Nome novo de arquivo: aleatório (16 bytes em hex). Só o índice cifrado
/// diz de qual mensagem é.
fn random_name() -> Option<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Nome da primeira versão: SHA-256 sem chave de pasta, geração e UID
/// (ligável à lista guardada em texto da spec 27). Arquivos com ele saem.
fn legacy_name(folder: &str, validity: u32, uid: u32) -> String {
    let digest = Sha256::digest(format!("{folder}\0{validity}\0{uid}").as_bytes());
    digest[..16].iter().map(|b| format!("{b:02x}")).collect()
}

/// Tira do índice (e do disco) as mensagens guardadas com o nome antigo.
/// `true`: o índice mudou.
fn drop_legacy(dir: &Path, index: &mut OfflineIndex) -> bool {
    let (old, keep): (Vec<Entry>, Vec<Entry>) = std::mem::take(&mut index.entries)
        .into_iter()
        .partition(|e| e.file == legacy_name(&e.folder, e.validity, e.uid));
    index.entries = keep;
    remove_files(dir, &old);
    !old.is_empty()
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn message_path(dir: &Path, file: &str) -> PathBuf {
    dir.join(format!("{file}.bin"))
}

fn attachment_path(dir: &Path, file: &str, index: u32) -> PathBuf {
    dir.join(format!("{file}-{index}.bin"))
}

fn seal_bytes(key: &SyncKey, plain: &[u8]) -> Result<Vec<u8>, String> {
    vault_key::seal_bytes(key, AAD, plain)
}

fn open_bytes(key: &SyncKey, bytes: &[u8]) -> Option<Vec<u8>> {
    vault_key::open_bytes(key, AAD, bytes)
}

fn remove(path: &Path) {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            eprintln!("papeo: não deu para apagar um e-mail guardado: {e}");
        }
        _ => {}
    }
}

/// Apaga os arquivos das mensagens que saíram do índice.
fn remove_files(dir: &Path, entries: &[Entry]) {
    for e in entries {
        remove(&message_path(dir, &e.file));
        for a in &e.attachments {
            remove(&attachment_path(dir, &e.file, a.index));
        }
    }
}

fn remove_dir(dir: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// O índice da conta. Sem arquivo: vazio. Arquivo que não abre (sem a
/// chave, estragado, outro formato) ou de outra conta: a pasta da conta é
/// limpa antes de recomeçar (R10, R22); se nem limpar der, `None` e nada é
/// gravado por cima.
fn read_index(dir: &Path, key: Option<&SyncKey>, owner: &str) -> Option<OfflineIndex> {
    let bytes = match std::fs::read(dir.join(INDEX)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Some(OfflineIndex::new(owner))
        }
        Err(_) => return None,
    };
    let index = key
        .and_then(|k| open_bytes(k, &bytes))
        .and_then(|plain| serde_json::from_slice::<OfflineIndex>(&plain).ok())
        .filter(|i| i.valid_for(owner));
    match index {
        Some(index) => Some(index),
        None => remove_dir(dir).ok().map(|()| OfflineIndex::new(owner)),
    }
}

fn write_index(dir: &Path, key: &SyncKey, index: &OfflineIndex) -> Result<(), String> {
    if index.entries.is_empty() {
        return remove_dir(dir);
    }
    let plain = serde_json::to_vec(index).map_err(|e| e.to_string())?;
    secrets::write_private(&dir.join(INDEX), &seal_bytes(key, &plain)?)
}

/// Lê e confere a mensagem de `entry`. `None`: tratar como não guardada.
fn read_message(dir: &Path, key: &SyncKey, entry: &Entry, owner: &str) -> Option<StoredMessage> {
    let bytes = std::fs::read(message_path(dir, &entry.file)).ok()?;
    let plain = open_bytes(key, &bytes)?;
    let stored: StoredMessage = serde_json::from_slice(&plain).ok()?;
    stored
        .valid_for(owner, &entry.folder, entry.validity, entry.uid)
        .then_some(stored)
}

/// Lê e confere um anexo guardado (tamanho e SHA-256, R25).
fn read_attachment(dir: &Path, key: &SyncKey, file: &str, a: &StoredAttachment) -> Option<Vec<u8>> {
    let bytes = std::fs::read(attachment_path(dir, file, a.index)).ok()?;
    let plain = open_bytes(key, &bytes)?;
    (plain.len() as u64 == a.size && sha256_hex(&plain) == a.sha256).then_some(plain)
}

/// Pasta da conta, com o `id` conferido (vira nome de pasta).
fn account_dir(store: &OfflineStore, id: &str) -> Option<PathBuf> {
    crate::mail_cache::valid_id(id).then(|| store.dir.join(id))
}

/// Uma conta da área guardada, sem o app (os testes montam a sua).
struct Scope<'a> {
    store: &'a OfflineStore,
    dir: PathBuf,
    owner: String,
    /// Ainda vale ler ou gravar (conta com o IMAP, com o mesmo dono, e a
    /// opção ligada); conferido sob o lock.
    live: &'a (dyn Fn() -> bool + Sync),
    /// A chave (`true`: cria se não existe). `Err`: o cofre não respondeu.
    key: &'a (dyn Fn(bool) -> Result<Option<SyncKey>, String> + Sync),
}

impl Scope<'_> {
    /// Roda `f` com o índice da conta sob o lock e grava o índice se `f`
    /// pedir (`true`). Confere sob o lock que a conta ainda usa o IMAP e que
    /// a opção está ligada: um `forget` ou um `clear_all` que veio antes não
    /// é desfeito por uma gravação atrasada. Cofre sem resposta: nada é lido,
    /// gravado nem apagado (`None`).
    fn with<T>(
        &self,
        create_key: bool,
        f: impl FnOnce(&Path, Option<&SyncKey>, &mut OfflineIndex) -> (T, bool),
    ) -> Option<T> {
        let _lock = self.store.lock.lock().unwrap_or_else(|e| e.into_inner());
        if !(self.live)() {
            return None;
        }
        let key = match (self.key)(create_key) {
            Ok(key) => key,
            Err(err) => {
                eprintln!("papeo: chave dos e-mails guardados indisponível: {err}");
                return None;
            }
        };
        let dir = self.dir.as_path();
        let mut index = read_index(dir, key.as_ref(), &self.owner)?;
        let migrated = drop_legacy(dir, &mut index);
        let (out, changed) = f(dir, key.as_ref(), &mut index);
        if changed || migrated {
            if let Some(key) = key.as_ref() {
                if let Err(err) = write_index(dir, key, &index) {
                    eprintln!("papeo: não deu para gravar o índice dos e-mails guardados: {err}");
                }
            }
        }
        Some(out)
    }
}

/// Roda `g` com a conta `id` da área guardada.
fn in_scope<T>(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    g: impl FnOnce(&Scope) -> Option<T>,
) -> Option<T> {
    let store = app.try_state::<OfflineStore>()?;
    let dir = account_dir(&store, id)?;
    let owner = crate::mail_cache::owner(account);
    // Re-checagem L2: a conta capturada tem de ser a de agora.
    let live = || crate::mail_cache::mail_owned_by(app, id, &owner) && enabled(app);
    let key = |create| vault_key::get(app, &store.key, create);
    g(&Scope {
        store: &store,
        dir,
        owner: owner.clone(),
        live: &live,
        key: &key,
    })
}

fn with_index<T>(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    create_key: bool,
    f: impl FnOnce(&Path, Option<&SyncKey>, &mut OfflineIndex) -> (T, bool),
) -> Option<T> {
    in_scope(app, id, account, |scope| scope.with(create_key, f))
}

/// Guarda a mensagem aberta (R1). Não cabe, sem a opção ou com erro:
/// `false`, sem aviso para a pessoa (R6).
pub fn put(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    folder: &str,
    validity: u32,
    view: &MessageView,
) -> bool {
    if !enabled(app) {
        return false;
    }
    in_scope(app, id, account, |scope| {
        Some(put_in(scope, folder, validity, view))
    })
    .unwrap_or(false)
}

fn put_in(scope: &Scope, folder: &str, validity: u32, view: &MessageView) -> bool {
    let now = now();
    let stored = StoredMessage::new(&scope.owner, folder, validity, view.uid, now, view.clone());
    let Ok(plain) = serde_json::to_vec(&stored) else {
        return false;
    };
    if !rules::fits_message(plain.len() as u64) {
        eprintln!("papeo: e-mail grande demais para guardar sem rede");
        return false;
    }
    scope
        .with(true, |dir, key, index| {
            let Some(key) = key else {
                return (false, false);
            };
            // Já guardada: o mesmo nome (os anexos dela ficam com ele).
            let file = match index.find(folder, validity, view.uid) {
                Some(e) => e.file.clone(),
                None => match random_name() {
                    Some(name) => name,
                    None => return (false, false),
                },
            };
            let body = match seal_bytes(key, &plain) {
                Ok(body) => body,
                Err(_) => return (false, false),
            };
            if let Err(err) = secrets::write_private(&message_path(dir, &file), &body) {
                eprintln!("papeo: não deu para guardar o e-mail: {err}");
                return (false, false);
            }
            let gone = index.put(Entry {
                folder: folder.to_owned(),
                validity,
                uid: view.uid,
                file,
                size: body.len() as u64,
                saved_at: now,
                read_at: now,
                attachments: Vec::new(),
            });
            remove_files(dir, &gone);
            (true, true)
        })
        .unwrap_or(false)
}

/// Anexos de `view` que ainda faltam guardar (R24): até 10 MB, ou 2 MB no
/// adiantamento.
pub fn missing_attachments(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    folder: &str,
    validity: u32,
    view: &MessageView,
    prefetch: bool,
) -> Vec<u32> {
    if !enabled(app) {
        return Vec::new();
    }
    with_index(app, id, account, false, |_, _, index| {
        let Some(entry) = index.find(folder, validity, view.uid) else {
            return (Vec::new(), false);
        };
        let out = view
            .attachments
            .iter()
            .filter(|a| rules::fits_attachment(a.size, prefetch))
            .filter(|a| !entry.attachments.iter().any(|s| s.index == a.index))
            .map(|a| a.index)
            .collect();
        (out, false)
    })
    .unwrap_or_default()
}

/// Guarda um anexo da mensagem guardada (R24).
#[allow(clippy::too_many_arguments)]
pub fn put_attachment(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    folder: &str,
    validity: u32,
    uid: u32,
    index_no: u32,
    name: &str,
    bytes: &[u8],
) -> bool {
    if !enabled(app) || !rules::fits_attachment(bytes.len() as u64, false) {
        return false;
    }
    with_index(app, id, account, false, |dir, key, index| {
        let Some(key) = key else {
            return (false, false);
        };
        let Some(entry) = index.find_mut(folder, validity, uid) else {
            return (false, false);
        };
        let Ok(body) = seal_bytes(key, bytes) else {
            return (false, false);
        };
        let path = attachment_path(dir, &entry.file, index_no);
        if let Err(err) = secrets::write_private(&path, &body) {
            eprintln!("papeo: não deu para guardar o anexo: {err}");
            return (false, false);
        }
        entry.attachments.retain(|a| a.index != index_no);
        entry.attachments.push(StoredAttachment {
            index: index_no,
            name: name.to_owned(),
            size: bytes.len() as u64,
            sha256: sha256_hex(bytes),
            disk: body.len() as u64,
        });
        let gone = index.evict(folder, validity, uid);
        remove_files(dir, &gone);
        (true, true)
    })
    .unwrap_or(false)
}

/// Marca na resposta os anexos já guardados (R26).
pub fn mark_stored(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    folder: &str,
    validity: u32,
    view: &mut MessageView,
) {
    if !enabled(app) {
        return;
    }
    let stored: Vec<u32> = with_index(app, id, account, false, |_, _, index| {
        let list = index
            .find(folder, validity, view.uid)
            .map(|e| e.attachments.iter().map(|a| a.index).collect())
            .unwrap_or_default();
        (list, false)
    })
    .unwrap_or_default();
    for a in &mut view.attachments {
        a.stored = stored.contains(&a.index);
    }
}

/// A cópia guardada, sem rede (R7): marcada `offline`, com a data e os
/// anexos guardados. Ilegível ou que não vale mais: sai do disco e `None`
/// (R10, R22).
pub fn get(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    folder: &str,
    validity: u32,
    uid: u32,
) -> Option<MessageView> {
    in_scope(app, id, account, |scope| {
        get_in(scope, folder, validity, uid)
    })
}

/// Opção desligada ou conta sem o IMAP (conferido sob o lock): `None` (M2).
fn get_in(scope: &Scope, folder: &str, validity: u32, uid: u32) -> Option<MessageView> {
    scope
        .with(false, |dir, key, index| {
            let entry = index.find(folder, validity, uid).cloned();
            let Some(entry) = entry else {
                return (None, false);
            };
            let stored = key.and_then(|k| read_message(dir, k, &entry, &scope.owner));
            let Some(stored) = stored else {
                index.remove(folder, validity, uid);
                remove_files(dir, std::slice::from_ref(&entry));
                return (None, true);
            };
            // A leitura conta para a ordem de saída e a idade (R4, R5).
            if let Some(e) = index.find_mut(folder, validity, uid) {
                e.read_at = now();
            }
            let mut view = stored.view;
            view.offline = true;
            view.saved_at = Some(stored.saved_at);
            for a in &mut view.attachments {
                a.stored = entry.attachments.iter().any(|s| s.index == a.index);
            }
            (Some(view), true)
        })
        .flatten()
}

/// Anexo guardado, conferido (R25): nome e conteúdo. Conferência falhou:
/// a cópia sai e `None` (com rede, quem chama baixa do servidor).
pub fn attachment(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    folder: &str,
    validity: u32,
    uid: u32,
    index_no: u32,
) -> Option<(String, Vec<u8>)> {
    with_index(app, id, account, false, |dir, key, index| {
        let Some(entry) = index.find_mut(folder, validity, uid) else {
            return (None, false);
        };
        let Some(a) = entry
            .attachments
            .iter()
            .find(|a| a.index == index_no)
            .cloned()
        else {
            return (None, false);
        };
        match key.and_then(|k| read_attachment(dir, k, &entry.file, &a)) {
            Some(bytes) => (Some((a.name, bytes)), false),
            None => {
                remove(&attachment_path(dir, &entry.file, index_no));
                entry.attachments.retain(|s| s.index != index_no);
                (None, true)
            }
        }
    })
    .flatten()
}

/// UIDs guardados por pasta (ícones da lista, R9). Opção desligada (por
/// exemplo, desligada em outro computador e trazida pela sincronização):
/// apaga o que sobrou e devolve vazio.
pub fn index(app: &AppHandle, id: &str, account: &MailAccount) -> Vec<StoredUids> {
    if !enabled(app) {
        if let Err(err) = clear_all(app) {
            eprintln!("papeo: não deu para apagar os e-mails guardados: {err}");
        }
        return Vec::new();
    }
    with_index(app, id, account, false, |_, _, index| (index.uids(), false)).unwrap_or_default()
}

/// Limpeza ao abrir o leitor com rede: sem leitura há mais de 60 dias (R5).
pub fn prune(app: &AppHandle, id: &str, account: &MailAccount) {
    if !enabled(app) {
        return;
    }
    with_index(app, id, account, false, |dir, key, index| {
        let gone = index.expired(now());
        remove_files(dir, &gone);
        ((), !gone.is_empty() && key.is_some())
    });
}

/// Lista nova do servidor (R11, R12).
pub fn drop_missing(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    folder: &str,
    validity: u32,
    uids: &[u32],
) {
    if !enabled(app) {
        return;
    }
    with_index(app, id, account, false, |dir, _, index| {
        let gone = index.drop_missing(folder, validity, uids);
        remove_files(dir, &gone);
        ((), !gone.is_empty())
    });
}

/// A geração da pasta mudou (spec 09, R15): as guardadas dela saem (R11).
pub fn drop_folder(app: &AppHandle, id: &str, folder: &str) {
    let account = app
        .state::<crate::state::AppState>()
        .lock()
        .service(id)
        .ok()
        .and_then(|s| s.mail.clone());
    let Some(account) = account else {
        return;
    };
    with_index(app, id, &account, false, |dir, _, index| {
        let gone = index.drop_folder(folder);
        remove_files(dir, &gone);
        ((), !gone.is_empty())
    });
}

/// Mensagens e bytes guardados por conta (R20).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub id: String,
    pub messages: u32,
    pub bytes: u64,
}

/// Uso de cada conta com o IMAP (contas sem nada guardado ficam de fora).
pub fn usage(app: &AppHandle) -> Vec<Usage> {
    let accounts: Vec<(String, MailAccount)> = {
        let state = app.state::<crate::state::AppState>();
        let inner = state.lock();
        inner
            .config
            .services
            .iter()
            .filter_map(|s| s.mail.clone().map(|m| (s.id.clone(), m)))
            .collect()
    };
    accounts
        .into_iter()
        .filter_map(|(id, account)| {
            let (messages, bytes) = with_index(app, &id, &account, false, |_, _, index| {
                ((index.entries.len() as u32, index.total()), false)
            })?;
            (messages > 0).then_some(Usage {
                id,
                messages,
                bytes,
            })
        })
        .collect()
}

/// "Apagar mensagens guardadas" da conta (R20) e conta saindo do IMAP
/// (R18). `Err`: ficou no disco.
pub fn forget(app: &AppHandle, id: &str) -> Result<(), String> {
    let Some(store) = app.try_state::<OfflineStore>() else {
        return Ok(());
    };
    let Some(dir) = account_dir(&store, id) else {
        return Ok(());
    };
    let _lock = store.lock.lock().unwrap_or_else(|e| e.into_inner());
    remove_dir(&dir)
}

/// Usuário, servidor ou porta da conta trocados (R18): o guardado da conta
/// antiga sai já (a leitura recusaria pelo dono, mas ficaria no disco).
pub fn forget_if_moved(
    app: &AppHandle,
    id: &str,
    before: Option<&MailAccount>,
    after: &MailAccount,
) {
    let moved = before
        .is_some_and(|b| b.host != after.host || b.port != after.port || b.user != after.user);
    if moved {
        if let Err(err) = forget(app, id) {
            eprintln!("papeo: não deu para apagar os e-mails guardados da conta antiga: {err}");
        }
    }
}

/// Opção desligada (R19): as guardadas de todas as contas saem; a chave
/// fica (a opção pode voltar).
pub fn clear_all(app: &AppHandle) -> Result<(), String> {
    let Some(store) = app.try_state::<OfflineStore>() else {
        return Ok(());
    };
    let _lock = store.lock.lock().unwrap_or_else(|e| e.into_inner());
    remove_dir(&store.dir)
}

/// "Esqueci o PIN" (R17): a pasta inteira e a chave (tenta os dois; devolve
/// o primeiro erro).
pub fn forget_all(app: &AppHandle) -> Result<(), String> {
    let Some(store) = app.try_state::<OfflineStore>() else {
        return Ok(());
    };
    let _lock = store.lock.lock().unwrap_or_else(|e| e.into_inner());
    let dir = remove_dir(&store.dir);
    let key = vault_key::delete(app, &store.key);
    dir.and(key)
}

/// Começa o adiantamento (R3) se não há outro; devolve o marcador de
/// atividade do começo ou `None`.
pub fn begin_prefetch(app: &AppHandle) -> Option<u64> {
    let store = app.try_state::<OfflineStore>()?;
    if !enabled(app) || locked(app) || store.prefetching.swap(true, Ordering::AcqRel) {
        return None;
    }
    Some(activity(app))
}

/// O app está bloqueado (o lock do estado só por um instante).
fn locked(app: &AppHandle) -> bool {
    app.state::<crate::state::AppState>().lock().locked
}

/// A pessoa agiu desde `start`, a opção saiu ou o app foi bloqueado (R16):
/// o adiantamento para.
pub fn interrupted(app: &AppHandle, start: u64) -> bool {
    activity(app) != start || !enabled(app) || locked(app)
}

pub fn end_prefetch(app: &AppHandle) {
    if let Some(store) = app.try_state::<OfflineStore>() {
        store.prefetching.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use papeo_core::mailbox::Attachment;

    fn temp_dir(name: &str) -> PathBuf {
        let mut bytes = [0u8; 6];
        getrandom::fill(&mut bytes).unwrap();
        let tag: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        std::env::temp_dir().join(format!("papeo-offline-{name}-{tag}"))
    }

    fn view() -> MessageView {
        MessageView {
            uid: 42,
            subject: "Código de acesso 918273".into(),
            text: "Seu código é 918273".into(),
            attachments: vec![Attachment {
                index: 0,
                name: "boleto.pdf".into(),
                mime: "application/pdf".into(),
                size: 4,
                stored: false,
            }],
            ..Default::default()
        }
    }

    /// Grava a mensagem como `put` grava (sem o app).
    fn store(dir: &Path, key: &SyncKey, owner: &str) -> OfflineIndex {
        store_named(dir, key, owner, random_name().unwrap())
    }

    fn store_named(dir: &Path, key: &SyncKey, owner: &str, file: String) -> OfflineIndex {
        let stored = StoredMessage::new(owner, "INBOX", 7, 42, 100, view());
        let body = seal_bytes(key, &serde_json::to_vec(&stored).unwrap()).unwrap();
        secrets::write_private(&message_path(dir, &file), &body).unwrap();
        let mut index = OfflineIndex::new(owner);
        index.put(Entry {
            folder: "INBOX".into(),
            validity: 7,
            uid: 42,
            file,
            size: body.len() as u64,
            saved_at: 100,
            read_at: 100,
            attachments: Vec::new(),
        });
        write_index(dir, key, &index).unwrap();
        index
    }

    #[test]
    fn stored_message_is_not_plain_on_disk() {
        let dir = temp_dir("plain");
        let key = SyncKey::from_bytes([3; 32]);
        let owner = "ana@imap.x:993";
        let index = store(&dir, &key, owner);
        for entry in std::fs::read_dir(&dir).unwrap() {
            let bytes = std::fs::read(entry.unwrap().path()).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains("918273") && !text.contains("INBOX"));
            assert!(!text.contains("ana@"));
        }
        // O nome do arquivo não diz pasta nem UID, nem é o resumo deles.
        assert_ne!(index.entries[0].file, legacy_name("INBOX", 7, 42));
        assert_eq!(index.entries[0].file.len(), 32);
        let read = read_index(&dir, Some(&key), owner).unwrap();
        assert_eq!(read, index);
        let msg = read_message(&dir, &key, &read.entries[0], owner).unwrap();
        assert_eq!(msg.view.subject, "Código de acesso 918273");
        // Anexo: conferido pelo tamanho e SHA-256 (R25).
        let file = &read.entries[0].file;
        let body = seal_bytes(&key, b"%PDF").unwrap();
        secrets::write_private(&attachment_path(&dir, file, 0), &body).unwrap();
        let mut a = StoredAttachment {
            index: 0,
            name: "boleto.pdf".into(),
            size: 4,
            sha256: sha256_hex(b"%PDF"),
            disk: body.len() as u64,
        };
        assert_eq!(read_attachment(&dir, &key, file, &a).unwrap(), b"%PDF");
        a.sha256 = sha256_hex(b"%PDX");
        assert!(read_attachment(&dir, &key, file, &a).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_key_drops_the_file() {
        let dir = temp_dir("nokey");
        let key = SyncKey::from_bytes([3; 32]);
        let owner = "ana@imap.x:993";
        let index = store(&dir, &key, owner);
        // Outra chave (cofre limpo, outro computador): a mensagem não abre.
        let other = SyncKey::from_bytes([4; 32]);
        assert!(read_message(&dir, &other, &index.entries[0], owner).is_none());
        // Índice sem a chave: a pasta é limpa e o índice recomeça vazio
        // (nunca regrava por cima de um ilegível sem limpar, R22).
        let fresh = read_index(&dir, None, owner).unwrap();
        assert!(fresh.entries.is_empty());
        assert!(!dir.exists());
        // Índice estragado: o mesmo.
        let index = store(&dir, &key, owner);
        assert_eq!(index.entries.len(), 1);
        std::fs::write(dir.join(INDEX), b"lixo").unwrap();
        assert!(read_index(&dir, Some(&key), owner)
            .unwrap()
            .entries
            .is_empty());
        assert!(!dir.exists());
    }

    #[test]
    fn wrong_account_is_ignored() {
        let dir = temp_dir("account");
        let key = SyncKey::from_bytes([3; 32]);
        let index = store(&dir, &key, "ana@imap.x:993");
        // Mensagem de outra conta (usuário, servidor ou porta trocados).
        assert!(read_message(&dir, &key, &index.entries[0], "ana@imap.x:143").is_none());
        // Outra geração da pasta (R10).
        let mut moved = index.entries[0].clone();
        moved.validity = 8;
        assert!(read_message(&dir, &key, &moved, "ana@imap.x:993").is_none());
        // Índice de outra conta: limpa e recomeça.
        let read = read_index(&dir, Some(&key), "bia@imap.x:993").unwrap();
        assert!(read.entries.is_empty() && read.account == "bia@imap.x:993");
        assert!(!dir.exists());
    }

    #[test]
    fn empty_index_removes_the_folder() {
        let dir = temp_dir("empty");
        let key = SyncKey::from_bytes([3; 32]);
        store(&dir, &key, "a");
        write_index(&dir, &key, &OfflineIndex::new("a")).unwrap();
        assert!(!dir.exists());
    }

    /// Encaminhar sem rede (spec 42, R28): o anexo guardado e conferido
    /// vai; o estragado (SHA-256 não confere) e o não guardado ficam
    /// indisponíveis, com a razão, sem impedir o primeiro.
    #[test]
    fn forward_offline_keeps_stored_attachments() {
        let dir = temp_dir("forward");
        let key = SyncKey::from_bytes([3; 32]);
        let owner = "ana@imap.x:993";
        let index = store(&dir, &key, owner);
        let file = index.entries[0].file.clone();
        let mut saved = Vec::new();
        for (i, bytes) in [(0u32, b"%PDF".as_slice()), (1, b"planilha".as_slice())] {
            let body = seal_bytes(&key, bytes).unwrap();
            secrets::write_private(&attachment_path(&dir, &file, i), &body).unwrap();
            saved.push(StoredAttachment {
                index: i,
                name: format!("anexo{i}"),
                size: bytes.len() as u64,
                sha256: sha256_hex(bytes),
                disk: body.len() as u64,
            });
        }
        // O segundo foi estragado no disco depois de guardado.
        let other = seal_bytes(&key, b"planilhX").unwrap();
        secrets::write_private(&attachment_path(&dir, &file, 1), &other).unwrap();
        let parts = papeo_core::mailbox::forward_parts(
            &[0, 1, 2],
            25 * 1024 * 1024,
            |i| {
                let a = saved.iter().find(|a| a.index == i)?;
                read_attachment(&dir, &key, &file, a).map(|b| (a.name.clone(), b))
            },
            |missing| {
                assert_eq!(missing, &[1, 2]);
                Err(format!("{}Sem conexão", papeo_core::mail::OFFLINE_MARK))
            },
        );
        let view = crate::mailbox::forward_view(parts);
        assert_eq!(view[0].name.as_deref(), Some("anexo0"));
        assert_eq!(view[0].data.as_deref(), Some("JVBERg=="));
        for v in &view[1..] {
            assert!(v.data.is_none());
            assert_eq!(
                v.missing.as_deref(),
                Some("Não foi guardado para usar sem rede.")
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    const KEY: [u8; 32] = [3; 32];

    fn test_store(dir: &Path) -> OfflineStore {
        OfflineStore {
            dir: dir.to_path_buf(),
            key: KeySource::Memory(Mutex::new(Some(KEY))),
            lock: Mutex::new(()),
            activity: AtomicU64::new(0),
            prefetching: AtomicBool::new(false),
        }
    }

    fn good_key(_: bool) -> Result<Option<SyncKey>, String> {
        Ok(Some(SyncKey::from_bytes(KEY)))
    }

    /// M1 da revisão: desligar a opção (a flag e depois `clear_all`) com uma
    /// gravação esperando o lock: ela confere a opção sob o lock e não grava.
    #[test]
    fn disabling_stops_a_write_in_flight() {
        use std::sync::atomic::AtomicBool;
        let dir = temp_dir("race");
        let store = test_store(&dir);
        let on = AtomicBool::new(true);
        let live = || on.load(Ordering::SeqCst);
        let scope = Scope {
            store: &store,
            dir: dir.join("svc-a"),
            owner: "ana@imap.x:993".into(),
            live: &live,
            key: &good_key,
        };
        assert!(put_in(&scope, "INBOX", 7, &view()));
        assert!(dir.join("svc-a").exists());
        let guard = store.lock.lock().unwrap();
        std::thread::scope(|t| {
            let late = t.spawn(|| {
                let mut v = view();
                v.uid = 43;
                put_in(&scope, "INBOX", 7, &v)
            });
            // `set_preferences`: grava a opção desligada e então apaga.
            on.store(false, Ordering::SeqCst);
            remove_dir(&dir).unwrap();
            drop(guard);
            assert!(!late.join().unwrap());
        });
        assert!(!dir.exists());
        // Também sem lock disputado: desligada, nada é gravado.
        assert!(!put_in(&scope, "INBOX", 7, &view()));
        assert!(!dir.exists());
    }

    /// M2 da revisão: com a opção desligada, a cópia guardada não aparece.
    #[test]
    fn disabled_option_hides_the_copy() {
        use std::sync::atomic::AtomicBool;
        let dir = temp_dir("hide");
        let store = test_store(&dir);
        let on = AtomicBool::new(true);
        let live = || on.load(Ordering::SeqCst);
        let scope = Scope {
            store: &store,
            dir: dir.join("svc-a"),
            owner: "ana@imap.x:993".into(),
            live: &live,
            key: &good_key,
        };
        assert!(put_in(&scope, "INBOX", 7, &view()));
        assert!(get_in(&scope, "INBOX", 7, 42).is_some_and(|v| v.offline));
        on.store(false, Ordering::SeqCst);
        assert!(get_in(&scope, "INBOX", 7, 42).is_none());
        on.store(true, Ordering::SeqCst);
        assert!(get_in(&scope, "INBOX", 7, 42).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M3 da revisão: nome aleatório, mantido ao guardar de novo; arquivo
    /// com o nome antigo (resumo de pasta, geração e UID) sai na leitura.
    #[test]
    fn file_names_are_random_and_old_names_go() {
        let dir = temp_dir("names");
        let store = test_store(&dir);
        let live = || true;
        let account = dir.join("svc-a");
        let owner = "ana@imap.x:993";
        let key = SyncKey::from_bytes(KEY);
        let old = store_named(&account, &key, owner, legacy_name("INBOX", 7, 42));
        let old_file = message_path(&account, &old.entries[0].file);
        assert!(old_file.exists());
        let scope = Scope {
            store: &store,
            dir: account.clone(),
            owner: owner.into(),
            live: &live,
            key: &good_key,
        };
        // Primeira leitura: a guardada com o nome antigo sai do índice e do disco.
        assert!(get_in(&scope, "INBOX", 7, 42).is_none());
        assert!(!old_file.exists());
        // Guardar de novo: nome aleatório, o mesmo na segunda vez.
        assert!(put_in(&scope, "INBOX", 7, &view()));
        let first = read_index(&account, Some(&key), owner).unwrap().entries[0]
            .file
            .clone();
        assert_ne!(first, legacy_name("INBOX", 7, 42));
        assert!(put_in(&scope, "INBOX", 7, &view()));
        let again = read_index(&account, Some(&key), owner).unwrap();
        assert_eq!(again.entries.len(), 1);
        assert_eq!(again.entries[0].file, first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M4 da revisão: cofre sem resposta não apaga nem grava nada; quando
    /// volta, a guardada abre.
    #[test]
    fn vault_error_keeps_what_is_stored() {
        let dir = temp_dir("vault");
        let offline = test_store(&dir);
        let live = || true;
        let account = dir.join("svc-a");
        let owner = "ana@imap.x:993";
        let key = SyncKey::from_bytes(KEY);
        store(&account, &key, owner);
        let failing = |_: bool| -> Result<Option<SyncKey>, String> { Err("cofre preso".into()) };
        let scope = Scope {
            store: &offline,
            dir: account.clone(),
            owner: owner.into(),
            live: &live,
            key: &failing,
        };
        assert!(get_in(&scope, "INBOX", 7, 42).is_none());
        let mut other = view();
        other.uid = 43;
        assert!(!put_in(&scope, "INBOX", 7, &other));
        assert_eq!(
            read_index(&account, Some(&key), owner)
                .unwrap()
                .entries
                .len(),
            1
        );
        let scope = Scope {
            key: &good_key,
            ..scope
        };
        assert!(get_in(&scope, "INBOX", 7, 42).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
