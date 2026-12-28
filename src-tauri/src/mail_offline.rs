//! E-mail guardado para ler sem rede (specs 42 e 49): por conta em
//! `mail-offline/<id>/`, um arquivo cifrado por mensagem (`<nome>.bin`) e
//! por anexo (`<nome>-<n>.bin`) e o índice cifrado (`index.bin`). O nome é
//! aleatório e só o índice cifrado o liga à mensagem (nada de pasta, UID ou
//! um resumo deles que a lista guardada da spec 27 permita conferir).
//! XChaCha20-Poly1305 com uma chave aleatória no cofre de senhas
//! (`vault_key.rs`); no macOS a chave fica num arquivo 0600 da mesma pasta
//! de dados. As regras (cota, ordem de saída, validade) ficam em
//! `papeo_core::mail_offline`. A cota (spec 49) vale por conta ou para a
//! soma de todas; no modo total, `trim` lê os índices de todas as contas
//! sob o mesmo lock.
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
    self as rules, Entry, OfflineIndex, OfflineQuota, QuotaMode, StoredAttachment, StoredMessage,
    StoredUids,
};
use papeo_core::mailbox::MessageView;
use papeo_core::sync::SyncKey;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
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
    /// Espaço livre no disco, lido há pouco (spec 49, R11).
    disk: Mutex<Option<(Instant, u64)>>,
}

