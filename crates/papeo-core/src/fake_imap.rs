//! Servidor IMAP falso com estado, para testes e para o autoteste do app.
//!
//! Diferente dos roteiros dos testes de `mail` e `mailbox` (que conferem
//! comando a comando), este guarda pastas e mensagens e responde ao que o
//! `Reader` manda, em quantas conexões o teste abrir. Serve para testar
//! fluxos inteiros (adiantamento sem rede, contadores, busca) e falhas:
//! conexão que cai, comando recusado, pasta recriada (UIDVALIDITY nova),
//! mensagem apagada por outro programa. Cada comando recebido fica no
//! `log`, para o teste conferir o que foi (ou não foi) pedido.
//!
//! Comandos aceitos: `CAPABILITY`, `LOGIN`, `NOOP`, `LOGOUT`, `LIST` (com
//! `RETURN (STATUS (UNSEEN))`), `STATUS`, `SELECT`/`EXAMINE`, `FETCH` por
//! número de sequência e `UID FETCH` (resumo, `BODY[]`/`BODY.PEEK[]`,
//! `RFC822.SIZE`, `BODYSTRUCTURE` respondido sem estrutura), `UID SEARCH`
//! (`ALL`, `UNSEEN`, `FLAGGED`, `TEXT`, `HEADER`), `UID STORE`/`STORE` de
//! marcações e `APPEND`. O resto recebe `BAD`.

#[cfg(test)]
use crate::mail::Imap;
#[cfg(test)]
use crate::mailbox::Reader;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};

/// Mensagem guardada no servidor.
#[derive(Debug, Clone)]
pub struct FakeMessage {
    pub uid: u32,
    pub flags: Vec<String>,
    pub raw: Vec<u8>,
}

/// Pasta do servidor; `special` é a marca SPECIAL-USE (`\Sent`, `\Trash`…).
#[derive(Debug, Clone)]
pub struct FakeFolder {
    pub path: String,
    pub special: Option<String>,
    pub validity: u32,
    pub next_uid: u32,
    pub messages: Vec<FakeMessage>,
}

impl FakeFolder {
    pub fn new(path: &str, validity: u32) -> Self {
        Self {
            path: path.to_owned(),
            special: None,
            validity,
            next_uid: 1,
            messages: Vec::new(),
        }
    }

    pub fn special(mut self, flag: &str) -> Self {
        self.special = Some(flag.to_owned());
        self
    }

    /// Acrescenta uma mensagem (UID seguinte) e devolve o UID.
    pub fn add(&mut self, raw: impl Into<Vec<u8>>, flags: &[&str]) -> u32 {
        let uid = self.next_uid;
        self.next_uid += 1;
        self.messages.push(FakeMessage {
            uid,
            flags: flags.iter().map(|f| (*f).to_owned()).collect(),
            raw: raw.into(),
        });
        uid
    }

    pub fn message(&self, uid: u32) -> Option<&FakeMessage> {
        self.messages.iter().find(|m| m.uid == uid)
    }
}

/// O que fazer quando chegar um comando que começa com `prefix` (sem a
/// tag, comparado em maiúsculas). Vale uma vez.
#[derive(Debug, Clone)]
pub enum Fault {
    /// Fecha a conexão sem responder.
    Drop,
    /// Responde `NO` com o texto.
    No(String),
}

#[derive(Debug, Default)]
pub struct FakeState {
    pub caps: Vec<String>,
    pub folders: Vec<FakeFolder>,
    /// Comandos recebidos, sem a tag (literais incluídos como texto).
    pub log: Vec<String>,
    faults: Vec<(String, Fault)>,
}

impl FakeState {
    pub fn folder(&self, path: &str) -> Option<&FakeFolder> {
        self.folders.iter().find(|f| f.path == path)
    }

    pub fn folder_mut(&mut self, path: &str) -> Option<&mut FakeFolder> {
        self.folders.iter_mut().find(|f| f.path == path)
    }
}

/// Servidor em `127.0.0.1` numa porta livre; cada conexão roda numa
/// thread própria e todas dividem o mesmo estado.
pub struct FakeImap {
    addr: std::net::SocketAddr,
    state: Arc<Mutex<FakeState>>,
}

impl FakeImap {
    /// Texto simples em `127.0.0.1`, porta livre.
    pub fn start(folders: Vec<FakeFolder>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        Self::start_with(listener, folders, Some)
    }

