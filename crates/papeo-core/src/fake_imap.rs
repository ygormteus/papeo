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
//! (texto, pessoas, assunto, datas, `UID`, `OR`…), `UID STORE`/`STORE` de
//! marcações, `UID MOVE`/`COPY`, `APPEND`, `CREATE`, `RENAME`, `DELETE` e
//! `UID EXPUNGE`/`EXPUNGE`. O resto recebe `BAD`.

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
    } else if upper == "LIST \"\" \"\"" {
        out.extend(b"* LIST (\\Noselect) \"/\" \"\"\r\n");
        out.extend(ok("LIST"));
    } else if upper.starts_with("LIST ") {
        let status = upper.contains("RETURN (STATUS");
        // `LIST "" "Pasta/*"`: só as de dentro.
        let inside = first_string(command[5..].trim_start_matches("\"\" "))
            .filter(|p| p != "*")
            .and_then(|p| p.strip_suffix('*').map(str::to_owned))
            .unwrap_or_default();
        for f in state.folders.iter().filter(|f| f.path.starts_with(&inside)) {
            let flags = f.special.clone().unwrap_or_default();
            out.extend(format!("* LIST ({flags}) \"/\" {}\r\n", quote(&f.path)).bytes());
            if status {
                out.extend(
                    format!("* STATUS {} (UNSEEN {})\r\n", quote(&f.path), unseen(f)).bytes(),
                );
            }
        }
        out.extend(ok("LIST"));
    } else if upper.starts_with("SUBSCRIBE ") || upper.starts_with("UNSUBSCRIBE ") {
        out.extend(ok("feito"));
    } else if let Some(rest) = strip_ci(command, "CREATE ") {
        match first_string(rest).filter(|p| state.folder(p).is_none()) {
            Some(path) => {
                state.folders.push(FakeFolder::new(&path, 900));
                out.extend(ok("CREATE"));
            }
            None => out.extend(format!("{tag} NO [ALREADYEXISTS] ja existe\r\n").bytes()),
        }
    } else if let Some(rest) = strip_ci(command, "DELETE ") {
        let path = first_string(rest).filter(|p| state.folder(p).is_some());
        match path {
            Some(path) => {
                state.folders.retain(|f| f.path != path);
                out.extend(ok("DELETE"));
            }
            None => out.extend(format!("{tag} NO pasta inexistente\r\n").bytes()),
        }
    } else if let Some(rest) = strip_ci(command, "RENAME ") {
        // Os testes não usam aspas nem espaços duplos nos nomes.
        let names = rest
            .trim_matches('"')
            .split_once("\" \"")
            .map(|(a, b)| (a.to_owned(), b.to_owned()));
        match names.filter(|(a, _)| state.folder(a).is_some()) {
            Some((from, to)) => {
                for f in &mut state.folders {
                    if f.path == from || f.path.starts_with(&format!("{from}/")) {
                        f.path = format!("{to}{}", &f.path[from.len()..]);
                    }
                }
                out.extend(ok("RENAME"));
            }
            None => out.extend(format!("{tag} NO pasta inexistente\r\n").bytes()),
        }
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
    } else if let (Some(from), Some((args, keep))) = (
        selected.clone(),
        strip_ci(command, "UID MOVE ")
            .map(|a| (a, false))
            .or_else(|| strip_ci(command, "UID COPY ").map(|a| (a, true))),
    ) {
        match transfer(state, &from, args, keep) {
            Some(code) => out.extend(ok(&format!("{code} feito"))),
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
        } else if let Some(rest) = strip_ci(command, "UID EXPUNGE ") {
            let gone: Vec<u32> = pick(folder, rest, true)
                .into_iter()
                .filter(|(_, m)| m.flags.iter().any(|f| f == "\\Deleted"))
                .map(|(_, m)| m.uid)
                .collect();
            folder.messages.retain(|m| !gone.contains(&m.uid));
            out.extend(ok("EXPUNGE"));
        } else if upper == "EXPUNGE" {
            folder
                .messages
                .retain(|m| !m.flags.iter().any(|f| f == "\\Deleted"));
            out.extend(ok("EXPUNGE"));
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

/// Critérios em átomos e textos entre aspas.
fn criteria_words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let quoted = rest.starts_with('"');
        let Some(word) = first_string(rest) else {
            break;
        };
        let used = if quoted {
            let mut escaped = false;
            rest[1..]
                .char_indices()
                .find(|(_, c)| {
                    let end = *c == '"' && !escaped;
                    escaped = *c == '\\' && !escaped;
                    end
                })
                .map_or(rest.len(), |(i, _)| i + 2)
        } else {
            word.len()
        };
        out.push(word);
        rest = rest[used..].trim_start();
    }
    out
}