/// Chamar no `setup`. `dir`: `mail-offline` na pasta local do app.
pub fn init(app: &AppHandle, dir: PathBuf) {
    app.manage(OfflineStore {
        dir,
        key: KeySource::Vault(KEY_ID),
        lock: Mutex::new(()),
        activity: AtomicU64::new(0),
        prefetching: AtomicBool::new(false),
        disk: Mutex::new(None),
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
        disk: Mutex::new(None),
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

/// A cota em vigor (spec 49; o lock do estado só por um instante).
pub fn quota(app: &AppHandle) -> OfflineQuota {
    app.state::<crate::state::AppState>()
        .lock()
        .config
        .settings
        .mail_offline_quota
        .clone()
}

/// Leitura do espaço livre vale por este tempo.
const DISK_TTL: Duration = Duration::from_secs(30);

/// Espaço livre no disco da área guardada (`None`: não deu para saber).
pub fn disk_free(app: &AppHandle) -> Option<u64> {
    let store = app.try_state::<OfflineStore>()?;
    let mut cached = store.disk.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, free)) = *cached {
        if at.elapsed() < DISK_TTL {
            return Some(free);
        }
    }
    let free = free_space(&store.dir)?;
    *cached = Some((Instant::now(), free));
    Some(free)
}

/// Espaço livre do disco que contém `dir` (o ponto de montagem mais longo
/// que é prefixo dele).
pub(crate) fn free_space(dir: &Path) -> Option<u64> {
    let mut at = dir.to_path_buf();
    while !at.exists() {
        at = at.parent()?.to_path_buf();
    }
    let at = plain_path(&at.canonicalize().unwrap_or(at));
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    disks
        .iter()
        .filter(|d| at.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| d.available_space())
}

/// No Windows, `canonicalize` devolve o caminho com o prefixo `\\?\`; os
/// pontos de montagem do `sysinfo` vêm sem ele (`C:\`).
fn plain_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// Há espaço no disco para guardar (spec 49, R11). Sem saber, guarda.
fn disk_ok(app: &AppHandle) -> bool {
    disk_free(app).is_none_or(|free| free >= rules::MIN_FREE_DISK)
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

/// O arquivo existe mas não abre agora (preso por outro programa, erro
/// passageiro de disco): não é cópia inválida.
fn busy(path: &Path) -> bool {
    std::fs::File::open(path).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound)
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
        self.batch(create_key, |dir, key, index, migrated| {
            let (out, changed) = f(dir, key, index);
            if changed || migrated {
                if let Some(key) = key {
                    if let Err(err) = write_index(dir, key, index) {
                        eprintln!(
                            "papeo: não deu para gravar o índice dos e-mails guardados: {err}"
                        );
                    }
                }
            }
            out
        })
    }

    /// Um lote que gerencia a própria confirmação nunca entrega o índice
    /// alterado para uma segunda gravação, inclusive durante a migração.
    fn batch<T>(
        &self,
        create_key: bool,
        f: impl FnOnce(&Path, Option<&SyncKey>, &mut OfflineIndex, bool) -> T,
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
        Some(f(dir, key.as_ref(), &mut index, migrated))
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

/// Como guardar (spec 49).
#[derive(Debug, Clone, Copy)]
pub enum Save {
    /// A pessoa abriu: cabe na cota `limit` tirando outras (R5).
    Open { limit: u64 },
    /// Adiantamento: só se couber no que falta da cota, sem tirar nada
    /// (R10). `others`: o guardado das outras contas que conta na mesma
    /// cota (modo total; 0 no modo por conta).
    Prefetch { limit: u64, others: u64 },
}

/// Resultado de guardar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stored {
    Saved,
    /// Não guardou porque não cabe nos limites por item (spec 42, R6): o
    /// adiantamento segue para a próxima.
    Skipped,
    /// Não guardou por erro (cofre, disco, opção desligada): o adiantamento
    /// para em vez de baixar à toa.
    Failed,
    /// O adiantamento encheu a cota, o teto ou o disco (spec 49, R8–R11).
    Full,
}

/// Como guardar na conta `id`; no adiantamento, `prefetch` traz o guardado
/// das outras contas (`stored_elsewhere`). Aberta no modo total: a conta
/// não tira nada sozinha (só o teto de mensagens); `trim` escolhe entre
/// todas as contas (R6).
pub fn save_for(quota: &OfflineQuota, id: &str, prefetch: Option<u64>) -> Save {
    let limit = quota.limit_for(id);
    match prefetch {
        None if quota.mode == QuotaMode::Total => Save::Open { limit: u64::MAX },
        None => Save::Open { limit },
        Some(others) => Save::Prefetch {
            limit,
            others: if quota.mode == QuotaMode::Total {
                others
            } else {
                0
            },
        },
    }
}

/// Guarda a mensagem aberta (R1) ou adiantada (`prefetch`: o guardado das
/// outras contas, `stored_elsewhere`). Não cabe, sem a opção ou com erro:
/// sem aviso para a pessoa (spec 42, R6).
pub fn put(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    folder: &str,
    validity: u32,
    view: &MessageView,
    prefetch: Option<u64>,
) -> Stored {
    if !enabled(app) {
        return Stored::Failed;
    }
    if !disk_ok(app) {
        return Stored::Full;
    }
    let quota = quota(app);
    let save = save_for(&quota, id, prefetch);
    let out = in_scope(app, id, account, |scope| {
        Some(put_in(scope, folder, validity, view, save))
    })
    .unwrap_or(Stored::Failed);
    if out == Stored::Saved && prefetch.is_none() && quota.mode == QuotaMode::Total {
        trim(app, Some((id, folder, validity, view.uid)));
    }
    out
}

fn put_in(scope: &Scope, folder: &str, validity: u32, view: &MessageView, save: Save) -> Stored {
    put_views(scope, folder, validity, std::iter::once(view), save, || {
        true
    })
    .first()
    .copied()
    .unwrap_or(Stored::Failed)
}

/// Sem esperar o IMAP sob o lock. Publica o índice uma vez para até quatro
/// mensagens. Uma falha não confirma o lote nem remove os arquivos antigos.
fn put_views<'a>(
    scope: &Scope,
    folder: &str,
    validity: u32,
    views: impl Iterator<Item = &'a MessageView>,
    save: Save,
    live: impl Fn() -> bool,
) -> Vec<Stored> {
    scope
        .batch(true, |dir, key, index, migrated| {
            let Some(key) = key else {
                return Vec::new();
            };
            let mut created = Vec::new();
            let mut remove_after_commit = Vec::new();
            let mut result = Vec::new();
            for view in views {
                if !live() || !(scope.live)() {
                    break;
                }
                let saved = (|| {
                    let now = now();
                    // O pedido de confirmação de leitura não fica guardado (spec 56, R4):
                    // sem rede não há como responder nem saber se já foi respondido.
                    let mut copy = view.clone();
                    copy.receipt_to = None;
                    let stored =
                        StoredMessage::new(&scope.owner, folder, validity, view.uid, now, copy);
                    let Ok(plain) = serde_json::to_vec(&stored) else {
                        return Stored::Skipped;
                    };
                    if !rules::fits_message(plain.len() as u64) {
                        eprintln!("papeo: e-mail grande demais para guardar sem rede");
                        return Stored::Skipped;
                    }
                    // Adiantamento: só o que cabe, tirando no máximo adiantadas
                    // nunca abertas mais antigas que ela (spec 49, R10).
                    let mut make_room = Vec::new();
                    if let Save::Prefetch { limit, others } = save {
                        if index.find(folder, validity, view.uid).is_some() {
                            return Stored::Skipped;
                        }
                        // A cifra acrescenta poucos bytes; conta com folga.
                        let next = plain.len() as u64 + 64;
                        match rules::prefetch_make_room(index, others, limit, next, view.date) {
                            Some(keys) => make_room = keys,
                            None => return Stored::Full,
                        }
                    }
                    // Já guardada: o mesmo nome (os anexos dela ficam com ele).
                    let file = match index.find(folder, validity, view.uid) {
                        Some(e) => e.file.clone(),
                        None => match random_name() {
                            Some(name) => name,
                            None => return Stored::Failed,
                        },
                    };
                    let body = match seal_bytes(key, &plain) {
                        Ok(body) => body,
                        Err(_) => return Stored::Failed,
                    };
                    if let Err(err) = secrets::write_private(&message_path(dir, &file), &body) {
                        eprintln!("papeo: não deu para guardar o e-mail: {err}");
                        return Stored::Failed;
                    }
                    if index.find(folder, validity, view.uid).is_none() {
                        created.push(file.clone());
                    }
                    let made = index.remove_keys(&make_room);
                    remove_after_commit.extend(made);
                    let (opened, read_at, limit) = match save {
                        Save::Open { limit } => (true, now, limit),
                        // Adiantada: nunca aberta, sem leitura (R5); já coube.
                        Save::Prefetch { .. } => (false, 0, u64::MAX),
                    };
                    let gone = index.put(
                        Entry {
                            folder: folder.to_owned(),
                            validity,
                            uid: view.uid,
                            file,
                            size: body.len() as u64,
                            saved_at: now,
                            read_at,
                            attachments: Vec::new(),
                            opened,
                            date: view.date,
                        },
                        limit,
                    );
                    remove_after_commit.extend(gone);
                    Stored::Saved
                })();
                result.push(saved);
                if matches!(saved, Stored::Failed | Stored::Full) {
                    break;
                }
            }
            if result.contains(&Stored::Saved) || migrated {
                if !(scope.live)() || !live() || write_index(dir, key, index).is_err() {
                    for file in created {
                        remove(&message_path(dir, &file));
                    }
                    return Vec::new();
                }
                remove_files(dir, &remove_after_commit);
            }
            result
        })
        .unwrap_or_default()
}