    /// Como `start`, mas em `listener` e passando cada conexão por `wrap`
    /// (por exemplo, um aceite TLS) na thread da própria conexão; `None`
    /// descarta a conexão.
    pub fn start_with<S, F>(listener: TcpListener, folders: Vec<FakeFolder>, wrap: F) -> Self
    where
        F: Fn(TcpStream) -> Option<S> + Send + Sync + 'static,
        S: Read + Write + Send + 'static,
    {
        let state = Arc::new(Mutex::new(FakeState {
            caps: vec!["IMAP4rev1".into(), "UIDPLUS".into(), "MOVE".into()],
            folders,
            ..Default::default()
        }));
        let addr = listener.local_addr().unwrap();
        let shared = state.clone();
        let wrap = Arc::new(wrap);
        // A thread fica esperando conexões até o fim do processo de teste.
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                let state = shared.clone();
                let wrap = wrap.clone();
                std::thread::spawn(move || {
                    if let Some(stream) = wrap(stream) {
                        serve(stream, &state);
                    }
                });
            }
        });
        Self { addr, state }
    }

    pub fn addr(&self) -> std::net::SocketAddr {
        self.addr
    }

    /// Estado do servidor, para montar o cenário ou conferir o resultado.
    pub fn state(&self) -> MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Falha na próxima vez que chegar um comando começando com `prefix`.
    pub fn fail_on(&self, prefix: &str, fault: Fault) {
        self.state()
            .faults
            .push((prefix.to_ascii_uppercase(), fault));
    }

    /// Comandos recebidos que começam com `prefix`.
    pub fn sent(&self, prefix: &str) -> Vec<String> {
        let prefix = prefix.to_ascii_uppercase();
        self.state()
            .log
            .iter()
            .filter(|c| c.to_ascii_uppercase().starts_with(&prefix))
            .cloned()
            .collect()
    }

    /// Conexão já autenticada, como a do leitor do app.
    #[cfg(test)]
    pub fn reader(&self, gmail: bool) -> Reader<TcpStream> {
        let stream = TcpStream::connect(self.addr).unwrap();
        let mut imap = Imap::connect(stream).unwrap();
        imap.login("pessoa@exemplo.test", "segredo").unwrap();
        Reader::new(imap, gmail).unwrap()
    }
}

/// Lê um comando inteiro, recebendo os literais (`{n}` ou `{n+}`).
fn read_command<S: Read + Write>(reader: &mut BufReader<S>) -> Option<String> {
    let mut command = Vec::new();
    loop {
        let mut line = Vec::new();
        if reader.read_until(b'\n', &mut line).ok()? == 0 {
            return None;
        }
        while line.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
            line.pop();
        }
        let text = String::from_utf8_lossy(&line).into_owned();
        let literal = text
            .strip_suffix('}')
            .and_then(|t| t.rsplit_once('{'))
            .and_then(|(head, n)| {
                let (n, sync) = match n.strip_suffix('+') {
                    Some(n) => (n, false),
                    None => (n, true),
                };
                n.parse::<usize>().ok().map(|n| (head.to_owned(), n, sync))
            });
        let Some((head, n, sync)) = literal else {
            command.extend_from_slice(text.as_bytes());
            return Some(String::from_utf8_lossy(&command).into_owned());
        };
        command.extend_from_slice(head.as_bytes());
        if sync {
            let out = reader.get_mut();
            out.write_all(b"+ pode mandar\r\n").ok()?;
            out.flush().ok()?;
        }
        let mut bytes = vec![0; n];
        reader.read_exact(&mut bytes).ok()?;
        // O literal entra no log como texto entre aspas.
        command.push(b'"');
        command.extend_from_slice(&bytes);
        command.push(b'"');
    }
}

fn serve<S: Read + Write>(stream: S, state: &Mutex<FakeState>) {
    let mut reader = BufReader::new(stream);
    let out = reader.get_mut();
    if out.write_all(b"* OK IMAP falso pronto\r\n").is_err() || out.flush().is_err() {
        return;
    }
    let mut selected: Option<String> = None;
    while let Some(line) = read_command(&mut reader) {
        let Some((tag, command)) = line.split_once(' ') else {
            continue;
        };
        let (reply, close) = {
            let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
            state.log.push(command.to_owned());
            let upper = command.to_ascii_uppercase();
            let fault = state
                .faults
                .iter()
                .position(|(p, _)| upper.starts_with(p.as_str()))
                .map(|i| state.faults.remove(i).1);
            match fault {
                Some(Fault::Drop) => return,
                Some(Fault::No(text)) => (format!("{tag} NO {text}\r\n").into_bytes(), false),
                None => answer(&mut state, &mut selected, tag, command),
            }
        };
        let out = reader.get_mut();
        if out.write_all(&reply).is_err() || out.flush().is_err() || close {
            return;
        }
    }
}

