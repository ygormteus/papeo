//! Envios de e-mail em espera, para dar tempo de desfazer (spec 16).
//!
//! Cada envio em espera fica na memória (agendado) e num arquivo só do
//! usuário. Quem tirar a entrada do mapa primeiro vence: a tarefa da espera
//! (envia) ou o "Desfazer". O arquivo só é apagado quando o envio dá certo
//! ou quando o e-mail já está no editor (`taken`): desfeito, falha ou sobra
//! de uma sessão anterior continuam no disco até lá. Sobra nunca é enviada
//! sozinha.
//!
//! O arquivo é cifrado (spec 16, R14) com uma chave própria do cofre
//! (`vault_key`); fora da cifra ficam só a conta e a hora, para a limpeza e
//! o `forget` não dependerem do cofre. Sem a chave (cofre fora do ar), o
//! envio segue só na memória (R15).
//!
//! Locks: o mapa da fila tem `Mutex` próprio e nunca é pego junto com o do
//! estado.

use crate::mailbox::{self, Draft};
use crate::state::{AppState, UI_WEBVIEW};
use crate::vault_key::{self, KeySource};
use papeo_core::i18n::{tr, trf};
use papeo_core::sync::{Sealed, SyncKey};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

/// Resultado de um envio que saiu da espera.
pub const EVENT: &str = "papeo://mail-send";
/// A espera de uma conta mudou (agendado, desfeito, saiu ou apagado): as
/// janelas da conta releem `waiting` (o "Desfazer" vale em qualquer uma).
pub const CHANGED: &str = "papeo://mail-outbox";
/// Sobra de envio mais antiga que isto é apagada ao abrir o app.
const KEEP_SECS: u64 = 30 * 24 * 60 * 60;
/// Nome da chave da fila no cofre.
const KEY_ID: &str = "mail-outbox";
/// Dados associados da cifra (mais o id do arquivo, a conta e a hora).
const AAD: &str = "papeo/mail-outbox/v1";

/// Como fica no disco (R14): só a conta e a hora fora da cifra.
#[derive(Serialize, Deserialize)]
struct Envelope {
    v: u8,
    account: String,
    created: u64,
    sealed: Sealed,
}

/// Um arquivo da fila, antes de abrir.
enum Disk {
    /// Cifrado (o formato atual).
    Sealed(Envelope),
    /// Em texto, da versão anterior (R16): regravar cifrado.
    Plain(Box<Held>),
    /// Envelope de outra versão (futura): não abre, mas sai por idade e por
    /// conta como os outros.
    Unknown { account: String, created: u64 },
}

impl Disk {
    fn parse(bytes: &[u8]) -> Option<Disk> {
        if let Ok(env) = serde_json::from_slice::<Envelope>(bytes) {
            return Some(if env.v == 1 {
                Disk::Sealed(env)
            } else {
                Disk::Unknown {
                    account: env.account,
                    created: env.created,
                }
            });
        }
        serde_json::from_slice::<Held>(bytes)
            .ok()
            .map(|h| Disk::Plain(Box::new(h)))
    }

    /// Conta e hora, sem a chave.
    fn head(&self) -> (&str, u64) {
        match self {
            Disk::Sealed(env) => (&env.account, env.created),
            Disk::Plain(held) => (&held.account, held.created),
            Disk::Unknown { account, created } => (account, *created),
        }
    }
}

fn aad(hold: &str, account: &str, created: u64) -> String {
    format!("{AAD}/{hold}/{account}/{created}")
}

/// Como fica no arquivo.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Held {
    account: String,
    /// Usuário, servidor e porta da conta ao pedir o envio: se mudarem na
    /// espera, o e-mail volta ao editor em vez de sair por outra conta.
    #[serde(default)]
    from: String,
    draft: Draft,
    created: u64,
    /// Marcado logo antes do SMTP: se sobrar, pode ter sido enviado.
    #[serde(default)]
    sending: bool,
    /// O envio falhou (o e-mail espera para voltar ao editor).
    #[serde(default)]
    error: Option<String>,
}

struct Waiting {
    account: String,
    from: String,
    draft: Draft,
    /// Fim da espera.
    due: std::time::Instant,
}

/// Envio ainda na espera, como as janelas mostram.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingView {
    pub hold_id: String,
    pub subject: String,
    /// Quanto falta para sair (ms).
    pub left_ms: u64,
}

#[derive(Default)]
struct Queue {
    /// Agendados, ainda dentro da espera.
    waiting: HashMap<String, Waiting>,
    /// Saíram da espera e estão sendo enviados agora (id → conta). Quem
    /// sai daqui antes do fim (`forget`) não grava mais nada no disco.
    sending: HashMap<String, String>,
    /// Quantos `forget` já passaram. Quem confere a conta fora deste lock
    /// (`hold`) só entra na espera se nenhum passou no meio.
    forgets: u64,
}