/// Tira de `words` um critério e diz se `m` bate com ele.
fn criterion(
    words: &mut std::slice::Iter<'_, String>,
    folder: &FakeFolder,
    m: &FakeMessage,
) -> bool {
    let has = |f: &str| m.flags.iter().any(|x| x == f);
    let inside = |text: &str, value: &str| text.to_lowercase().contains(&value.to_lowercase());
    let people = |list: &[crate::mailbox::Addr], value: &str| {
        list.iter()
            .any(|a| inside(&format!("{} <{}>", a.name, a.email), value))
    };
    let Some(key) = words.next() else { return true };
    let mut value = || words.next().cloned().unwrap_or_default();
    let view = || crate::mailbox::message_view(m.uid, &m.raw);
    // Dia da mensagem (o servidor de verdade usa a data de chegada).
    let day = |text: &str| {
        mail_parser::DateTime::parse_rfc822(&format!("{} 00:00:00 +0000", text.replace('-', " ")))
            .map_or(0, |d| d.to_timestamp())
    };
    match key.to_ascii_uppercase().as_str() {
        "CHARSET" => {
            value();
            true
        }
        "OR" => {
            let a = criterion(words, folder, m);
            let b = criterion(words, folder, m);
            a || b
        }
        "UNSEEN" => !has("\\Seen"),
        "FLAGGED" => has("\\Flagged"),
        "DELETED" => has("\\Deleted"),
        "UID" => pick(folder, &value(), true)
            .iter()
            .any(|(_, x)| x.uid == m.uid),
        "TEXT" => inside(&String::from_utf8_lossy(&m.raw), &value()),
        "FROM" => people(&view().from, &value()),
        "TO" => people(&view().to, &value()),
        "CC" => people(&view().cc, &value()),
        "SUBJECT" => inside(&view().subject, &value()),
        "SINCE" => view().date >= day(&value()),
        "BEFORE" => view().date < day(&value()),
        "HEADER" => {
            let (name, value) = (value(), value());
            let (head, _) = split_raw(&m.raw);
            String::from_utf8_lossy(head)
                .replace("\r\n ", " ")
                .lines()
                .filter_map(|l| l.split_once(':'))
                .any(|(k, v)| k.eq_ignore_ascii_case(&name) && v.contains(&value))
        }
        _ => true,
    }
}

fn search(folder: &FakeFolder, criteria: &str) -> Vec<u32> {
    let words = criteria_words(criteria);
    folder
        .messages
        .iter()
        .filter(|m| {
            let mut rest = words.iter();
            let mut ok = true;
            while rest.len() > 0 {
                ok &= criterion(&mut rest, folder, m);
            }
            ok
        })
        .map(|m| m.uid)
        .collect()
}