/// Resposta ao comando; `true` fecha a conexão depois (LOGOUT).
fn answer(
    state: &mut FakeState,
    selected: &mut Option<String>,
    tag: &str,
    command: &str,
) -> (Vec<u8>, bool) {
    let upper = command.to_ascii_uppercase();
    let ok = |text: &str| format!("{tag} OK {text}\r\n").into_bytes();
    let mut out = Vec::new();
    if upper == "CAPABILITY" {
        out.extend(format!("* CAPABILITY {}\r\n", state.caps.join(" ")).bytes());
        out.extend(ok("CAPABILITY pronto"));
    } else if upper.starts_with("LOGIN ") {
        out.extend(ok("logado"));
    } else if upper == "NOOP" {
        out.extend(ok("NOOP"));
    } else if upper == "LOGOUT" {
        out.extend(b"* BYE ate logo\r\n");
        out.extend(ok("LOGOUT"));
        return (out, true);
    } else if upper.starts_with("LIST ") {
        let status = upper.contains("RETURN (STATUS");
        for f in &state.folders {
            let flags = f.special.clone().unwrap_or_default();
            out.extend(format!("* LIST ({flags}) \"/\" {}\r\n", quote(&f.path)).bytes());
            if status {
                out.extend(
                    format!("* STATUS {} (UNSEEN {})\r\n", quote(&f.path), unseen(f)).bytes(),
                );
            }
        }
        out.extend(ok("LIST"));
    } else if upper.starts_with("STATUS ") {
        match first_string(&command[7..]).and_then(|p| state.folder(&p)) {
            Some(f) => {
                out.extend(
                    format!("* STATUS {} (UNSEEN {})\r\n", quote(&f.path), unseen(f)).bytes(),
                );
                out.extend(ok("STATUS"));
            }
            None => out.extend(format!("{tag} NO pasta inexistente\r\n").bytes()),
        }
    } else if upper.starts_with("SELECT ") || upper.starts_with("EXAMINE ") {
        let path = command
            .split_once(' ')
            .and_then(|(_, rest)| first_string(rest));
        match path.and_then(|p| state.folder(&p)) {
            Some(f) => {
                out.extend(format!("* {} EXISTS\r\n", f.messages.len()).bytes());
                out.extend(format!("* OK [UIDVALIDITY {}] UIDs\r\n", f.validity).bytes());
                out.extend(format!("* OK [UIDNEXT {}] proximo\r\n", f.next_uid).bytes());
                *selected = Some(f.path.clone());
                out.extend(ok("[READ-WRITE] SELECT"));
            }
            None => {
                *selected = None;
                out.extend(format!("{tag} NO pasta inexistente\r\n").bytes());
            }
        }
    } else if let Some(rest) = strip_ci(command, "APPEND ") {
        match first_string(rest).and_then(|p| state.folder_mut(&p)) {
            Some(f) => {
                append(f, rest);
                out.extend(ok("APPEND"));
            }
            None => out.extend(format!("{tag} NO [TRYCREATE] pasta inexistente\r\n").bytes()),
        }
    } else if let Some(folder) = selected.as_deref().and_then(|p| state.folder_mut(p)) {
        if let Some(rest) = strip_ci(command, "UID FETCH ") {
            fetch(folder, rest, true, &mut out);
            out.extend(ok("FETCH"));
        } else if let Some(rest) = strip_ci(command, "FETCH ") {
            fetch(folder, rest, false, &mut out);
            out.extend(ok("FETCH"));
        } else if let Some(rest) = strip_ci(command, "UID SEARCH ") {
            let uids = search(folder, rest);
            let list: Vec<String> = uids.iter().map(u32::to_string).collect();
            out.extend(
                format!("* SEARCH {}\r\n", list.join(" "))
                    .trim_end()
                    .bytes(),
            );
            out.extend(b"\r\n");
            out.extend(ok("SEARCH"));
        } else if let Some(rest) = strip_ci(command, "UID STORE ") {
            store(folder, rest, true);
            out.extend(ok("STORE"));
        } else if let Some(rest) = strip_ci(command, "STORE ") {
            store(folder, rest, false);
            out.extend(ok("STORE"));
        } else {
            out.extend(format!("{tag} BAD comando desconhecido\r\n").bytes());
        }
    } else {
        out.extend(format!("{tag} BAD comando desconhecido ou sem pasta\r\n").bytes());
    }
    (out, false)
}