pub fn put_batch(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    folder: &str,
    validity: u32,
    batch: &[(MessageView, u64)],
    prefetch: (u64, u64),
) -> Vec<Stored> {
    let (start, others) = prefetch;
    if interrupted(app, start) || !disk_ok(app) {
        return Vec::new();
    }
    let save = save_for(&quota(app), id, Some(others));
    in_scope(app, id, account, |scope| {
        Some(put_views(
            scope,
            folder,
            validity,
            batch.iter().map(|(m, _)| m),
            save,
            || !interrupted(app, start),
        ))
    })
    .unwrap_or_default()
}

/// Espaço do adiantamento para uma mensagem de data `date` (spec 49, R10 e
/// R11), para não baixar o que não vai caber. Sem a opção, sem disco ou com
/// erro: 0.
pub fn prefetch_room(
    app: &AppHandle,
    id: &str,
    account: &MailAccount,
    others: u64,
    date: i64,
) -> u64 {
    if !enabled(app) || !disk_ok(app) {
        return 0;
    }
    let Save::Prefetch { limit, others } = save_for(&quota(app), id, Some(others)) else {
        return 0;
    };
    with_index(app, id, account, false, |_, _, index| {
        (rules::prefetch_room(index, others, limit, date), false)
    })
    .unwrap_or(0)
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
    prefetch: Option<u64>,
) -> bool {
    if !enabled(app) || !rules::fits_attachment(bytes.len() as u64, false) || !disk_ok(app) {
        return false;
    }
    let quota = quota(app);
    let save = save_for(&quota, id, prefetch);
    let saved = with_index(app, id, account, false, |dir, key, index| {
        let Some(key) = key else {
            return (false, false);
        };
        // Adiantamento: só se couber, sem tirar nada (spec 49, R10).
        let limit = match save {
            Save::Open { limit } => limit,
            Save::Prefetch { limit, others } => {
                let used = index.total().saturating_add(others);
                if !rules::prefetch_fits(used, limit, 0, bytes.len() as u64 + 64) {
                    return (false, false);
                }
                u64::MAX
            }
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
        let gone = index.evict(folder, validity, uid, limit);
        remove_files(dir, &gone);
        (true, true)
    })
    .unwrap_or(false);
    if saved && prefetch.is_none() && quota.mode == QuotaMode::Total {
        trim(app, Some((id, folder, validity, uid)));
    }
    saved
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
                // Preso agora (antivírus, outro programa): fica para a
                // próxima; só a cópia que abre e não confere sai.
                if key.is_none() || busy(&message_path(dir, &entry.file)) {
                    return (None, false);
                }
                index.remove(folder, validity, uid);
                remove_files(dir, std::slice::from_ref(&entry));
                return (None, true);
            };
            // A leitura conta para a ordem de saída (spec 49, R5).
            if let Some(e) = index.find_mut(folder, validity, uid) {
                e.read_at = now();
                e.opened = true;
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
            None if key.is_none() || busy(&attachment_path(dir, &entry.file, index_no)) => {
                (None, false)
            }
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

/// Mensagens e bytes guardados por conta (spec 42, R20; spec 49, R13).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub id: String,
    pub messages: u32,
    pub bytes: u64,
    /// Chegou ao teto de mensagens (spec 49, R4 e R13).
    pub full: bool,
}

/// Uso de todas as contas e espaço livre no disco (spec 49, R13 e R14).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineUsage {
    pub accounts: Vec<Usage>,
    pub disk_free: Option<u64>,
}