/// `UID MOVE 1,2 "Pasta"` (ou `COPY`): devolve o `COPYUID`.
fn transfer(state: &mut FakeState, from: &str, args: &str, keep: bool) -> Option<String> {
    let (set, target) = args.split_once(' ')?;
    let target = first_string(target)?;
    state.folder(&target)?;
    let taken: Vec<FakeMessage> = pick(state.folder(from)?, set, true)
        .into_iter()
        .map(|(_, m)| m.clone())
        .collect();
    let old: Vec<String> = taken.iter().map(|m| m.uid.to_string()).collect();
    if !keep {
        state
            .folder_mut(from)?
            .messages
            .retain(|m| !taken.iter().any(|t| t.uid == m.uid));
    }
    let f = state.folder_mut(&target)?;
    let new: Vec<String> = taken
        .into_iter()
        .map(|m| {
            let flags: Vec<&str> = m.flags.iter().map(String::as_str).collect();
            f.add(m.raw.clone(), &flags).to_string()
        })
        .collect();
    Some(format!(
        "[COPYUID {} {} {}]",
        f.validity,
        old.join(","),
        new.join(",")
    ))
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
    use crate::mail_rules::MailRule;
    use crate::mail_search::SearchTerms;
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

    fn uids(page: &crate::mailbox::Page) -> Vec<u32> {
        page.messages.iter().map(|m| m.uid).collect()
    }

    #[test]
    fn search_terms_add_up_and_reach_the_server_as_text() {
        let server = server();
        {
            let mut state = server.state();
            let inbox = state.folder_mut("INBOX").unwrap();
            inbox.add(
                "From: Jos\u{e9} \"x\" <jose@loja.test>\r\nTo: a@b.test\r\nCc: pessoa@exemplo.test\r\nSubject: boleto\r\nDate: Sat, 5 Dec 2026 23:30:00 +0000\r\n\r\nvence logo\r\n",
                &[],
            );
        }
        let mut r = server.reader(false);
        let mut find = |query: &str, terms: SearchTerms| {
            uids(
                &r.list_terms("INBOX", 0, query, Filter::All, &terms.checked().unwrap())
                    .unwrap(),
            )
        };
        let none = SearchTerms::default;
        assert_eq!(
            find(
                "",
                SearchTerms {
                    from: "r2@".into(),
                    ..none()
                }
            ),
            [2]
        );
        // Cc conta como destinatário.
        assert_eq!(
            find(
                "",
                SearchTerms {
                    to: "pessoa@exemplo.test".into(),
                    ..none()
                }
            ),
            [4, 3, 2, 1]
        );
        assert_eq!(
            find(
                "vence",
                SearchTerms {
                    from: "jos\u{e9}".into(),
                    ..none()
                }
            ),
            [4]
        );
        assert_eq!(
            find(
                "mensagem",
                SearchTerms {
                    subject: "boleto".into(),
                    ..none()
                }
            ),
            [] as [u32; 0]
        );
        // O último dia entra inteiro.
        assert_eq!(
            find(
                "",
                SearchTerms {
                    since: "2026-12-02".into(),
                    until: "2026-12-05".into(),
                    ..none()
                }
            ),
            [4]
        );
        assert_eq!(
            find(
                "",
                SearchTerms {
                    until: "2026-12-04".into(),
                    ..none()
                }
            ),
            [3, 2, 1]
        );
        assert_eq!(
            r.count_terms(
                "INBOX",
                "",
                Filter::Unread,
                &SearchTerms {
                    from: "exemplo".into(),
                    ..none()
                }
            )
            .unwrap(),
            2
        );
        assert_eq!(
            r.count_terms("Lixeira", "x", Filter::All, &none()).unwrap(),
            0
        );
        // Aspas e barras não fecham o texto.
        assert!(r
            .list_terms(
                "INBOX",
                0,
                "",
                Filter::All,
                &SearchTerms {
                    from: "a\" ALL \\".into(),
                    ..none()
                }
            )
            .unwrap()
            .messages
            .is_empty());
        assert!(server
            .sent("UID SEARCH")
            .last()
            .unwrap()
            .contains("FROM \"a\\\" ALL \\\\\""));
    }

    fn rule(from: &str, folder: &str) -> MailRule {
        serde_json::from_value(serde_json::json!({ "from": from, "folder": folder })).unwrap()
    }

    fn after(
        r: &mut Reader<TcpStream>,
        path: &str,
        validity: Option<u32>,
        last: u32,
        rules: &[MailRule],
        done: &[String],
    ) -> crate::mail::ImapResult<crate::mailbox::RuleRun> {
        let mut run = crate::mailbox::RuleRun::default();
        r.rules_after(path, validity, last, rules, done, &mut run)?;
        Ok(run)
    }

    #[test]
    fn rules_treat_only_new_mail_once_and_in_order() {
        let server = server();
        server.state().folders.push(FakeFolder::new("Avisos", 3));
        server.state().folders.push(FakeFolder::new("Resto", 4));
        let mut r = server.reader(false);
        assert_eq!(r.newest("INBOX").unwrap(), (3, Some(7)));
        assert_eq!(r.newest("Lixeira").unwrap(), (0, Some(9)));
        let mut read = rule("r2@exemplo.test", "Avisos");
        read.seen = true;
        let rules = [read, rule("@exemplo.test", "Resto")];
        // Nada novo: `4:*` devolve a 3, que já foi vista.
        let run = after(&mut r, "INBOX", Some(7), 3, &rules, &[]).unwrap();
        assert_eq!((run.last, run.moved), (3, 0));

        let run = after(&mut r, "INBOX", Some(7), 1, &rules, &[]).unwrap();
        assert_eq!(
            (run.last, run.moved, run.marked, run.more),
            (3, 2, 1, false)
        );
        {
            let state = server.state();
            let left = &state.folder("INBOX").unwrap().messages;
            assert_eq!(left.iter().map(|m| m.uid).collect::<Vec<_>>(), [1]);
            let kept = &state.folder("Avisos").unwrap().messages;
            assert_eq!(kept.len(), 1);
            assert_eq!(kept[0].flags, ["\\Seen"]);
        }
        // Devolvida à Caixa de Entrada, ela tem outro UID e fica.
        r.move_to("Avisos", &[1], "INBOX").unwrap();
        let again = after(&mut r, "INBOX", Some(7), run.last, &rules, &run.done).unwrap();
        assert_eq!((again.last, again.moved), (4, 0));
        // Outra geração da pasta: nada é feito.
        assert!(matches!(
            after(&mut r, "INBOX", Some(6), 0, &rules, &[]),
            Err(crate::mail::ImapError::Stale)
        ));
    }

    #[test]
    fn rules_leave_mail_in_place_when_the_folder_is_missing() {
        let server = server();
        server.state().folders.push(FakeFolder::new("Resto", 4));
        let mut r = server.reader(false);
        let run = after(
            &mut r,
            "INBOX",
            Some(7),
            0,
            &[rule("exemplo", "Sumiu")],
            &[],
        )
        .unwrap();
        assert_eq!((run.last, run.moved), (3, 0));
        assert_eq!(run.failed, ["Sumiu"]);
        assert_eq!(server.state().folder("INBOX").unwrap().messages.len(), 3);
        // Queda no meio: erro, e quem chamou não avança.
        server.fail_on("UID MOVE", Fault::Drop);
        assert!(after(
            &mut r,
            "INBOX",
            Some(7),
            0,
            &[rule("exemplo", "Resto")],
            &[]
        )
        .is_err());
        assert_eq!(server.state().folder("INBOX").unwrap().messages.len(), 3);
    }

    #[test]
    fn applying_now_reaches_old_mail_and_respects_the_first_rule() {
        let server = server();
        server.state().folders.push(FakeFolder::new("Resto", 4));
        let mut r = server.reader(false);
        let mut star = rule("r1@exemplo.test", "");
        star.flagged = true;
        let mut off = rule("exemplo", "Resto");
        off.enabled = false;
        let rules = [off, star, rule("exemplo", "Resto")];
        let (uids, validity) = r.rules_find("INBOX", &rules).unwrap();
        let mut run = crate::mailbox::RuleRun::default();
        r.rules_on("INBOX", validity, &uids, &rules, &mut run)
            .unwrap();
        assert_eq!((run.moved, run.marked, run.done.len()), (2, 1, 3));
        let state = server.state();
        let left = &state.folder("INBOX").unwrap().messages;
        assert_eq!(left.len(), 1);
        assert!(left[0].flags.iter().any(|f| f == "\\Flagged"));
    }

    #[test]
    fn a_refused_move_leaves_the_mail_unread_and_asks_for_another_try() {
        let server = server();
        server.state().folders.push(FakeFolder::new("Resto", 4));
        let mut r = server.reader(false);
        let mut read = rule("r2@exemplo.test", "Sumiu");
        read.seen = true;
        let unread = |server: &FakeImap| {
            let state = server.state();
            let inbox = state.folder("INBOX").unwrap();
            assert_eq!(inbox.messages.len(), 3);
            !inbox.messages[1].flags.iter().any(|f| f == "\\Seen")
        };
        // Pasta que não existe: a mensagem fica como chegou.
        let run = after(&mut r, "INBOX", Some(7), 0, &[read.clone()], &[]).unwrap();
        assert!(unread(&server) && !run.refused && run.marked == 0);
        assert_eq!(run.failed, ["Sumiu"]);
        // Recusa passageira: desfaz a marca e pede outra tentativa.
        read.folder = "Resto".into();
        server.fail_on("UID MOVE", Fault::No("[OVERQUOTA] caixa cheia".into()));
        let run = after(&mut r, "INBOX", Some(7), 0, &[read.clone()], &[]).unwrap();
        assert!(unread(&server) && run.refused && run.done.is_empty());
        // Recusa definitiva: não insiste.
        server.fail_on("UID MOVE", Fault::No("[NOPERM] proibido".into()));
        let run = after(&mut r, "INBOX", Some(7), 0, &[read.clone()], &[]).unwrap();
        assert!(unread(&server) && !run.refused && run.failed == ["Resto"]);
        // Marca recusada: nada muda, com aviso, e vale tentar de novo.
        server.fail_on("UID STORE", Fault::No("[UNAVAILABLE] ocupado".into()));
        let run = after(&mut r, "INBOX", Some(7), 0, &[read.clone()], &[]).unwrap();
        assert!(unread(&server) && run.refused && run.unmarked && run.gone.is_empty());
        // A Lixeira nunca é destino.
        read.folder = "Lixeira".into();
        let run = after(&mut r, "INBOX", Some(7), 0, &[read], &[]).unwrap();
        assert!(unread(&server) && run.failed == ["Lixeira"]);
    }

    #[test]
    fn a_server_without_move_never_copies_twice() {
        let server = server();
        server.state().caps.retain(|c| c != "MOVE");
        server.state().folders.push(FakeFolder::new("Resto", 4));
        let mut r = server.reader(false);
        let rules = [rule("r2@exemplo.test", "Resto")];
        // Cópia recusada: nada saiu do lugar, vale tentar de novo.
        server.fail_on("UID COPY", Fault::No("[OVERQUOTA] caixa cheia".into()));
        let run = after(&mut r, "INBOX", Some(7), 0, &rules, &[]).unwrap();
        assert!(run.refused && run.done.is_empty());
        // Copiada, mas sem apagar daqui: não repete.
        server.fail_on("UID STORE", Fault::No("ocupado".into()));
        let run = after(&mut r, "INBOX", Some(7), 0, &rules, &[]).unwrap();
        assert!(!run.refused && run.done.len() == 1 && run.gone.is_empty());
        let again = after(&mut r, "INBOX", Some(7), 0, &rules, &run.done).unwrap();
        assert_eq!(again.moved, 0);
        assert_eq!(server.state().folder("Resto").unwrap().messages.len(), 1);
    }

    #[test]
    fn a_server_that_refuses_accents_still_applies_the_rule() {
        let server = server();
        server.state().folders.push(FakeFolder::new("Resto", 4));
        let mut r = server.reader(false);
        let mut accent = rule("r2@exemplo.test", "Resto");
        accent.subject = "reunião".into();
        server.fail_on("UID SEARCH CHARSET", Fault::No("[BADCHARSET]".into()));
        // A peneira volta sem o acento, e a regra confere o assunto.
        let (uids, validity) = r.rules_find("INBOX", &[accent.clone()]).unwrap();
        assert_eq!(uids, [2]);
        let mut run = crate::mailbox::RuleRun::default();
        r.rules_on("INBOX", validity, &uids, &[accent], &mut run)
            .unwrap();
        assert_eq!(run.moved, 0);
    }

    #[test]
    fn a_round_that_drops_still_tells_what_it_did() {
        let server = server();
        server.state().folders.push(FakeFolder::new("Avisos", 3));
        server.state().folders.push(FakeFolder::new("Resto", 4));
        let mut r = server.reader(false);
        let mut star = rule("r1@exemplo.test", "");
        star.flagged = true;
        let rules = [star, rule("exemplo", "Resto")];
        server.fail_on("UID MOVE", Fault::Drop);
        let mut run = crate::mailbox::RuleRun::default();
        assert!(r
            .rules_after("INBOX", Some(7), 0, &rules, &[], &mut run)
            .is_err());
        assert_eq!((run.marked, run.done.len(), run.last), (1, 1, 0));
        assert!(run.acted);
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