fn strip_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    (text.len() >= prefix.len() && text[..prefix.len()].eq_ignore_ascii_case(prefix))
        .then(|| &text[prefix.len()..])
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Primeiro argumento: entre aspas (com escapes) ou um átomo.
fn first_string(text: &str) -> Option<String> {
    let text = text.trim_start();
    if let Some(rest) = text.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => out.push(chars.next()?),
                '"' => return Some(out),
                c => out.push(c),
            }
        }
        None
    } else {
        text.split_whitespace().next().map(str::to_owned)
    }
}

fn unseen(f: &FakeFolder) -> usize {
    f.messages
        .iter()
        .filter(|m| !m.flags.iter().any(|x| x == "\\Seen"))
        .count()
}

/// Mensagens do conjunto (`1:3`, `5,7`, `4:*`), por UID ou por número de
/// sequência, com o número de sequência de cada uma.
fn pick<'a>(folder: &'a FakeFolder, set: &str, by_uid: bool) -> Vec<(usize, &'a FakeMessage)> {
    let max = if by_uid {
        folder.messages.iter().map(|m| m.uid).max().unwrap_or(0)
    } else {
        folder.messages.len() as u32
    };
    let bound = |s: &str| {
        if s == "*" {
            Some(max)
        } else {
            s.parse::<u32>().ok()
        }
    };
    let mut wanted: Vec<(u32, u32)> = Vec::new();
    for piece in set.split(',') {
        let range = match piece.split_once(':') {
            Some((a, b)) => bound(a).zip(bound(b)),
            None => bound(piece).map(|n| (n, n)),
        };
        if let Some((a, b)) = range {
            wanted.push((a.min(b), a.max(b)));
        }
    }
    folder
        .messages
        .iter()
        .enumerate()
        .map(|(i, m)| (i + 1, m))
        .filter(|(seq, m)| {
            let key = if by_uid { m.uid } else { *seq as u32 };
            wanted.iter().any(|(a, b)| (*a..=*b).contains(&key))
        })
        .collect()
}

fn split_raw(raw: &[u8]) -> (&[u8], &[u8]) {
    match raw.windows(4).position(|w| w == b"\r\n\r\n") {
        Some(i) => raw.split_at(i + 4),
        None => (raw, &[]),
    }
}

fn literal(out: &mut Vec<u8>, key: &str, bytes: &[u8]) {
    out.extend(format!(" {key} {{{}}}\r\n", bytes.len()).bytes());
    out.extend_from_slice(bytes);
}

fn fetch(folder: &mut FakeFolder, args: &str, by_uid: bool, out: &mut Vec<u8>) {
    let Some((set, items)) = args.split_once(' ') else {
        return;
    };
    let items = items.to_ascii_uppercase();
    let marks_seen = items.contains("BODY[]") && !items.contains("BODY.PEEK[]");
    let picked: Vec<(usize, u32)> = pick(folder, set, by_uid)
        .into_iter()
        .map(|(seq, m)| (seq, m.uid))
        .collect();
    for (seq, uid) in picked {
        let Some(m) = folder.messages.iter_mut().find(|m| m.uid == uid) else {
            continue;
        };
        if marks_seen && !m.flags.iter().any(|f| f == "\\Seen") {
            m.flags.push("\\Seen".into());
        }
        let mut line = format!("* {seq} FETCH (UID {}", m.uid).into_bytes();
        if items.contains("FLAGS") {
            line.extend(format!(" FLAGS ({})", m.flags.join(" ")).bytes());
        }
        if items.contains("INTERNALDATE") {
            line.extend(b" INTERNALDATE \"01-Dec-2026 10:00:00 +0000\"");
        }
        if items.contains("RFC822.SIZE") {
            line.extend(format!(" RFC822.SIZE {}", m.raw.len()).bytes());
        }
        let (head, text) = split_raw(&m.raw);
        if items.contains("BODY.PEEK[HEADER.FIELDS") {
            literal(
                &mut line,
                "BODY[HEADER.FIELDS (FROM TO SUBJECT DATE)]",
                head,
            );
        }
        if items.contains("BODY.PEEK[TEXT]<0.2048>") {
            let cut = &text[..text.len().min(2048)];
            literal(&mut line, "BODY[TEXT]<0>", cut);
        }
        if items.contains("BODY[]") || items.contains("BODY.PEEK[]") {
            literal(&mut line, "BODY[]", &m.raw);
        }
        line.extend(b")\r\n");
        out.extend(line);
    }
}

