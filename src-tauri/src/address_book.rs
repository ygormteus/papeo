//! Endereços conhecidos de cada conta de e-mail (spec 25), em
//! `mail-contacts.json` na pasta de dados: só neste computador, fora do
//! backup. Lock próprio (nunca junto do `AppState`); grava a cada 15 s se
//! algo mudou.

use papeo_core::address_book::{AddressBook, Seen};
use papeo_core::mailbox::Addr;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager};

pub struct MailContacts {
    path: PathBuf,
    inner: Mutex<Inner>,
    /// Uma gravação por vez (o arquivo temporário é um só).
    saving: Mutex<()>,
}

#[derive(Default)]
struct Inner {
    book: Option<AddressBook>,
    dirty: bool,
    /// Contas lendo os enviados antigos agora. `forget` tira a conta daqui:
    /// uma leitura que termine depois não marca nada.
    backfilling: Vec<String>,
    /// Quantos `forget` já passaram: quem conferiu a conta fora deste lock
    /// (`note`) descarta o que leu se algum passou no meio.
    forgets: u64,
}

pub fn init(app: &AppHandle, path: PathBuf) {
    app.manage(MailContacts {
        path,
        inner: Mutex::new(Inner::default()),
        saving: Mutex::new(()),
    });
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(15));
        save(&app);
    });
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn with_book<T>(app: &AppHandle, f: impl FnOnce(&mut AddressBook, &mut Inner) -> T) -> T {
    with_book_in(&app.state::<MailContacts>(), f)
}