/// Contas com o IMAP (o lock do estado só por um instante).
fn mail_accounts(app: &AppHandle) -> Vec<(String, MailAccount)> {
    let state = app.state::<crate::state::AppState>();
    let inner = state.lock();
    inner
        .config
        .services
        .iter()
        .filter_map(|s| s.mail.clone().map(|m| (s.id.clone(), m)))
        .collect()
}

/// Uso de cada conta com o IMAP (contas sem nada guardado ficam de fora).
pub fn usage(app: &AppHandle) -> OfflineUsage {
    let accounts = mail_accounts(app)
        .into_iter()
        .filter_map(|(id, account)| {
            let (messages, bytes) = with_index(app, &id, &account, false, |_, _, index| {
                ((index.entries.len() as u32, index.total()), false)
            })?;
            (messages > 0).then_some(Usage {
                full: messages as usize >= rules::MAX_ENTRIES,
                id,
                messages,
                bytes,
            })
        })
        .collect();
    OfflineUsage {
        accounts,
        disk_free: disk_free(app),
    }
}

/// O que a cota tira de uma conta (prévia de R7).
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Freed {
    pub id: String,
    pub messages: u32,
    pub bytes: u64,
}

/// O índice de uma conta carregado com os das outras (modo total, R6).
struct Loaded {
    id: String,
    dir: PathBuf,
    index: OfflineIndex,
    changed: bool,
}