pub struct Outbox {
    dir: PathBuf,
    /// De onde vem a chave.
    source: KeySource,
    /// A chave, depois de lida do cofre.
    key: Mutex<Option<SyncKey>>,
    queue: Mutex<Queue>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hold {
    pub hold_id: String,
    pub secs: u8,
}

/// E-mail guardado que ainda não voltou ao editor.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unsent {
    pub hold_id: String,
    pub draft: Draft,
    /// O app fechou durante o envio: pode ter saído.
    pub maybe_sent: bool,
    pub error: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    hold_id: String,
    id: String,
    /// Sem erro, enviado.
    error: Option<String>,
    /// Com erro, o e-mail volta ao editor.
    draft: Option<Draft>,
    /// O SMTP já tinha o e-mail e não respondeu: pode ter saído.
    maybe_sent: bool,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) fn new_id() -> String {
    let mut buf = [0u8; 12];
    getrandom::fill(&mut buf).expect("gerador aleatório do sistema");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// Id da fila: só o formato gerado aqui (vira nome de arquivo).
pub(crate) fn valid_id(id: &str) -> bool {
    id.len() == 24
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn path_of(dir: &Path, hold: &str) -> PathBuf {
    dir.join(format!("{hold}.json"))
}

/// Grava cifrado. Sem a chave (R15), não grava nada: o envio fica só na
/// memória.
fn write(dir: &Path, key: Option<&SyncKey>, hold: &str, held: &Held) -> Result<(), String> {
    let Some(key) = key else {
        return Ok(());
    };
    let plain = zeroize::Zeroizing::new(serde_json::to_vec(held).map_err(|e| e.to_string())?);
    let env = Envelope {
        v: 1,
        account: held.account.clone(),
        created: held.created,
        sealed: papeo_core::sync::seal(key, &aad(hold, &held.account, held.created), &plain)?,
    };
    let body = serde_json::to_vec(&env).map_err(|e| e.to_string())?;
    crate::secrets::write_private(&path_of(dir, hold), &body)
}

/// Abre um arquivo cifrado. `None`: outra chave, estragado ou trocado.
fn open_env(env: &Envelope, hold: &str, key: &SyncKey) -> Option<Held> {
    let plain = zeroize::Zeroizing::new(
        papeo_core::sync::open(key, &aad(hold, &env.account, env.created), &env.sealed).ok()?,
    );
    let held: Held = serde_json::from_slice(&plain).ok()?;
    (held.account == env.account).then_some(held)
}

/// A chave da fila (lida do cofre uma vez; `create`: cria se não existe).
/// `Err`: o cofre não respondeu. O lock da chave fica preso durante a
/// consulta ao cofre: um `forget_all` no meio não deixa na memória a chave
/// que ele apagou. Nunca com o lock da fila nem o do estado.
fn key_of(app: &AppHandle, outbox: &Outbox, create: bool) -> Result<Option<SyncKey>, String> {
    let mut slot = outbox.key.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(key) = slot.clone() {
        return Ok(Some(key));
    }
    let key = vault_key::get(app, &outbox.source, create)?;
    slot.clone_from(&key);
    Ok(key)
}

/// Tira a chave da memória e, com o mesmo lock, do cofre (`delete`, R17).
fn drop_key(
    outbox: &Outbox,
    delete: impl FnOnce(&KeySource) -> Result<(), String>,
) -> Result<(), String> {
    let mut slot = outbox.key.lock().unwrap_or_else(|e| e.into_inner());
    *slot = None;
    delete(&outbox.source)
}

fn cached_key(outbox: &Outbox) -> Option<SyncKey> {
    outbox.key.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Grava só se `live` (conferido sob o lock da fila, que fica preso durante
/// a gravação): um `forget` que já passou não é desfeito por uma gravação
/// atrasada, e um que vem depois apaga o que foi gravado. `false`: não
/// gravou porque a entrada saiu da fila.
fn write_live(
    outbox: &Outbox,
    key: Option<&SyncKey>,
    hold: &str,
    held: &Held,
    live: impl FnOnce(&Queue) -> bool,
) -> Result<bool, String> {
    let queue = outbox.queue.lock().unwrap_or_else(|e| e.into_inner());
    if !live(&queue) {
        return Ok(false);
    }
    write(&outbox.dir, key, hold, held).map(|()| true)
}

/// Lê e abre um arquivo da fila. `None`: não abre (sem a chave, outra
/// chave, estragado, outro formato).
fn read(path: &Path, hold: &str, key: Option<&SyncKey>) -> Option<Held> {
    match Disk::parse(&std::fs::read(path).ok()?)? {
        Disk::Plain(held) => Some(*held),
        Disk::Sealed(env) => open_env(&env, hold, key?),
        Disk::Unknown { .. } => None,
    }
}

/// Há algum arquivo da versão anterior (em texto) na pasta?
fn has_plain(dir: &Path) -> bool {
    entries(dir).iter().any(|(_, path)| {
        std::fs::read(path)
            .ok()
            .and_then(|b| Disk::parse(&b))
            .is_some_and(|d| matches!(d, Disk::Plain(_)))
    })
}

/// Arquivos da fila: (id, caminho).
fn entries(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(list) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    list.flatten()
        .filter_map(|e| {
            let path = e.path();
            let stem = path.file_stem()?.to_str()?.to_owned();
            (path.extension()? == "json" && valid_id(&stem)).then_some((stem, path))
        })
        .collect()
}

/// Apaga ao abrir as sobras antigas e as de conteúdo inválido. Nunca por
/// conta: a configuração pode ter vindo dos padrões de recuperação
/// (`services.json` ilegível) e não dizer quais contas existem; as de uma
/// conta removida saem em `forget`, quando há certeza. Uma falha de leitura
/// do arquivo (preso, sem permissão) também nunca apaga. Com a chave, o
/// arquivo em texto da versão anterior é regravado cifrado e o cifrado que
/// não abre com ela sai (R16); sem a chave, ficam como estão.
fn prune(dir: &Path, now: u64, key: Option<&SyncKey>) {
    for (hold, path) in entries(dir) {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Some(disk) = Disk::parse(&bytes) else {
            let _ = std::fs::remove_file(&path);
            continue;
        };
        let (_, created) = disk.head();
        if now.saturating_sub(created) >= KEEP_SECS {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let Some(key) = key else {
            continue;
        };
        match &disk {
            Disk::Plain(held) => {
                // Regrava por cima (troca atômica do `write_private`).
                if let Err(err) = write(dir, Some(key), &hold, held) {
                    eprintln!("papeo: não deu para cifrar um e-mail não enviado: {err}");
                }
            }
            Disk::Sealed(env) => {
                if open_env(env, &hold, key).is_none() {
                    let _ = std::fs::remove_file(&path);
                }
            }
            Disk::Unknown { .. } => {}
        }
    }
    // Gravação interrompida pelo meio (`write_private`).
    if let Ok(list) = std::fs::read_dir(dir) {
        for e in list.flatten() {
            if e.path().extension().is_some_and(|x| x == "tmp-papeo") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

pub fn init(app: &AppHandle, local_data: &Path) {
    init_with(app, local_data, KeySource::Vault(KEY_ID));
}

/// Autoteste: chave só na memória (nada no cofre do sistema).
#[cfg(feature = "selftest")]
pub fn init_test(app: &AppHandle, local_data: &Path) {
    init_with(app, local_data, KeySource::Memory(Mutex::new(None)));
}

fn init_with(app: &AppHandle, local_data: &Path, source: KeySource) {
    let outbox = Outbox {
        dir: local_data.join("outbox"),
        source,
        key: Mutex::new(None),
        queue: Mutex::new(Queue::default()),
    };
    // A chave só é criada se houver o que migrar (R16).
    let key = match key_of(app, &outbox, has_plain(&outbox.dir)) {
        Ok(key) => key,
        Err(err) => {
            eprintln!("papeo: chave da fila de envio indisponível: {err}");
            None
        }
    };
    prune(&outbox.dir, now(), key.as_ref());
    app.manage(outbox);
}

/// Conta removida ou com os dados apagados: tira da espera os envios dela
/// (não saem mais), marca os que estão no SMTP para não gravarem mais nada
/// e apaga os arquivos guardados. Um envio já em curso no SMTP não pode ser
/// desfeito. `Err`: algum arquivo da conta não pôde ser apagado.
pub fn forget(app: &AppHandle, id: &str) -> Result<(), String> {
    let Ok(outbox) = outbox(app) else {
        return Ok(());
    };
    let (accounts, result) = forget_in(&outbox, Some(id));
    for account in accounts {
        changed(app, &account);
    }
    result
}

/// "Esqueci o PIN": a fila inteira sai, de todas as contas, inclusive
/// arquivos de contas que não existem mais (órfãos), ilegíveis ou pela
/// metade. `Err`: algum arquivo não pôde ser apagado.
pub fn forget_all(app: &AppHandle) -> Result<(), String> {
    let Ok(outbox) = outbox(app) else {
        return Ok(());
    };
    let (accounts, result) = forget_in(&outbox, None);
    for account in accounts {
        changed(app, &account);
    }
    // A chave sai também (R17).
    let key = drop_key(&outbox, |source| vault_key::delete(app, source));
    result.and(key)
}

/// `only`: só a conta; `None`: tudo. Devolve as contas cuja espera mudou.
fn forget_in(outbox: &Outbox, only: Option<&str>) -> (Vec<String>, Result<(), String>) {
    let matches = |account: &str| only.is_none_or(|id| id == account);
    let (cancelled, accounts) = {
        let mut queue = outbox.queue.lock().unwrap_or_else(|e| e.into_inner());
        queue.forgets += 1;
        let mut cancelled: Vec<String> = Vec::new();
        let mut accounts: Vec<String> = Vec::new();
        queue.waiting.retain(|hold, w| {
            let keep = !matches(&w.account);
            if !keep {
                cancelled.push(hold.clone());
                if !accounts.contains(&w.account) {
                    accounts.push(w.account.clone());
                }
            }
            keep
        });
        queue.sending.retain(|hold, account| {
            let keep = !matches(account);
            if !keep {
                cancelled.push(hold.clone());
            }
            keep
        });
        (cancelled, accounts)
    };
    let mut failed = None;
    let mut fail = |err: std::io::Error| {
        if err.kind() != std::io::ErrorKind::NotFound {
            failed.get_or_insert(err.to_string());
        }
    };
    match only {
        Some(id) => {
            for (hold, path) in entries(&outbox.dir) {
                let mine = cancelled.contains(&hold)
                    || match std::fs::read(&path) {
                        // A conta fica fora da cifra: não precisa do cofre.
                        Ok(bytes) => Disk::parse(&bytes).is_some_and(|d| d.head().0 == id),
                        // Sem ler, não dá para saber de quem é; sem
                        // certeza, falha.
                        Err(err) => {
                            fail(err);
                            false
                        }
                    };
                if mine {
                    if let Err(err) = std::fs::remove_file(&path) {
                        fail(err);
                    }
                }
            }
        }
        // Tudo o que está na pasta, sem precisar ler (órfão, ilegível,
        // gravação pela metade).
        None => match std::fs::read_dir(&outbox.dir) {
            Ok(list) => {
                for e in list {
                    match e {
                        Ok(e) => {
                            let path = e.path();
                            let gone = if path.is_dir() {
                                std::fs::remove_dir_all(&path)
                            } else {
                                std::fs::remove_file(&path)
                            };
                            if let Err(err) = gone {
                                fail(err);
                            }
                        }
                        Err(err) => fail(err),
                    }
                }
            }
            Err(err) => fail(err),
        },
    }
    let result = match failed {
        Some(err) => Err(trf(
            "Não deu para apagar os e-mails não enviados: {erro}",
            &[("erro", &err)],
        )),
        None => Ok(()),
    };
    (accounts, result)
}

fn outbox(app: &AppHandle) -> Result<tauri::State<'_, Outbox>, String> {
    app.try_state::<Outbox>()
        .ok_or_else(|| tr("Fila de envio indisponível.").to_owned())
}

/// Entra na espera com a conta conferida por `check` (fora do lock da fila,
/// que nunca é preso junto com o `AppState::lock()`). Um `forget` (conta
/// removida, dados apagados, "Esqueci o PIN") entre conferir e entrar
/// obriga a conferir de novo: a conta já saiu da configuração antes do
/// `forget`, então a nova conferência recusa.
fn enqueue(
    outbox: &Outbox,
    mut check: impl FnMut() -> Result<String, String>,
    entry: impl Fn(&str) -> (String, Waiting),
) -> Result<String, String> {
    loop {
        let seen = outbox
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .forgets;
        let from = check()?;
        let mut queue = outbox.queue.lock().unwrap_or_else(|e| e.into_inner());
        if queue.forgets != seen {
            continue;
        }
        let (hold, mut waiting) = entry(&from);
        waiting.draft.accept()?;
        queue.waiting.insert(hold, waiting);
        return Ok(from);
    }
}

enum Origin {
    Editor,
    Scheduled,
}

/// A fila de agendados só pode apagar sua cópia após a gravação na
/// fila de desfazer. O envio novo pelo editor mantém a regra de R15.
fn recovery_key(
    origin: Origin,
    key: Result<Option<SyncKey>, String>,
) -> Result<Option<SyncKey>, String> {
    match (origin, key) {
        (_, Ok(Some(key))) => Ok(Some(key)),
        (Origin::Scheduled, _) => Err(tr("Cofre de senhas indisponível.").into()),
        (Origin::Editor, missing) => {
            if let Err(err) = missing {
                eprintln!("papeo: chave da fila de envio indisponível: {err}");
            }
            Ok(None)
        }
    }
}

pub fn hold(app: &AppHandle, id: String, draft: Draft) -> Result<Hold, String> {
    hold_from(app, id, draft, Origin::Editor)
}

pub(crate) fn hold_scheduled(app: &AppHandle, id: String, draft: Draft) -> Result<Hold, String> {
    hold_from(app, id, draft, Origin::Scheduled)
}

/// Confere o e-mail, guarda e agenda o envio para o fim da espera.
fn hold_from(app: &AppHandle, id: String, draft: Draft, origin: Origin) -> Result<Hold, String> {
    mailbox::validate(app, &id, &draft)?;
    let secs = app
        .state::<AppState>()
        .lock()
        .config
        .settings
        .mail_undo_secs;
    let outbox = outbox(app)?;
    let hold_id = new_id();
    // Antes de entrar na fila e fora do lock dela.
    let key = recovery_key(origin, key_of(app, &outbox, true))?;
    // Na fila antes do arquivo: `unsent` nunca vê o arquivo como sobra.
    let from = enqueue(
        &outbox,
        || {
            let from = crate::relay::fingerprint(app, &id)?;
            if draft.owner.is_some() {
                mailbox::interactive_draft(app, &id, &draft)?;
            }
            Ok(from)
        },
        |from| {
            (
                hold_id.clone(),
                Waiting {
                    account: id.clone(),
                    from: from.to_owned(),
                    draft: draft.clone(),
                    due: std::time::Instant::now() + Duration::from_secs(secs.into()),
                },
            )
        },
    )?;
    let held = Held {
        account: id.clone(),
        from,
        draft,
        created: now(),
        sending: false,
        error: None,
    };
    // Só se ainda na espera: um `forget` no meio (conta removida, "Esqueci
    // o PIN") não ganha um arquivo depois de apagar a fila.
    match write_live(&outbox, key.as_ref(), &hold_id, &held, |q| {
        q.waiting.contains_key(&hold_id)
    }) {
        Ok(true) => {}
        Ok(false) => return Err(tr("O envio foi cancelado.").into()),
        Err(err) => {
            outbox
                .queue
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .waiting
                .remove(&hold_id);
            return Err(err);
        }
    }
    changed(app, &id);
    let app = app.clone();
    let fire_id = hold_id.clone();
    // Um thread por envio em espera (são poucos e curtos).
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(secs.into()));
        tauri::async_runtime::block_on(fire(app, fire_id));
    });
    Ok(Hold { hold_id, secs })
}

/// Fim da espera: envia, se ninguém desfez antes.
async fn fire(app: AppHandle, hold_id: String) {
    let Ok(outbox) = outbox(&app) else {
        return;
    };
    let taken = {
        let mut queue = outbox.queue.lock().unwrap_or_else(|e| e.into_inner());
        let taken = queue.waiting.remove(&hold_id);
        if let Some(w) = &taken {
            queue.sending.insert(hold_id.clone(), w.account.clone());
        }
        taken
    };
    let Some(Waiting {
        account: id,
        from,
        draft,
        ..
    }) = taken
    else {
        return;
    };
    changed(&app, &id);
    let dir = outbox.dir.clone();
    // A mesma de `hold` (sem ela, nada no disco); "Esqueci o PIN" no meio
    // tira a chave e a entrada.
    let key = cached_key(&outbox);
    let live = |q: &Queue| q.sending.contains_key(&hold_id);
    let held = |sending: bool, error: Option<String>| Held {
        account: id.clone(),
        from: from.clone(),
        draft: draft.clone(),
        created: now(),
        sending,
        error,
    };
    let result: Result<(), mailbox::SendFailure> = match crate::relay::fingerprint(&app, &id) {
        Err(error) => Err(error.into()),
        Ok(current) if current != from => Err(tr(
            "A conta de e-mail mudou durante a espera. Confira antes de enviar.",
        )
        .to_owned()
        .into()),
        Ok(_) => match write_live(&outbox, key.as_ref(), &hold_id, &held(true, None), live) {
            // Sem a marca, um fechamento no meio do envio viraria "não
            // enviado".
            Err(err) => Err(trf("Não deu para preparar o envio: {erro}", &[("erro", &err)]).into()),
            // Saiu da fila (`forget`) antes do SMTP: não envia.
            Ok(false) => Err(tr("O envio foi cancelado.").to_owned().into()),
            Ok(true) => {
                mailbox::send_full(app.clone(), id.clone(), draft.clone(), Some(from.clone())).await
            }
        },
    };
    let outcome = match result {
        Ok(()) => {
            let _ = std::fs::remove_file(path_of(&dir, &hold_id));
            Outcome {
                hold_id: hold_id.clone(),
                id,
                error: None,
                draft: None,
                maybe_sent: false,
            }
        }
        Err(failure) => {
            // O SMTP tinha o e-mail e não respondeu: pode ter saído. Fica
            // marcado como "enviando" (o mesmo de um fechamento no meio),
            // para o editor avisar antes de mandar de novo.
            let maybe_sent = failure.unsure;
            let error = failure.text;
            // Fica no disco até voltar ao editor (`taken`), a não ser que a
            // conta tenha saído do IMAP na espera (`forget`): aí o e-mail
            // não volta a ser gravado.
            // Só forget retira uma entrada viva. Mesmo se o cofre ou o disco
            // falhar agora, conserve a última versão confirmada, inclusive
            // a marca de envio incerto. O SMTP não participa da recuperação.
            let _ = write_live(
                &outbox,
                key.as_ref(),
                &hold_id,
                &held(maybe_sent, Some(error.clone())),
                live,
            );
            Outcome {
                hold_id: hold_id.clone(),
                id,
                error: Some(error),
                draft: Some(draft),
                maybe_sent,
            }
        }
    };
    let dropped = outbox
        .queue
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .sending
        .remove(&hold_id)
        .is_none();
    let mut outcome = outcome;
    if dropped {
        // A conta saiu (`forget`) no meio: o e-mail não volta ao editor.
        outcome.draft = None;
    }
    let _ = app.emit_to(UI_WEBVIEW, EVENT, &outcome);
    // Leitor da conta em janela separada (spec 32).
    let _ = app.emit_to(
        format!("{}{}", crate::detach::READER_PREFIX, outcome.id).as_str(),
        EVENT,
        &outcome,
    );
}

/// Desfaz: devolve o e-mail se ele ainda estava na espera. O arquivo fica
/// até o e-mail chegar ao editor (`taken`).
pub fn cancel(app: &AppHandle, hold_id: &str) -> Result<Option<Draft>, String> {
    let outbox = outbox(app)?;
    let taken = outbox
        .queue
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .waiting
        .remove(hold_id);
    if let Some(w) = &taken {
        changed(app, &w.account);
    }
    Ok(taken.map(|w| w.draft))
}

/// Envios da conta ainda na espera (o "Desfazer" em qualquer janela).
/// Há e-mail na espera do "desfazer" ou saindo agora, em qualquer conta:
/// reiniciar o app no meio deixaria o envio por fazer (spec 10, R11).
pub fn in_flight(app: &AppHandle) -> bool {
    let Ok(outbox) = outbox(app) else {
        return false;
    };
    let queue = outbox.queue.lock().unwrap_or_else(|e| e.into_inner());
    !queue.waiting.is_empty() || !queue.sending.is_empty()
}

pub fn waiting(app: &AppHandle, id: &str) -> Result<Vec<WaitingView>, String> {
    let outbox = outbox(app)?;
    let now = std::time::Instant::now();
    let owner = mailbox::sender_scope(app, id)?;
    let queue = outbox.queue.lock().unwrap_or_else(|e| e.into_inner());
    let mut list: Vec<(std::time::Instant, WaitingView)> = queue
        .waiting
        .iter()
        .filter(|(_, w)| w.account == id && mailbox::belongs_to(&owner, &w.draft, &w.from))
        .map(|(hold, w)| {
            (
                w.due,
                WaitingView {
                    hold_id: hold.clone(),
                    subject: w.draft.subject.clone(),
                    left_ms: u64::try_from(w.due.saturating_duration_since(now).as_millis())
                        .unwrap_or(u64::MAX),
                },
            )
        })
        .collect();
    list.sort_by_key(|(due, _)| *due);
    Ok(list.into_iter().map(|(_, v)| v).collect())
}

/// Avisa as janelas da conta que a espera mudou.
fn changed(app: &AppHandle, id: &str) {
    #[derive(Clone, Serialize)]
    struct Changed<'a> {
        id: &'a str,
    }
    let _ = app.emit_to(UI_WEBVIEW, CHANGED, Changed { id });
    let _ = app.emit_to(
        format!("{}{id}", crate::detach::READER_PREFIX).as_str(),
        CHANGED,
        Changed { id },
    );
}

/// Ids na espera ou sendo enviados agora.
fn busy(outbox: &Outbox) -> HashSet<String> {
    let queue = outbox.queue.lock().unwrap_or_else(|e| e.into_inner());
    queue
        .waiting
        .keys()
        .chain(queue.sending.keys())
        .cloned()
        .collect()
}

/// E-mails guardados da conta que ainda não voltaram ao editor (desfeitos,
/// com falha ou de uma sessão anterior). Continuam no disco até `taken`.
pub fn unsent(app: &AppHandle, id: &str) -> Result<Vec<Unsent>, String> {
    let outbox = outbox(app)?;
    // Sem a chave, os cifrados não aparecem (ficam para quando o cofre
    // voltar); os em texto da versão anterior aparecem.
    let key = key_of(app, &outbox, false).ok().flatten();
    let busy = busy(&outbox);
    let owner = mailbox::sender_scope(app, id)?;
    let mut found: Vec<(u64, Unsent)> = Vec::new();
    for (hold, path) in entries(&outbox.dir) {
        if busy.contains(&hold) {
            continue;
        }
        let Some(held) = read(&path, &hold, key.as_ref()) else {
            continue;
        };
        if held.account != id || !mailbox::belongs_to(&owner, &held.draft, &held.from) {
            continue;
        }
        found.push((
            held.created,
            Unsent {
                hold_id: hold,
                draft: held.draft,
                maybe_sent: held.sending,
                error: held.error,
            },
        ));
    }
    found.sort_by_key(|(created, _)| *created);
    Ok(found.into_iter().map(|(_, u)| u).collect())
}

/// O e-mail voltou ao editor: apaga o arquivo guardado.
pub fn taken(app: &AppHandle, hold_id: &str) -> Result<(), String> {
    let outbox = outbox(app)?;
    if valid_id(hold_id) && !busy(&outbox).contains(hold_id) {
        let _ = std::fs::remove_file(path_of(&outbox.dir, hold_id));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(subject: &str) -> Draft {
        serde_json::from_value(serde_json::json!({
            "to": ["a@x.com"],
            "subject": subject,
            "body": "oi",
            "attachments": [{"name": "a.txt", "mime": "text/plain", "data": "b2k="}],
        }))
        .unwrap()
    }

    #[test]
    fn scheduled_transfer_cannot_fall_back_to_memory() {
        assert!(recovery_key(Origin::Scheduled, Err("indisponível".into())).is_err());
        assert!(recovery_key(Origin::Scheduled, Ok(None)).is_err());
        assert!(recovery_key(Origin::Scheduled, Ok(Some(k())))
            .unwrap()
            .is_some());
        assert!(recovery_key(Origin::Editor, Ok(None)).unwrap().is_none());
        assert!(recovery_key(Origin::Editor, Err("indisponível".into()))
            .unwrap()
            .is_none());
    }

    fn k() -> SyncKey {
        SyncKey::from_bytes([7; 32])
    }

    fn test_outbox(dir: PathBuf) -> Outbox {
        Outbox {
            dir,
            source: KeySource::Memory(Mutex::new(None)),
            key: Mutex::new(Some(k())),
            queue: Mutex::new(Queue::default()),
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("papeo-outbox-{name}-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn ids_are_hex_only() {
        let id = new_id();
        assert!(valid_id(&id));
        assert!(!valid_id("../../etc/passwd"));
        assert!(!valid_id(&id.to_uppercase()));
        assert!(!valid_id(&id[..10]));
    }

    #[test]
    fn file_round_trip_keeps_the_draft() {
        let dir = temp_dir("rt");
        let id = new_id();
        let held = Held {
            account: "svc-1".into(),
            draft: draft("Olá"),
            created: 10,
            sending: true,
            error: Some("falhou".into()),
            from: "a@x.com@imap.x.com:993".into(),
        };
        write(&dir, Some(&k()), &id, &held).unwrap();
        let back = read(&path_of(&dir, &id), &id, Some(&k())).unwrap();
        assert_eq!(back.account, "svc-1");
        assert_eq!(back.draft.subject, "Olá");
        assert_eq!(back.draft.attachments[0].data, "b2k=");
        assert!(back.sending);
        assert_eq!(back.error.as_deref(), Some("falhou"));
        assert_eq!(back.from, "a@x.com@imap.x.com:993");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(path_of(&dir, &id))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_drops_old_orphan_and_broken_files() {
        let dir = temp_dir("prune");
        let now = 100 * 24 * 60 * 60;
        let put = |account: &str, created: u64| {
            let id = new_id();
            let held = Held {
                account: account.into(),
                draft: draft("x"),
                created,
                sending: false,
                error: None,
                from: String::new(),
            };
            write(&dir, Some(&k()), &id, &held).unwrap();
            id
        };
        let fresh = put("svc-1", now - 60);
        let old = put("svc-1", now - KEEP_SECS - 1);
        let orphan = put("svc-gone", now - 60);
        let broken = new_id();
        std::fs::write(path_of(&dir, &broken), b"{").unwrap();
        std::fs::write(dir.join("x.tmp-papeo"), b"").unwrap();
        prune(&dir, now, Some(&k()));
        let left: HashSet<String> = entries(&dir).into_iter().map(|(id, _)| id).collect();
        assert!(left.contains(&fresh));
        assert!(!left.contains(&old));
        // Conta desconhecida ao abrir: fica (só `forget` apaga por conta).
        assert!(left.contains(&orphan));
        assert!(!left.contains(&broken));
        assert!(!dir.join("x.tmp-papeo").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn held(account: &str) -> Held {
        Held {
            account: account.into(),
            draft: draft("x"),
            created: now(),
            sending: false,
            error: None,
            from: String::new(),
        }
    }

    #[test]
    fn failed_recovery_write_keeps_the_last_uncertain_send() {
        let dir = temp_dir("recovery-error");
        let outbox = test_outbox(dir.clone());
        let id = new_id();
        outbox
            .queue
            .lock()
            .unwrap()
            .sending
            .insert(id.clone(), "svc-a".into());
        let live = |q: &Queue| q.sending.contains_key(&id);
        let mut item = held("svc-a");
        item.sending = true;
        assert!(write_live(&outbox, Some(&k()), &id, &item, live).unwrap());
        let path = path_of(&dir, &id);
        let blocked = path.with_extension("tmp-papeo");
        std::fs::create_dir(&blocked).unwrap();
        item.error = Some("sem acesso ao cofre".into());
        assert!(write_live(&outbox, Some(&k()), &id, &item, live).is_err());
        let previous = read(&path, &id, Some(&k())).unwrap();
        assert!(previous.sending);
        assert_eq!(previous.draft.subject, item.draft.subject);
        std::fs::remove_dir(blocked).unwrap();
        assert!(write_live(&outbox, Some(&k()), &id, &item, live).unwrap());
        assert_eq!(read(&path, &id, Some(&k())).unwrap().error, item.error);
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn waiting(account: &str) -> Waiting {
        Waiting {
            account: account.into(),
            from: String::new(),
            draft: draft("x"),
            due: std::time::Instant::now() + Duration::from_secs(60),
        }
    }

    #[test]
    fn mode_switch_during_enqueue_does_not_accept_a_previous_click() {
        let dir = temp_dir("revoked");
        let outbox = test_outbox(dir.clone());
        let owner = papeo_core::communication::Scope::of(
            &papeo_core::Service::new(papeo_core::ServiceKind::Gmail, None, None).unwrap(),
        );
        let mut access = papeo_core::communication::MailAccess::default();
        let pending = access.grant(&owner);
        let result = enqueue(
            &outbox,
            || {
                access.retain(|_| false);
                assert!(access.grant(&owner).active());
                Ok("a@host:993".into())
            },
            |_| {
                let mut entry = waiting("svc-a");
                entry.draft.permit = Some(pending.clone());
                (new_id(), entry)
            },
        );
        assert!(result.is_err());
        assert!(outbox.queue.lock().unwrap().waiting.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// `hold` conferiu a conta e, antes de entrar na espera, veio um
    /// `forget` (que já tirou a conta da configuração): confere de novo,
    /// recusa e não deixa nada na fila nem no disco.
    #[test]
    fn forget_between_check_and_enqueue_is_not_undone() {
        let dir = temp_dir("hold-race");
        let outbox = test_outbox(dir.clone());
        let mut configured = true;
        let mut checks = 0;
        let hold = new_id();
        let result = enqueue(
            &outbox,
            || {
                checks += 1;
                if !configured {
                    return Err("sem conta".into());
                }
                // Primeira conferência ok; o `forget` chega logo depois
                // (a conta já saiu da configuração).
                configured = false;
                let (_, r) = forget_in(&outbox, Some("svc-a"));
                r.map(|()| "a@host:993".to_owned())
            },
            |from| {
                let mut w = waiting("svc-a");
                w.from = from.to_owned();
                (hold.clone(), w)
            },
        );
        assert_eq!(result, Err("sem conta".into()));
        assert_eq!(checks, 2);
        assert!(outbox.queue.lock().unwrap().waiting.is_empty());
        let live = |q: &Queue| q.waiting.contains_key(&hold);
        assert!(!write_live(&outbox, Some(&k()), &hold, &held("svc-a"), live).unwrap());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);

        // Sem `forget` no meio: entra na primeira.
        let mut checks = 0;
        let result = enqueue(
            &outbox,
            || {
                checks += 1;
                Ok("a@host:993".to_owned())
            },
            |_| (hold.clone(), waiting("svc-a")),
        );
        assert_eq!(result, Ok("a@host:993".into()));
        assert_eq!(checks, 1);
        assert!(outbox.queue.lock().unwrap().waiting.contains_key(&hold));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// "Esqueci o PIN" em estado isolado: a fila inteira sai (espera, envio
    /// em curso, arquivo de conta que não existe mais, ilegível, pela
    /// metade) e nenhuma gravação atrasada volta a criar arquivo.
    #[test]
    fn forget_all_clears_everything_and_late_writes_are_dropped() {
        let dir = temp_dir("forget-all");
        let outbox = test_outbox(dir.clone());
        // Na espera (conta A), enviando agora (conta B), sobra de conta
        // removida (órfã), arquivo ilegível e gravação interrompida.
        let (wait_id, send_id, orphan_id, broken_id) = (new_id(), new_id(), new_id(), new_id());
        {
            let mut q = outbox.queue.lock().unwrap();
            q.waiting.insert(wait_id.clone(), waiting("svc-a"));
            q.sending.insert(send_id.clone(), "svc-b".into());
        }
        write(&dir, Some(&k()), &wait_id, &held("svc-a")).unwrap();
        write(&dir, Some(&k()), &send_id, &held("svc-b")).unwrap();
        write(&dir, Some(&k()), &orphan_id, &held("svc-removida")).unwrap();
        std::fs::write(path_of(&dir, &broken_id), b"{").unwrap();
        std::fs::write(dir.join("y.tmp-papeo"), b"pela metade").unwrap();

        let (accounts, result) = forget_in(&outbox, None);
        result.unwrap();
        assert_eq!(accounts, vec!["svc-a".to_owned()]);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        {
            let q = outbox.queue.lock().unwrap();
            assert!(q.waiting.is_empty());
            assert!(q.sending.is_empty());
        }
        // O envio que estava no SMTP termina depois: a marca de erro (ou de
        // "enviando") não é gravada; o agendamento atrasado também não.
        let live_send = |q: &Queue| q.sending.contains_key(&send_id);
        assert!(!write_live(&outbox, Some(&k()), &send_id, &held("svc-b"), live_send).unwrap());
        let live_wait = |q: &Queue| q.waiting.contains_key(&wait_id);
        assert!(!write_live(&outbox, Some(&k()), &wait_id, &held("svc-a"), live_wait).unwrap());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Conta removida: só os dela saem; os de outra conta ficam e continuam
    /// gravando. Sem ler um arquivo, não dá para saber de quem é: falha.
    #[test]
    fn forget_one_account_keeps_the_others() {
        let dir = temp_dir("forget-one");
        let outbox = test_outbox(dir.clone());
        let (mine, other, mine_sending) = (new_id(), new_id(), new_id());
        {
            let mut q = outbox.queue.lock().unwrap();
            q.waiting.insert(other.clone(), waiting("svc-b"));
            q.sending.insert(mine_sending.clone(), "svc-a".into());
        }
        write(&dir, Some(&k()), &mine, &held("svc-a")).unwrap();
        write(&dir, Some(&k()), &other, &held("svc-b")).unwrap();
        write(&dir, Some(&k()), &mine_sending, &held("svc-a")).unwrap();
        let (_, result) = forget_in(&outbox, Some("svc-a"));
        result.unwrap();
        let left: HashSet<String> = entries(&dir).into_iter().map(|(id, _)| id).collect();
        assert_eq!(left, HashSet::from([other.clone()]));
        assert!(outbox.queue.lock().unwrap().sending.is_empty());
        let live = |q: &Queue| q.waiting.contains_key(&other);
        assert!(write_live(&outbox, Some(&k()), &other, &held("svc-b"), live).unwrap());
        #[cfg(unix)]
        {
            // Ilegível (sem permissão): `forget` de uma conta não sabe de
            // quem é e avisa; o de tudo apaga sem ler.
            use std::os::unix::fs::PermissionsExt;
            let locked = new_id();
            write(&dir, Some(&k()), &locked, &held("svc-a")).unwrap();
            let path = path_of(&dir, &locked);
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
            let readable = std::fs::read(&path).is_ok(); // root lê tudo
            let (_, result) = forget_in(&outbox, Some("svc-a"));
            assert_eq!(result.is_err(), !readable);
            let (_, result) = forget_in(&outbox, None);
            result.unwrap();
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn secret_draft() -> Draft {
        serde_json::from_value(serde_json::json!({
            "to": ["destino@segredo.example"],
            "subject": "assunto-sigiloso",
            "body": "corpo-sigiloso",
            "attachments": [{"name": "anexo-sigiloso.txt", "mime": "text/plain", "data": "Y29udGV1ZG8tc2lnaWxvc28="}],
        }))
        .unwrap()
    }

    fn secret_held(account: &str) -> Held {
        Held {
            draft: secret_draft(),
            ..held(account)
        }
    }

    fn assert_no_plain_text(bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        for word in [
            "destino@segredo",
            "assunto-sigiloso",
            "corpo-sigiloso",
            "anexo-sigiloso",
            "Y29udGV1ZG8tc2lnaWxvc28",
        ] {
            assert!(!text.contains(word), "{word} em texto no arquivo");
        }
    }

    /// R14: nada do e-mail em texto no arquivo; abre de volta com a chave.
    #[test]
    fn sealed_file_hides_the_draft() {
        let dir = temp_dir("sealed");
        let id = new_id();
        write(&dir, Some(&k()), &id, &secret_held("svc-a")).unwrap();
        let bytes = std::fs::read(path_of(&dir, &id)).unwrap();
        assert_no_plain_text(&bytes);
        assert!(matches!(Disk::parse(&bytes), Some(Disk::Sealed(_))));
        let back = read(&path_of(&dir, &id), &id, Some(&k())).unwrap();
        assert_eq!(back.draft.subject, "assunto-sigiloso");
        assert_eq!(back.draft.body, "corpo-sigiloso");
        // Sem a chave ou com outra, não abre.
        assert!(read(&path_of(&dir, &id), &id, None).is_none());
        let other = SyncKey::from_bytes([8; 32]);
        assert!(read(&path_of(&dir, &id), &id, Some(&other)).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R14: a conta, a hora e o nome do arquivo ficam ligados à cifra.
    #[test]
    fn sealed_file_is_bound_to_account_and_id() {
        let dir = temp_dir("bound");
        let id = new_id();
        write(&dir, Some(&k()), &id, &secret_held("svc-a")).unwrap();
        let bytes = std::fs::read(path_of(&dir, &id)).unwrap();
        // Outro nome de arquivo.
        let moved = new_id();
        std::fs::write(path_of(&dir, &moved), &bytes).unwrap();
        assert!(read(&path_of(&dir, &moved), &moved, Some(&k())).is_none());
        // Outra conta ou outra hora no envelope.
        let mut env: Envelope = serde_json::from_slice(&bytes).unwrap();
        env.account = "svc-b".into();
        std::fs::write(path_of(&dir, &id), serde_json::to_vec(&env).unwrap()).unwrap();
        assert!(read(&path_of(&dir, &id), &id, Some(&k())).is_none());
        let mut env: Envelope = serde_json::from_slice(&bytes).unwrap();
        env.created += 1;
        std::fs::write(path_of(&dir, &id), serde_json::to_vec(&env).unwrap()).unwrap();
        assert!(read(&path_of(&dir, &id), &id, Some(&k())).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R15: sem a chave, nada vai ao disco e a gravação não falha.
    #[test]
    fn no_key_keeps_nothing_on_disk() {
        let dir = temp_dir("nokey");
        let outbox = test_outbox(dir.clone());
        let id = new_id();
        outbox
            .queue
            .lock()
            .unwrap()
            .waiting
            .insert(id.clone(), waiting("svc-a"));
        let live = |q: &Queue| q.waiting.contains_key(&id);
        assert!(write_live(&outbox, None, &id, &secret_held("svc-a"), live).unwrap());
        write(&dir, None, &id, &secret_held("svc-a")).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn write_plain(dir: &Path, id: &str, held: &Held) {
        let body = serde_json::to_vec(held).unwrap();
        crate::secrets::write_private(&path_of(dir, id), &body).unwrap();
    }

    /// R16: o arquivo em texto da versão anterior é regravado cifrado ao
    /// abrir e continua legível.
    #[test]
    fn prune_migrates_plain_files() {
        let dir = temp_dir("migrate");
        let id = new_id();
        write_plain(&dir, &id, &secret_held("svc-a"));
        assert!(has_plain(&dir));
        prune(&dir, now(), Some(&k()));
        assert!(!has_plain(&dir));
        let bytes = std::fs::read(path_of(&dir, &id)).unwrap();
        assert_no_plain_text(&bytes);
        let back = read(&path_of(&dir, &id), &id, Some(&k())).unwrap();
        assert_eq!(back.account, "svc-a");
        assert_eq!(back.draft.subject, "assunto-sigiloso");
        assert!(!dir.join(format!("{id}.tmp-papeo")).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R16: sem a chave, o texto fica para a próxima abertura e o cifrado
    /// não é apagado; com outra chave, o cifrado que não abre sai. A
    /// limpeza de 30 dias vale sem a chave.
    #[test]
    fn prune_keeps_plain_without_key() {
        let dir = temp_dir("prune-nokey");
        let plain = new_id();
        write_plain(&dir, &plain, &secret_held("svc-a"));
        let sealed = new_id();
        write(&dir, Some(&k()), &sealed, &held("svc-a")).unwrap();
        let old = new_id();
        let mut aged = held("svc-a");
        aged.created = now() - KEEP_SECS - 1;
        write(&dir, Some(&k()), &old, &aged).unwrap();
        let future = new_id();
        std::fs::write(
            path_of(&dir, &future),
            format!(
                r#"{{"v":2,"account":"svc-a","created":{},"sealed":{{"nonce":"","data":""}}}}"#,
                now()
            ),
        )
        .unwrap();
        // De outra versão e com mais de 30 dias: sai mesmo sem abrir.
        let future_old = new_id();
        std::fs::write(
            path_of(&dir, &future_old),
            br#"{"v":2,"account":"svc-a","created":0,"sealed":{"nonce":"","data":""}}"#,
        )
        .unwrap();
        prune(&dir, now(), None);
        let left: HashSet<String> = entries(&dir).into_iter().map(|(id, _)| id).collect();
        assert_eq!(
            left,
            HashSet::from([plain.clone(), sealed.clone(), future.clone()])
        );
        assert!(has_plain(&dir));
        let other = SyncKey::from_bytes([8; 32]);
        prune(&dir, now(), Some(&other));
        let left: HashSet<String> = entries(&dir).into_iter().map(|(id, _)| id).collect();
        // O cifrado com a chave antiga não abre mais: sai; o texto vira
        // cifrado com a atual; o de outra versão fica.
        assert_eq!(left, HashSet::from([plain.clone(), future.clone()]));
        assert!(read(&path_of(&dir, &plain), &plain, Some(&other)).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B3 da revisão: arquivo de outra versão sai com o `forget` da conta.
    #[test]
    fn forget_reaches_other_versions_and_plain_files() {
        let dir = temp_dir("forget-versions");
        let outbox = test_outbox(dir.clone());
        let (future, plain, other) = (new_id(), new_id(), new_id());
        std::fs::write(
            path_of(&dir, &future),
            br#"{"v":2,"account":"svc-a","created":1,"sealed":{"nonce":"","data":""}}"#,
        )
        .unwrap();
        write_plain(&dir, &plain, &held("svc-a"));
        write(&dir, Some(&k()), &other, &held("svc-b")).unwrap();
        // Sem a chave na memória: a conta está fora da cifra.
        *outbox.key.lock().unwrap() = None;
        forget_in(&outbox, Some("svc-a")).1.unwrap();
        let left: HashSet<String> = entries(&dir).into_iter().map(|(id, _)| id).collect();
        assert_eq!(left, HashSet::from([other]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R17 e B1/B2 da revisão: "Esqueci o PIN" tira a chave da memória e
    /// do cofre; a leitura seguinte não acha chave nenhuma.
    #[test]
    fn forget_all_drops_the_key() {
        let dir = temp_dir("drop-key");
        let outbox = Outbox {
            source: KeySource::Memory(Mutex::new(Some([7; 32]))),
            ..test_outbox(dir.clone())
        };
        let mut deleted = false;
        drop_key(&outbox, |source| {
            deleted = true;
            match source {
                KeySource::Memory(mem) => {
                    *mem.lock().unwrap() = None;
                    Ok(())
                }
                KeySource::Vault(_) => unreachable!(),
            }
        })
        .unwrap();
        assert!(deleted);
        assert!(cached_key(&outbox).is_none());
        match &outbox.source {
            KeySource::Memory(mem) => assert!(mem.lock().unwrap().is_none()),
            KeySource::Vault(_) => unreachable!(),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