fn search(folder: &FakeFolder, criteria: &str) -> Vec<u32> {
    let upper = criteria.to_ascii_uppercase();
    let text = upper
        .find("TEXT ")
        .and_then(|i| first_string(&criteria[i + 5..]))
        .map(|t| t.to_lowercase());
    // `HEADER Nome "valor"`, um ou vários (com `OR`, basta um).
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut from = 0;
    while let Some(i) = upper[from..].find("HEADER ") {
        from += i + "HEADER ".len();
        if let Some((name, value)) = criteria[from..].split_once(' ') {
            headers.push((
                name.to_ascii_lowercase(),
                first_string(value).unwrap_or_default(),
            ));
        }
    }
    let any = upper.contains(" OR ") || upper.starts_with("OR ");
    let header = |m: &FakeMessage, name: &str, value: &str| {
        let (head, _) = split_raw(&m.raw);
        String::from_utf8_lossy(head)
            .replace("\r\n ", " ")
            .lines()
            .filter_map(|l| l.split_once(':'))
            .any(|(k, v)| k.eq_ignore_ascii_case(name) && v.contains(value))
    };
    folder
        .messages
        .iter()
        .filter(|m| {
            headers.is_empty()
                || if any {
                    headers.iter().any(|(k, v)| header(m, k, v))
                } else {
                    headers.iter().all(|(k, v)| header(m, k, v))
                }
        })
        .filter(|m| {
            let has = |f: &str| m.flags.iter().any(|x| x == f);
            (!upper.contains("UNSEEN") || !has("\\Seen"))
                && (!upper.contains("FLAGGED") || has("\\Flagged"))
                && text.as_ref().is_none_or(|t| {
                    String::from_utf8_lossy(&m.raw)
                        .to_lowercase()
                        .contains(t.as_str())
                })
        })
        .map(|m| m.uid)
        .collect()
}

/// `"Enviados" (\Seen) "mensagem"`: a mensagem é o literal, já entre aspas.
fn append(folder: &mut FakeFolder, args: &str) {
    let Some((head, raw)) = args.split_once(") \"") else {
        return;
    };
    let flags: Vec<&str> = head
        .rsplit_once('(')
        .map(|(_, flags)| flags.split_whitespace().collect())
        .unwrap_or_default();
    folder.add(raw.strip_suffix('"').unwrap_or(raw), &flags);
}