fn with_book_in<T>(
    contacts: &MailContacts,
    f: impl FnOnce(&mut AddressBook, &mut Inner) -> T,
) -> T {
    let mut inner = contacts.inner.lock().unwrap_or_else(|e| e.into_inner());
    let mut book = inner.book.take().unwrap_or_else(|| {
        std::fs::read(&contacts.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    });
    let result = f(&mut book, &mut inner);
    inner.book = Some(book);
    result
}

/// Grava, se algo mudou desde a última vez.
pub fn save(app: &AppHandle) {
    if let Err(err) = save_checked(app) {
        eprintln!("papeo: não deu para gravar os contatos do e-mail: {err}");
    }
}

/// Como `save`, devolvendo a falha (a mudança volta a ficar pendente).
fn save_checked(app: &AppHandle) -> Result<(), String> {
    let contacts = app.state::<MailContacts>();
    let _saving = contacts.saving.lock().unwrap_or_else(|e| e.into_inner());
    let body = with_book(app, |book, inner| {
        if !inner.dirty {
            return None;
        }
        inner.dirty = false;
        serde_json::to_vec(book).ok()
    });
    let Some(body) = body else {
        return Ok(());
    };
    papeo_core::write_atomic(&contacts.path, &body).inspect_err(|_| {
        // Tenta de novo na próxima gravação.
        contacts
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .dirty = true;
    })
}

/// Registra endereços vistos na conta `id` (`own`: o endereço da conta).
pub fn note<'a>(
    app: &AppHandle,
    id: &str,
    own: &str,
    seen: impl IntoIterator<Item = (&'a Addr, Seen)>,
) {
    // Uma leitura que terminou depois de a conta sair do IMAP (removida,
    // dados apagados, "Esqueci o PIN") não grava os endereços de volta. A
    // conta é conferida sem o lock daqui (nunca junto do `AppState`); um
    // `forget` entre a conferência e a anotação a descarta (quem chama
    // `forget` já tirou a conta da configuração antes).
    let has_mail = || crate::mail_cache::has_mail(app, id);
    note_in(&app.state::<MailContacts>(), has_mail, id, own, seen);
}

fn note_in<'a>(
    contacts: &MailContacts,
    has_mail: impl FnOnce() -> bool,
    id: &str,
    own: &str,
    seen: impl IntoIterator<Item = (&'a Addr, Seen)>,
) {
    let forgets = contacts
        .inner
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .forgets;
    if !has_mail() {
        return;
    }
    let when = now();
    with_book_in(contacts, |book, inner| {
        if inner.forgets != forgets {
            return;
        }
        let account = book.accounts.entry(id.to_owned()).or_default();
        for (addr, how) in seen {
            if account.note(addr, how, when, own) {
                inner.dirty = true;
            }
        }
    });
}

/// Endereços que combinam com `query`. `true` no segundo valor: falta ler
/// os enviados antigos desta conta (e ninguém está lendo).
pub fn search(app: &AppHandle, id: &str, query: &str) -> (Vec<Addr>, bool) {
    with_book(app, |book, inner| {
        let account = book.accounts.get(id);
        let found = account.map(|a| a.search(query, 8)).unwrap_or_default();
        let backfill =
            !account.is_some_and(|a| a.backfilled) && !inner.backfilling.iter().any(|b| b == id);
        if backfill {
            inner.backfilling.push(id.to_owned());
        }
        (found, backfill)
    })
}

/// Se o remetente pede atenção (spec 70); o segundo valor é o de `search`.
pub fn suspicion(
    app: &AppHandle,
    id: &str,
    from: &Addr,
) -> (Option<papeo_core::address_book::Suspicion>, bool) {
    let (_, backfill) = search(app, id, "");
    let found = with_book(app, |book, _| {
        // Conta sem endereços ainda confere o nome que mostra outro.
        book.accounts
            .get(id)
            .map_or_else(Default::default, Clone::clone)
            .suspicion(from)
    });
    (found, backfill)
}

/// "Conheço este endereço" (spec 70, R4).
pub fn trust(app: &AppHandle, id: &str, from: &Addr) -> bool {
    let contacts = app.state::<MailContacts>();
    let forgets = contacts
        .inner
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .forgets;
    // Como em `note`: a conta que saiu no meio não volta para o arquivo.
    if !crate::mail_cache::has_mail(app, id) {
        return false;
    }
    let when = now();
    with_book(app, |book, inner| {
        if inner.forgets != forgets {
            return false;
        }
        let known = book
            .accounts
            .entry(id.to_owned())
            .or_default()
            .trust(from, when);
        inner.dirty |= known;
        known
    })
}

/// Fim da leitura dos enviados antigos (`ok`: não precisa repetir).
pub fn backfilled(app: &AppHandle, id: &str, ok: bool) {
    backfilled_in(&app.state::<MailContacts>(), id, ok);
}

fn backfilled_in(contacts: &MailContacts, id: &str, ok: bool) {
    with_book_in(contacts, |book, inner| {
        // Fora da lista: um `forget` passou durante a leitura.
        let live = inner.backfilling.iter().any(|b| b == id);
        inner.backfilling.retain(|b| b != id);
        if ok && live {
            book.accounts.entry(id.to_owned()).or_default().backfilled = true;
            inner.dirty = true;
        }
    });
}

/// Conta removida: os endereços dela saem. `Err`: não deu para gravar.
pub fn forget(app: &AppHandle, id: &str) -> Result<(), String> {
    forget_memory(&app.state::<MailContacts>(), id);
    save_checked(app)
}

fn forget_memory(contacts: &MailContacts, id: &str) {
    with_book_in(contacts, |book, inner| {
        inner.forgets += 1;
        inner.backfilling.retain(|b| b != id);
        if book.accounts.remove(id).is_some() {
            inner.dirty = true;
        }
    });
}

/// "Esqueci o PIN": apaga o arquivo e a cópia na memória de todas as contas.
pub fn forget_all(app: &AppHandle) -> Result<(), String> {
    let Some(contacts) = app.try_state::<MailContacts>() else {
        return Ok(());
    };
    let _saving = contacts.saving.lock().unwrap_or_else(|e| e.into_inner());
    {
        let mut inner = contacts.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.book = Some(AddressBook::default());
        inner.dirty = false;
        inner.forgets += 1;
        inner.backfilling.clear();
    }
    match std::fs::remove_file(&contacts.path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contacts() -> MailContacts {
        MailContacts {
            // Nunca lido nem gravado nos testes (só a memória).
            path: std::env::temp_dir().join(format!(
                "papeo-contacts-{}/nao-existe.json",
                papeo_core::new_item_id()
            )),
            inner: Mutex::new(Inner::default()),
            saving: Mutex::new(()),
        }
    }

    fn addr(email: &str) -> Addr {
        Addr {
            name: String::new(),
            email: email.into(),
        }
    }

    /// Leitura conferiu a conta e, antes de anotar, a conta foi esquecida:
    /// nada volta à memória (nem ao disco pelo timer).
    #[test]
    fn forget_between_check_and_note_drops_the_addresses() {
        let c = contacts();
        let a = addr("ana@exemplo.test");
        note_in(
            &c,
            || {
                forget_memory(&c, "svc-a");
                true
            },
            "svc-a",
            "eu@exemplo.test",
            [(&a, Seen::Received)],
        );
        let inner = c.inner.lock().unwrap();
        assert!(inner.book.as_ref().is_none_or(|b| b.accounts.is_empty()));
        assert!(!inner.dirty);
        drop(inner);

        // Sem `forget` no meio: anota.
        note_in(
            &c,
            || true,
            "svc-a",
            "eu@exemplo.test",
            [(&a, Seen::Received)],
        );
        let inner = c.inner.lock().unwrap();
        assert!(inner
            .book
            .as_ref()
            .is_some_and(|b| b.accounts.contains_key("svc-a")));
        assert!(inner.dirty);
    }

    /// Leitura dos enviados antigos que termina depois do `forget` não
    /// recria a conta.
    #[test]
    fn backfill_finished_after_forget_marks_nothing() {
        let c = contacts();
        c.inner.lock().unwrap().backfilling.push("svc-a".into());
        forget_memory(&c, "svc-a");
        c.inner.lock().unwrap().dirty = false;
        backfilled_in(&c, "svc-a", true);
        let inner = c.inner.lock().unwrap();
        assert!(inner.book.as_ref().is_none_or(|b| b.accounts.is_empty()));
        assert!(!inner.dirty);
        drop(inner);

        c.inner.lock().unwrap().backfilling.push("svc-a".into());
        backfilled_in(&c, "svc-a", true);
        let inner = c.inner.lock().unwrap();
        assert!(inner
            .book
            .as_ref()
            .is_some_and(|b| b.accounts["svc-a"].backfilled));
    }
}