/// Roda `f` com os índices de todas as contas que têm algo guardado, sob o
/// lock único da área, e grava os que mudaram. Opção desligada ou cofre
/// sem resposta: `None`, nada é lido nem gravado.
fn with_all<T>(app: &AppHandle, f: impl FnOnce(&mut [Loaded]) -> T) -> Option<T> {
    let store = app.try_state::<OfflineStore>()?;
    let accounts = mail_accounts(app);
    let _lock = store.lock.lock().unwrap_or_else(|e| e.into_inner());
    if !enabled(app) {
        return None;
    }
    let key = match vault_key::get(app, &store.key, false) {
        Ok(key) => key,
        Err(err) => {
            eprintln!("papeo: chave dos e-mails guardados indisponível: {err}");
            return None;
        }
    };
    let mut loaded = Vec::new();
    for (id, account) in accounts {
        let Some(dir) = account_dir(&store, &id) else {
            continue;
        };
        let owner = crate::mail_cache::owner(&account);
        if !dir.exists() || !crate::mail_cache::mail_owned_by(app, &id, &owner) {
            continue;
        }
        let Some(mut index) = read_index(&dir, key.as_ref(), &owner) else {
            continue;
        };
        let changed = drop_legacy(&dir, &mut index);
        loaded.push(Loaded {
            id,
            dir,
            index,
            changed,
        });
    }
    let out = f(&mut loaded);
    save_loaded(key.as_ref(), &loaded);
    Some(out)
}

fn save_loaded(key: Option<&SyncKey>, loaded: &[Loaded]) {
    let Some(key) = key else {
        return;
    };
    for l in loaded.iter().filter(|l| l.changed) {
        if let Err(err) = write_index(&l.dir, key, &l.index) {
            eprintln!("papeo: não deu para gravar o índice dos e-mails guardados: {err}");
        }
    }
}

/// Aplica a cota às contas carregadas (R5–R7); `apply = false`: só diz o
/// que sairia.
fn trim_loaded(
    quota: &OfflineQuota,
    loaded: &mut [Loaded],
    keep: Option<(&str, &str, u32, u32)>,
    apply: bool,
) -> Vec<Freed> {
    let plan = {
        let view: Vec<(&str, &OfflineIndex)> =
            loaded.iter().map(|l| (l.id.as_str(), &l.index)).collect();
        rules::plan(quota, &view, keep)
    };
    let mut out = Vec::new();
    for l in loaded.iter_mut() {
        let keys: Vec<rules::Key> = plan
            .iter()
            .filter(|(id, _)| *id == l.id)
            .map(|(_, k)| k.clone())
            .collect();
        if keys.is_empty() {
            continue;
        }
        let gone: Vec<Entry> = if apply {
            let gone = l.index.remove_keys(&keys);
            remove_files(&l.dir, &gone);
            l.changed = true;
            gone
        } else {
            l.index
                .entries
                .iter()
                .filter(|e| {
                    keys.iter()
                        .any(|(f, v, u)| e.folder == *f && e.validity == *v && e.uid == *u)
                })
                .cloned()
                .collect()
        };
        out.push(Freed {
            id: l.id.clone(),
            messages: gone.len() as u32,
            bytes: gone.iter().map(Entry::bytes).sum(),
        });
    }
    out
}

/// Aplica a cota em vigor a todas as contas (R5–R7), poupando `keep`
/// (conta, pasta, geração, UID).
pub fn trim(app: &AppHandle, keep: Option<(&str, &str, u32, u32)>) {
    let quota = quota(app);
    with_all(app, |loaded| trim_loaded(&quota, loaded, keep, true));
}

/// O que `quota` tiraria de cada conta, sem apagar (R7).
pub fn trim_preview(app: &AppHandle, quota: &OfflineQuota) -> Vec<Freed> {
    with_all(app, |loaded| trim_loaded(quota, loaded, None, false)).unwrap_or_default()
}