/// `UID STORE 5 +FLAGS.SILENT (\Seen)` e parecidos.
fn store(folder: &mut FakeFolder, args: &str, by_uid: bool) {
    let mut words = args.splitn(3, ' ');
    let (Some(set), Some(op), Some(flags)) = (words.next(), words.next(), words.next()) else {
        return;
    };
    let flags: Vec<String> = flags
        .trim_matches(|c| c == '(' || c == ')')
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let uids: Vec<u32> = pick(folder, set, by_uid)
        .into_iter()
        .map(|(_, m)| m.uid)
        .collect();
    for m in folder.messages.iter_mut().filter(|m| uids.contains(&m.uid)) {
        let op = op.to_ascii_uppercase();
        if op.starts_with('+') {
            for f in &flags {
                if !m.flags.contains(f) {
                    m.flags.push(f.clone());
                }
            }
        } else if op.starts_with('-') {
            m.flags.retain(|f| !flags.contains(f));
        } else {
            m.flags = flags.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mailbox::{Filter, Role};

    pub(crate) fn mail(n: u32, subject: &str) -> Vec<u8> {
        format!(
            "From: Remetente {n} <r{n}@exemplo.test>\r\nTo: pessoa@exemplo.test\r\n\
             Subject: {subject}\r\nDate: Tue, 1 Dec 2026 10:{:02}:00 +0000\r\n\
             Content-Type: text/plain; charset=utf-8\r\n\r\ncorpo da mensagem {n}\r\n",
            n % 60
        )
        .into_bytes()
    }

    fn server() -> FakeImap {
        let mut inbox = FakeFolder::new("INBOX", 7);
        for n in 1..=3 {
            inbox.add(mail(n, &format!("assunto {n}")), &[]);
        }
        inbox.messages[0].flags.push("\\Seen".into());
        let trash = FakeFolder::new("Lixeira", 9).special("\\Trash");
        FakeImap::start(vec![inbox, trash])
    }

    #[test]
    fn reader_lists_and_opens_without_marking_seen() {
        let server = server();
        let mut r = server.reader(false);
        assert_eq!(r.role_path(Role::Inbox).unwrap().as_deref(), Some("INBOX"));
        assert_eq!(
            r.role_path(Role::Trash).unwrap().as_deref(),
            Some("Lixeira")
        );
        let page = r.list_from("INBOX", 0, "", Filter::All).unwrap();
        assert_eq!(page.total, 3);
        assert_eq!(page.validity, Some(7));
        let uids: Vec<u32> = page.messages.iter().map(|m| m.uid).collect();
        assert_eq!(uids, [3, 2, 1]);
        assert_eq!(page.messages[0].subject, "assunto 3");
        assert!(page.messages[2].seen);

        let opened = r.open_message("INBOX", 3, false, Some(200)).unwrap();
        assert!(opened.view.text.contains("corpo da mensagem 3"));
        assert!(!opened.view.seen);
        let state = server.state();
        assert!(state
            .folder("INBOX")
            .unwrap()
            .message(3)
            .unwrap()
            .flags
            .is_empty());
    }

    #[test]
    fn append_keeps_the_whole_message() {
        let server = server();
        let mut r = server.reader(false);
        let raw = b"Subject: \"oi\" (1)\r\nMessage-ID: <a@b>\r\n\r\nlinha \"1\"\r\n{3}\r\n";
        r.append("Lixeira", raw).unwrap();
        {
            let state = server.state();
            let kept = state.folder("Lixeira").unwrap().message(1).unwrap();
            assert_eq!(kept.raw, raw);
            assert_eq!(kept.flags, ["\\Seen"]);
        }
        assert!(r.append("Outra", raw).is_err());
    }

    #[test]
    fn opening_with_mark_seen_marks_on_the_server() {
        let server = server();
        let mut r = server.reader(false);
        r.open_message("INBOX", 2, true, Some(200)).unwrap();
        let state = server.state();
        assert_eq!(
            state.folder("INBOX").unwrap().message(2).unwrap().flags,
            ["\\Seen"]
        );
    }

    #[test]
    fn search_and_counts_follow_the_state() {
        let server = server();
        let mut r = server.reader(false);
        let found = r.list_from("INBOX", 0, "assunto 2", Filter::All).unwrap();
        assert_eq!(
            found.messages.iter().map(|m| m.uid).collect::<Vec<_>>(),
            [2]
        );
        let unread = r.list_from("INBOX", 0, "", Filter::Unread).unwrap();
        assert_eq!(unread.total, 2);
        let folders = r.folder_counts(std::time::Duration::from_secs(3)).unwrap();
        let inbox = folders.iter().find(|f| f.path == "INBOX").unwrap();
        assert_eq!(inbox.unseen, Some(2));
    }

    #[test]
    fn faults_and_new_generation_reach_the_reader() {
        let server = server();
        let mut r = server.reader(false);
        r.list_from("INBOX", 0, "", Filter::All).unwrap();
        // Pasta recriada: a geração da lista não vale mais.
        server.state().folder_mut("INBOX").unwrap().validity = 8;
        assert!(matches!(
            r.check_validity("INBOX", Some(7), true),
            Err(crate::mail::ImapError::Stale)
        ));
        server.fail_on("UID FETCH", Fault::No("servidor ocupado".into()));
        assert!(r.open_message("INBOX", 1, false, Some(200)).is_err());
        server.fail_on("SELECT", Fault::Drop);
        assert!(r.list_from("INBOX", 0, "", Filter::All).is_err());
        // Outra conexão segue funcionando.
        let mut again = server.reader(false);
        assert_eq!(
            again.list_from("INBOX", 0, "", Filter::All).unwrap().total,
            3
        );
        assert_eq!(server.sent("LOGIN").len(), 2);
    }
}