/// O guardado das outras contas (para o adiantamento no modo total, R10).
pub fn stored_elsewhere(app: &AppHandle, id: &str) -> u64 {
    if quota(app).mode != QuotaMode::Total {
        return 0;
    }
    with_all(app, |loaded| {
        loaded
            .iter()
            .filter(|l| l.id != id)
            .map(|l| l.index.total())
            .sum()
    })
    .unwrap_or(0)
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
        index.put(
            Entry {
                folder: "INBOX".into(),
                validity: 7,
                uid: 42,
                file,
                size: body.len() as u64,
                saved_at: 100,
                read_at: 100,
                attachments: Vec::new(),
                opened: true,
                date: 0,
            },
            u64::MAX,
        );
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
    const OPEN: Save = Save::Open { limit: u64::MAX };

    fn test_store(dir: &Path) -> OfflineStore {
        OfflineStore {
            dir: dir.to_path_buf(),
            key: KeySource::Memory(Mutex::new(Some(KEY))),
            lock: Mutex::new(()),
            activity: AtomicU64::new(0),
            prefetching: AtomicBool::new(false),
            disk: Mutex::new(None),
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
        assert!(put_in(&scope, "INBOX", 7, &view(), OPEN) == Stored::Saved);
        assert!(dir.join("svc-a").exists());
        let guard = store.lock.lock().unwrap();
        std::thread::scope(|t| {
            let late = t.spawn(|| {
                let mut v = view();
                v.uid = 43;
                put_in(&scope, "INBOX", 7, &v, OPEN) == Stored::Saved
            });
            // `set_preferences`: grava a opção desligada e então apaga.
            on.store(false, Ordering::SeqCst);
            remove_dir(&dir).unwrap();
            drop(guard);
            assert!(!late.join().unwrap());
        });
        assert!(!dir.exists());
        // Também sem lock disputado: desligada, nada é gravado.
        assert!(put_in(&scope, "INBOX", 7, &view(), OPEN) != Stored::Saved);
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
        assert!(put_in(&scope, "INBOX", 7, &view(), OPEN) == Stored::Saved);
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
        assert!(put_in(&scope, "INBOX", 7, &view(), OPEN) == Stored::Saved);
        let first = read_index(&account, Some(&key), owner).unwrap().entries[0]
            .file
            .clone();
        assert_ne!(first, legacy_name("INBOX", 7, 42));
        assert!(put_in(&scope, "INBOX", 7, &view(), OPEN) == Stored::Saved);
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
        assert!(put_in(&scope, "INBOX", 7, &other, OPEN) != Stored::Saved);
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

    /// Spec 49, R10: o adiantamento não tira nada; para quando não cabe,
    /// contando o guardado das outras contas (modo total).
    #[test]
    fn interrupted_batch_does_not_publish_dangling_entries() {
        use std::cell::Cell;
        let dir = temp_dir("prefetch-batch");
        let store = test_store(&dir);
        let scope = Scope {
            store: &store,
            dir: dir.join("svc-a"),
            owner: "ana@imap.x:993".into(),
            live: &|| true,
            key: &good_key,
        };
        let key = SyncKey::from_bytes(KEY);
        let base = store_named(&scope.dir, &key, &scope.owner, legacy_name("INBOX", 7, 42));
        assert_eq!(base.entries.len(), 1);
        let mut next = view();
        next.uid = 43;
        let calls = Cell::new(0);
        let result = put_views(&scope, "INBOX", 7, std::iter::once(&next), OPEN, || {
            calls.set(calls.get() + 1);
            calls.get() < 2
        });
        assert!(result.is_empty());
        let current = read_index(&scope.dir, Some(&key), &scope.owner).unwrap();
        assert!(current.find("INBOX", 7, 43).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn prefetch_stops_at_quota_without_evicting() {
        let dir = temp_dir("prefetch");
        let store = test_store(&dir);
        let live = || true;
        let scope = Scope {
            store: &store,
            dir: dir.join("svc-a"),
            owner: "ana@imap.x:993".into(),
            live: &live,
            key: &good_key,
        };
        let open = Save::Open { limit: 2_000 };
        assert_eq!(put_in(&scope, "INBOX", 7, &view(), open), Stored::Saved);
        let mut next = view();
        next.uid = 43;
        next.date = 500;
        // Outras contas já ocupam quase tudo: não cabe e nada sai.
        let full = Save::Prefetch {
            limit: 2_000,
            others: 1_900,
        };
        assert_eq!(put_in(&scope, "INBOX", 7, &next, full), Stored::Full);
        let fits = Save::Prefetch {
            limit: 1_000_000,
            others: 0,
        };
        assert_eq!(put_in(&scope, "INBOX", 7, &next, fits), Stored::Saved);
        let key = SyncKey::from_bytes(KEY);
        let index = read_index(&dir.join("svc-a"), Some(&key), "ana@imap.x:993").unwrap();
        let e = index.find("INBOX", 7, 43).unwrap();
        assert!(!e.opened && e.read_at == 0 && e.date == 500);
        assert!(index.find("INBOX", 7, 42).unwrap().opened);
        // Já guardada: o adiantamento não regrava.
        assert_eq!(put_in(&scope, "INBOX", 7, &next, fits), Stored::Skipped);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn loaded(dir: &Path, id: &str, entries: &[(u32, i64, u64)]) -> Loaded {
        let dir = dir.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let mut index = OfflineIndex::new(id);
        for &(uid, read_at, size) in entries {
            let file = random_name().unwrap();
            std::fs::write(message_path(&dir, &file), b"x").unwrap();
            index.entries.push(Entry {
                folder: "INBOX".into(),
                validity: 7,
                uid,
                file,
                size,
                saved_at: read_at,
                read_at,
                attachments: Vec::new(),
                opened: true,
                date: 0,
            });
        }
        Loaded {
            id: id.into(),
            dir,
            index,
            changed: false,
        }
    }

    /// Spec 49, R6 e R7: no modo total a cota vale entre as contas; a
    /// prévia diz o que sairia sem apagar, e aplicar apaga os arquivos.
    #[test]
    fn total_quota_trims_across_accounts() {
        use papeo_core::mail_offline::{OfflineQuota, QuotaMode};
        const MB: u64 = 1024 * 1024;
        let dir = temp_dir("trim");
        let mut all = vec![
            loaded(&dir, "svc-a", &[(1, 100, 60 * MB), (2, 300, 60 * MB)]),
            loaded(&dir, "svc-b", &[(1, 200, 60 * MB)]),
        ];
        let quota = OfflineQuota {
            mode: QuotaMode::Total,
            total_mb: 100,
            ..Default::default()
        };
        let preview = trim_loaded(&quota, &mut all, None, false);
        assert_eq!(
            preview,
            vec![
                Freed {
                    id: "svc-a".into(),
                    messages: 1,
                    bytes: 60 * MB
                },
                Freed {
                    id: "svc-b".into(),
                    messages: 1,
                    bytes: 60 * MB
                },
            ]
        );
        assert!(all
            .iter()
            .all(|l| !l.changed && l.dir.read_dir().unwrap().count() > 0));
        let gone_file = message_path(&all[0].dir, &all[0].index.entries[0].file);
        trim_loaded(&quota, &mut all, None, true);
        assert!(!gone_file.exists());
        assert_eq!(all[0].index.entries.len(), 1);
        assert_eq!(all[0].index.entries[0].uid, 2);
        assert!(all[1].index.entries.is_empty());
        assert!(all[0].changed && all[1].changed);
        // Por conta, com 200 MB (padrão), nada sai.
        let per = OfflineQuota::default();
        assert!(trim_loaded(&per, &mut all, None, false).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Spec 49, R11: o espaço livre do disco que contém a pasta (mesmo
    /// antes de ela existir).
    #[test]
    fn free_space_reads_the_disk() {
        let dir = temp_dir("disk").join("mail-offline");
        assert!(free_space(&dir).is_some_and(|free| free > 0));
    }
}
