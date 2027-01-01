//! Leitor de e-mail por IMAP: pastas, lista de mensagens, leitura, busca,
//! marcações, mover/apagar e guardar enviados. A conexão e o login ficam em
//! [`crate::mail`]; aqui só os comandos de leitura e a montagem do que a tela
//! mostra (HTML limpo, anexos, imagens embutidas).

mod manage;
pub use manage::{encode_mutf7, Emptying, Renamed, FOLDER_NAME_MAX, FOLDER_PATH_MAX};

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use mail_parser::{AddressList, MessageParser};
use serde::{Deserialize, Serialize};

use crate::i18n::{tr, trf};
use crate::mail::{clip, push_string, Imap, ImapError, ImapResult, Part, Response, Transport};
use crate::mail_rules::MailRule;
use crate::mail_search::SearchTerms;

/// Mensagens por página da lista.
pub const PAGE_SIZE: u32 = 50;
/// Maior e-mail que o leitor baixa inteiro.
pub const MESSAGE_MAX: usize = 40 * 1024 * 1024;
/// Prévia de texto na lista (caracteres).
const PREVIEW_CHARS: usize = 160;
/// Imagem embutida (`cid:`) que vira `data:` no HTML.
const INLINE_IMAGE_MAX: usize = 3 * 1024 * 1024;
const INLINE_TOTAL_MAX: usize = 12 * 1024 * 1024;
/// Termo de busca.
pub const QUERY_MAX: usize = 200;
/// E-mail maior que isto abre aos pedaços, sem baixar os anexos (spec 28).
pub const PARTIAL_FROM: u32 = 512 * 1024;

// ---------------------------------------------------------------------------
// Leitura de respostas IMAP

/// Pedaço de uma resposta: átomo, texto (entre aspas ou literal), NIL ou
/// lista entre parênteses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Tok {
    Atom(String),
    Str(Vec<u8>),
    Nil,
    List(Vec<Tok>),
}

impl Tok {
    fn text(&self) -> Option<Cow<'_, str>> {
        match self {
            Tok::Atom(a) => Some(Cow::Borrowed(a)),
            Tok::Str(bytes) => Some(String::from_utf8_lossy(bytes)),
            _ => None,
        }
    }

    fn bytes(&self) -> &[u8] {
        match self {
            Tok::Str(bytes) => bytes,
            Tok::Atom(a) => a.as_bytes(),
            _ => &[],
        }
    }

    fn number(&self) -> Option<u32> {
        match self {
            Tok::Atom(a) => a.parse().ok(),
            _ => None,
        }
    }
}

/// Lê a linha de uma resposta (com os literais no lugar dos `{n}`).
pub(crate) fn tokens(response: &Response) -> Vec<Tok> {
    let mut parser = Tokens {
        depth: 0,
        line: response.line.as_bytes(),
        pos: 0,
        literals: response.literals.iter(),
    };
    parser.list(None)
}

struct Tokens<'a> {
    line: &'a [u8],
    pos: usize,
    literals: std::slice::Iter<'a, Vec<u8>>,
    /// Listas abertas agora: aninhamento absurdo (estrutura de e-mail
    /// hostil) para a leitura em vez de estourar a pilha.
    depth: usize,
}

/// Listas dentro de listas numa resposta.
const TOKENS_DEPTH_MAX: usize = 64;

impl Tokens<'_> {
    fn list(&mut self, close: Option<u8>) -> Vec<Tok> {
        let mut out = Vec::new();
        while self.pos < self.line.len() {
            let c = self.line[self.pos];
            match c {
                b' ' => self.pos += 1,
                b')' | b']' if Some(c) == close => {
                    self.pos += 1;
                    return out;
                }
                b'(' => {
                    self.pos += 1;
                    if self.depth >= TOKENS_DEPTH_MAX {
                        self.pos = self.line.len();
                        return out;
                    }
                    self.depth += 1;
                    out.push(Tok::List(self.list(Some(b')'))));
                    self.depth -= 1;
                }
                b'"' => out.push(self.quoted()),
                b'{' => match self.literal() {
                    Some(tok) => out.push(tok),
                    None => out.push(self.atom()),
                },
                _ => {
                    let tok = self.atom();
                    if tok == Tok::Atom(String::new()) {
                        // Caractere solto (`)` sem par): pula.
                        self.pos += 1;
                    } else {
                        out.push(tok);
                    }
                }
            }
        }
        out
    }

    fn quoted(&mut self) -> Tok {
        self.pos += 1;
        let mut out = Vec::new();
        while self.pos < self.line.len() {
            let c = self.line[self.pos];
            self.pos += 1;
            match c {
                b'\\' if self.pos < self.line.len() => {
                    out.push(self.line[self.pos]);
                    self.pos += 1;
                }
                b'"' => break,
                _ => out.push(c),
            }
        }
        Tok::Str(out)
    }

    /// `{n}` ou `{n+}`: o próximo literal guardado.
    fn literal(&mut self) -> Option<Tok> {
        let rest = &self.line[self.pos..];
        let end = rest.iter().position(|&b| b == b'}')?;
        let inner = &rest[1..end];
        let inner = inner.strip_suffix(b"+").unwrap_or(inner);
        if inner.is_empty() || !inner.iter().all(u8::is_ascii_digit) {
            return None;
        }
        self.pos += end + 1;
        Some(Tok::Str(self.literals.next().cloned().unwrap_or_default()))
    }

    /// Átomo; `[...]` entra inteiro (ex.: `BODY[HEADER.FIELDS (FROM)]<0>`).
    fn atom(&mut self) -> Tok {
        let start = self.pos;
        let mut depth = 0usize;
        while self.pos < self.line.len() {
            let c = self.line[self.pos];
            match c {
                b'[' => depth += 1,
                b']' if depth > 0 => depth -= 1,
                b' ' | b'(' | b')' | b'"' | b'{' if depth == 0 => break,
                _ => {}
            }
            self.pos += 1;
        }
        let text = String::from_utf8_lossy(&self.line[start..self.pos]).into_owned();
        if text.eq_ignore_ascii_case("NIL") {
            Tok::Nil
        } else {
            Tok::Atom(text)
        }
    }
}

#[cfg(test)]
pub(crate) fn tokens_of_line(line: &str) -> Vec<Tok> {
    tokens(&Response {
        line: line.to_owned(),
        literals: Vec::new(),
    })
}

/// Resposta sem tag do tipo `* <word> ...` (ex.: `LIST`, `SEARCH`): o resto.
fn untagged<'a>(toks: &'a [Tok], word: &str) -> Option<&'a [Tok]> {
    match toks {
        [Tok::Atom(star), Tok::Atom(w), rest @ ..]
            if star == "*" && w.eq_ignore_ascii_case(word) =>
        {
            Some(rest)
        }
        _ => None,
    }
}

/// `* <n> FETCH (...)`: os pares chave/valor.
fn fetch_items(toks: &[Tok]) -> Option<HashMap<String, &Tok>> {
    let [Tok::Atom(star), Tok::Atom(_), Tok::Atom(word), Tok::List(items)] = toks else {
        return None;
    };
    if star != "*" || !word.eq_ignore_ascii_case("FETCH") {
        return None;
    }
    let mut map = HashMap::new();
    let mut iter = items.iter();
    while let (Some(Tok::Atom(key)), Some(value)) = (iter.next(), iter.next()) {
        map.insert(fetch_key(key), value);
    }
    Some(map)
}

/// Normaliza a chave de um item de FETCH: `BODY[HEADER.FIELDS (...)]` vira
/// `BODY[HEADER`, `BODY[TEXT]<0>` vira `BODY[TEXT]`.
fn fetch_key(key: &str) -> String {
    let upper = key.to_ascii_uppercase();
    if let Some(rest) = upper.strip_prefix("BODY[") {
        if rest.starts_with("HEADER") {
            return "BODY[HEADER".into();
        }
        let end = rest.find(']').unwrap_or(rest.len());
        return format!("BODY[{}]", &rest[..end]);
    }
    upper
}

/// Valor de um campo do cabeçalho principal (linhas de continuação
/// juntadas), sem decodificar.
fn header_field(raw: &[u8], name: &str) -> Option<String> {
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .or_else(|| raw.windows(2).position(|w| w == b"\n\n"))
        .unwrap_or(raw.len().min(256 * 1024));
    let header = String::from_utf8_lossy(&raw[..end]);
    let mut found: Option<String> = None;
    for line in header.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.starts_with([' ', '\t']) {
            if let Some(v) = found.as_mut() {
                v.push(' ');
                v.push_str(line.trim());
            }
            continue;
        }
        if found.is_some() {
            break;
        }
        if let Some((key, value)) = line.split_once(':') {
            if key.trim().eq_ignore_ascii_case(name) {
                found = Some(value.trim().to_owned());
            }
        }
    }
    found
}

/// Melhor destino do `List-Unsubscribe`: o primeiro `https:` (ou `http:`),
/// senão o primeiro `mailto:`. Endereços longos ou com espaços são
/// recusados.
fn unsubscribe_target(value: &str) -> Option<String> {
    let items: Vec<&str> = value
        .split('<')
        .skip(1)
        .filter_map(|p| p.split_once('>').map(|(u, _)| u.trim()))
        .filter(|u| u.len() <= 2000 && !u.chars().any(|c| c.is_whitespace() || c.is_control()))
        .collect();
    let lower = |u: &str| u.to_ascii_lowercase();
    items
        .iter()
        .find(|u| lower(u).starts_with("https://") || lower(u).starts_with("http://"))
        .or_else(|| items.iter().find(|u| lower(u).starts_with("mailto:")))
        .map(|u| (*u).to_owned())
}

/// UIDs novos de uma cópia ou movimentação (`[COPYUID v origem destino]`),
/// na ordem dos de origem (vazio se o servidor não informa), e a
/// UIDVALIDITY do destino (o `v`).
fn copied(lines: &[&str]) -> (Option<u32>, Vec<(u32, u32)>) {
    fn expand(set: &str) -> Option<Vec<u32>> {
        let mut out = Vec::new();
        for piece in set.split(',') {
            match piece.split_once(':') {
                Some((a, b)) => {
                    let (a, b): (u32, u32) = (a.parse().ok()?, b.parse().ok()?);
                    let (lo, hi) = (a.min(b), a.max(b));
                    if hi - lo > 10_000 || out.len() > 10_000 {
                        return None;
                    }
                    out.extend(lo..=hi);
                }
                None => out.push(piece.parse().ok()?),
            }
        }
        Some(out)
    }
    let mut pairs = Vec::new();
    let mut validity = None;
    for line in lines {
        let upper = line.to_ascii_uppercase();
        let Some(start) = upper.find("[COPYUID ") else {
            continue;
        };
        let rest = &line[start + 9..];
        let rest = rest.split(']').next().unwrap_or("");
        let mut words = rest.split_whitespace();
        let (Some(v), Some(from), Some(to)) = (words.next(), words.next(), words.next()) else {
            continue;
        };
        if let (Some(from), Some(to)) = (expand(from), expand(to)) {
            if from.len() == to.len() {
                pairs.extend(from.into_iter().zip(to));
                validity = validity.or(v.parse().ok());
            }
        }
    }
    (validity, pairs)
}

/// Resultado de mover: os UIDs novos no destino (na ordem dos de origem;
/// vazio se o servidor não diz) e a geração (UIDVALIDITY) do destino, para
/// que desfazer confira que é a mesma pasta.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Moved {
    pub uids: Vec<u32>,
    pub validity: Option<u32>,
}

/// Mensagens tratadas pelas regras de cada vez.
pub const RULES_BATCH: usize = 100;

/// O que uma rodada das regras fez (spec 71).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleRun {
    /// Até que UID já foi visto.
    #[serde(skip)]
    pub last: u32,
    /// Ficaram mensagens novas para a próxima.
    pub more: bool,
    pub moved: u32,
    pub marked: u32,
    /// Marcas das mensagens tratadas.
    #[serde(skip)]
    pub done: Vec<String>,
    /// Pastas de destino que não existem ou recusaram.
    pub failed: Vec<String>,
    /// O servidor recusou marcar como lida ou com estrela.
    pub unmarked: bool,
    /// UIDs que saíram da pasta, e a geração dela.
    pub gone: Vec<u32>,
    pub validity: Option<u32>,
    /// Alguma recusa pode ser passageira (caixa cheia, servidor ocupado):
    /// vale tentar de novo.
    #[serde(skip)]
    pub refused: bool,
    /// Mandou algum comando de mudança, mesmo que a rodada tenha caído.
    #[serde(skip)]
    pub acted: bool,
}

impl RuleRun {
    fn fail(&mut self, folder: &str) {
        if !self.failed.iter().any(|f| f == folder) {
            self.failed.push(folder.to_owned());
        }
    }
}

/// Recusa que tentar de novo não resolve.
fn lasting(text: &str) -> bool {
    let text = text.to_ascii_uppercase();
    ["[TRYCREATE", "[NONEXISTENT", "[NOPERM", "[CANNOT"]
        .iter()
        .any(|code| text.contains(code))
}

/// Filtro rápido da lista (spec 28).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Filter {
    #[default]
    All,
    Unread,
    Flagged,
    Attachments,
}

/// Mensagem aberta: a vista e, se veio inteira, os bytes (para os anexos).
pub struct Opened {
    pub view: MessageView,
    pub raw: Option<Vec<u8>>,
}

/// Um único campo de busca global na janela principal. Um fechamento
/// atrasado de uma consulta não pode cancelar o que veio depois dela.
#[derive(Default)]
pub struct SearchSession(AtomicU64);

impl SearchSession {
    pub fn begin(&self) -> u64 {
        self.0.fetch_add(1, Ordering::AcqRel) + 1
    }
    pub fn active(&self, ticket: u64) -> bool {
        ticket != 0 && self.0.load(Ordering::Acquire) == ticket
    }
    pub fn end(&self, ticket: u64) {
        let _ = self.0.compare_exchange(
            ticket,
            ticket.wrapping_add(1),
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
    pub fn invalidate(&self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}

/// Em uma caixa com milhares de acertos, ordena apenas a página pedida.
/// UID SEARCH pode responder fora de ordem e pular números.
fn uid_window(uids: &mut [u32], skip: usize, limit: usize) -> &[u32] {
    let n = uids.len().saturating_sub(skip).min(limit);
    if n == 0 {
        return &[];
    }
    // Se o servidor já enviou os UIDs em ordem,
    // basta recortar a faixa e, se necessário, inverter só essa página.
    if uids.is_sorted() {
        let end = uids.len() - skip;
        let page = &mut uids[end - n..end];
        page.reverse();
        return page;
    }
    if uids.is_sorted_by(|a, b| a >= b) {
        return &uids[skip..skip + n];
    }
    let newest = |a: &u32, b: &u32| b.cmp(a);
    if skip > 0 {
        uids.select_nth_unstable_by(skip, newest);
    }
    let tail = &mut uids[skip..];
    if n < tail.len() {
        tail.select_nth_unstable_by(n, newest);
    }
    let page = &mut tail[..n];
    page.sort_unstable_by(newest);
    page
}

/// Números de sequência (de, até) das até `PAGE_SIZE` mensagens depois das
/// `skip` mais novas de uma pasta com `exists`; `None` se já passou do fim.
fn seq_range(exists: u32, skip: u32) -> Option<(u32, u32)> {
    if skip >= exists {
        return None;
    }
    let high = exists - skip;
    Some((high.saturating_sub(PAGE_SIZE - 1).max(1), high))
}

// ---------------------------------------------------------------------------
// Pastas

/// Papel de uma pasta especial.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Inbox,
    Drafts,
    Sent,
    Archive,
    All,
    Flagged,
    Junk,
    Trash,
}

impl Role {
    fn order(role: Option<Role>) -> u8 {
        match role {
            Some(Role::Inbox) => 0,
            Some(Role::Flagged) => 1,
            Some(Role::Drafts) => 2,
            Some(Role::Sent) => 3,
            Some(Role::Archive) => 4,
            Some(Role::All) => 5,
            Some(Role::Junk) => 6,
            Some(Role::Trash) => 7,
            None => 8,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    /// Nome no servidor (mUTF-7), usado nos comandos.
    pub path: String,
    /// Nome para mostrar (último pedaço, decodificado).
    pub name: String,
    /// Nível na árvore (0 = raiz).
    pub depth: u32,
    pub role: Option<Role>,
    /// Não lidas (spec 40): `None` enquanto o servidor não disse, ou se a
    /// pasta não conta (Lixeira, Rascunhos, "Todos os e-mails").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unseen: Option<u32>,
}

/// Papel pela marcação do servidor (RFC 6154) ou, na falta, pelo nome.
fn folder_role(path: &str, flags: &[String]) -> Option<(Role, bool)> {
    if path.eq_ignore_ascii_case("INBOX") {
        return Some((Role::Inbox, true));
    }
    for flag in flags {
        let role = match flag.to_ascii_lowercase().as_str() {
            "\\sent" => Role::Sent,
            "\\trash" => Role::Trash,
            "\\junk" => Role::Junk,
            "\\drafts" => Role::Drafts,
            "\\archive" => Role::Archive,
            "\\all" => Role::All,
            "\\flagged" => Role::Flagged,
            _ => continue,
        };
        return Some((role, true));
    }
    let name = decode_mutf7(path).to_lowercase();
    let last = name.rsplit(['/', '.']).next().unwrap_or(&name).trim();
    let guess = match last {
        "sent" | "sent items" | "sent mail" | "sent messages" | "enviados" | "enviadas"
        | "itens enviados" | "mensagens enviadas" => Some(Role::Sent),
        "trash" | "deleted" | "deleted items" | "deleted messages" | "lixeira"
        | "itens excluídos" | "itens excluidos" => Some(Role::Trash),
        "spam" | "junk" | "junk e-mail" | "junk email" | "lixo eletrônico" | "lixo eletronico" => {
            Some(Role::Junk)
        }
        "drafts" | "rascunhos" => Some(Role::Drafts),
        "archive" | "archives" | "arquivo" | "arquivos" | "arquivados" => Some(Role::Archive),
        _ => None,
    };
    guess.map(|role| (role, false))
}

/// Lê as respostas de `LIST "" "*"`.
pub(crate) fn parse_list(responses: &[Response]) -> Vec<Folder> {
    let mut folders = Vec::new();
    let mut taken: Vec<Role> = Vec::new();
    let mut candidates: Vec<Option<(Role, bool)>> = Vec::new();
    for response in responses {
        let toks = tokens(response);
        let Some([Tok::List(flags), delimiter, name, ..]) = untagged(&toks, "LIST") else {
            continue;
        };
        let flags: Vec<String> = flags
            .iter()
            .filter_map(|f| f.text().map(Cow::into_owned))
            .collect();
        if flags.iter().any(|f| {
            f.eq_ignore_ascii_case("\\Noselect") || f.eq_ignore_ascii_case("\\NonExistent")
        }) {
            continue;
        }
        let Some(path) = name.text().map(Cow::into_owned) else {
            continue;
        };
        if path.is_empty() {
            continue;
        }
        let delimiter = delimiter.text().and_then(|d| d.chars().next());
        let decoded = decode_mutf7(&path);
        let (depth, last) = match delimiter {
            Some(d) => {
                let pieces: Vec<&str> = decoded.split(d).collect();
                (
                    pieces.len() as u32 - 1,
                    pieces.last().copied().unwrap_or(""),
                )
            }
            None => (0, decoded.as_str()),
        };
        let candidate = folder_role(&path, &flags);
        let name = last.to_owned();
        folders.push(Folder {
            path,
            name,
            depth,
            role: None,
            unseen: None,
        });
        candidates.push(candidate);
    }
    // Um papel por conta: marcados pelo servidor primeiro (na ordem da
    // lista), depois os palpites pelo nome para os papéis que sobraram.
    for by_flag in [true, false] {
        for (folder, candidate) in folders.iter_mut().zip(&candidates) {
            let Some((role, flagged)) = *candidate else {
                continue;
            };
            if flagged == by_flag && folder.role.is_none() && !taken.contains(&role) {
                taken.push(role);
                folder.role = Some(role);
            }
        }
    }
    for folder in &mut folders {
        if folder.role == Some(Role::Inbox) {
            folder.name = "Caixa de Entrada".to_owned();
        }
    }
    // Pastas especiais primeiro; o resto em ordem do servidor.
    folders.sort_by_key(|f| (Role::order(f.role), f.role.is_none()));
    folders
}

/// Decodifica um nome de pasta em UTF-7 modificado (RFC 3501, 5.1.3).
pub fn decode_mutf7(raw: &str) -> String {
    use base64::Engine;
    let mut out = String::new();
    let mut rest = raw;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('-') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let encoded = &after[..end];
        if encoded.is_empty() {
            out.push('&');
        } else {
            let b64 = encoded.replace(',', "/");
            let engine = base64::engine::general_purpose::STANDARD_NO_PAD;
            match engine.decode(b64.trim_end_matches('=')) {
                Ok(bytes) if bytes.len() % 2 == 0 => {
                    let units: Vec<u16> = bytes
                        .chunks(2)
                        .map(|c| u16::from_be_bytes([c[0], c[1]]))
                        .collect();
                    out.push_str(&String::from_utf16_lossy(&units));
                }
                _ => {
                    out.push('&');
                    out.push_str(encoded);
                    out.push('-');
                }
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------
// Lista de mensagens

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Addr {
    pub name: String,
    pub email: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Summary {
    pub uid: u32,
    pub from: Addr,
    pub to: Vec<Addr>,
    /// None: lista antiga ou cópias não interpretáveis. Só uma lista
    /// conhecida (inclusive vazia) permite agrupar por assunto.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cc: Option<Vec<Addr>>,
    /// O leitor só exibe o primeiro autor. Não assuma que ele identifica
    /// todos os participantes quando há coautores ou campos repetidos.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub incomplete_participants: bool,
    pub subject: String,
    /// Segundos desde 1970 (UTC).
    pub date: i64,
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub size: u32,
    pub preview: String,
    pub has_attachments: bool,
    /// Cabeçalhos de conversa (spec 40, R16): só com "Agrupar em conversas"
    /// ligado; lista guardada antes deles fica sem (R17).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub message_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub in_reply_to: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<String>,
    /// `X-GM-THRID` do Gmail (número do servidor, como texto).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// None: os cabeçalhos não foram pedidos ou a lista é antiga. Somente
    /// Some(false) pode ser proposta como resposta de uma pessoa.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automated: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Page {
    pub messages: Vec<Summary>,
    /// Total na pasta (ou encontrados na busca).
    pub total: u32,
    /// UIDVALIDITY da pasta quando a lista foi lida (RFC 9051, §2.3.1.1):
    /// se mudar, os UIDs desta lista podem ser de outras mensagens.
    pub validity: Option<u32>,
}

fn addresses(list: Option<&AddressList<'_>>) -> Vec<Addr> {
    let Some(list) = list else {
        return Vec::new();
    };
    list.mailboxes()
        .filter_map(|m| {
            let email = m.address().unwrap_or("").trim().to_owned();
            let name = fix_mojibake(m.name().unwrap_or("").trim()).into_owned();
            (!email.is_empty() || !name.is_empty()).then_some(Addr { name, email })
        })
        .take(100)
        .collect()
}

fn has_flag(flags: Option<&&Tok>, flag: &str) -> bool {
    matches!(flags, Some(Tok::List(list)) if list.iter().any(|f| f.text().is_some_and(|t| t.eq_ignore_ascii_case(flag))))
}

/// Monta o resumo de uma resposta de FETCH.
fn automated(header: &[u8]) -> bool {
    let field = |name| {
        header_field(header, name)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
    };
    !matches!(field("Auto-Submitted").as_str(), "" | "no")
        || !field("X-Autoreply").is_empty()
        || !field("X-Autorespond").is_empty()
        || matches!(field("Precedence").as_str(), "bulk" | "list" | "junk")
        || [
            "multipart/report",
            "message/disposition-notification",
            "message/delivery-status",
        ]
        .iter()
        .any(|v| field("Content-Type").starts_with(v))
}

fn summary(items: &HashMap<String, &Tok>) -> Option<Summary> {
    let uid = items.get("UID")?.number()?;
    // Aviso solto do servidor (`* n FETCH (UID x FLAGS ...)`, marcação
    // mudada por outro programa) não é resumo.
    let header = items.get("BODY[HEADER")?.bytes();
    // Marcada para apagar (expurgo pendente): fica fora da lista.
    if has_flag(items.get("FLAGS"), "\\Deleted") {
        return None;
    }
    let text = items.get("BODY[TEXT]").map(|t| t.bytes()).unwrap_or(&[]);
    let mut raw = Vec::with_capacity(header.len() + text.len() + 2);
    raw.extend_from_slice(header);
    if !raw.ends_with(b"\r\n\r\n") && !raw.ends_with(b"\n\n") {
        raw.extend_from_slice(b"\r\n");
    }
    raw.extend_from_slice(text);
    let message = MessageParser::default().parse(&raw);
    let flags = items.get("FLAGS");
    let mut out = Summary {
        uid,
        seen: has_flag(flags, "\\Seen"),
        flagged: has_flag(flags, "\\Flagged"),
        answered: has_flag(flags, "\\Answered"),
        size: items
            .get("RFC822.SIZE")
            .and_then(|t| t.number())
            .unwrap_or(0),
        ..Default::default()
    };
    if let Some(message) = &message {
        let from = message.from();
        let to = message.to();
        let copies = message.cc();
        // O iterador de caixas omite grupos vazios (por exemplo,
        // "Undisclosed recipients:;"). Confira antes de achatar os campos.
        let incomplete = [&from, &to, &copies].into_iter().flatten().any(|list| {
            list.groups()
                .any(|(_, mut members)| members.next().is_none())
                || list
                    .mailboxes()
                    .any(|m| m.address().is_none_or(|a| a.trim().is_empty()))
        });
        let authors = addresses(from.as_ref());
        out.from = authors.first().cloned().unwrap_or_default();
        out.to = addresses(to.as_ref());
        let fields = message.headers();
        out.incomplete_participants = incomplete
            || authors.len() != 1
            || ["From", "To", "Cc"]
                .iter()
                .any(|name| fields.all(*name).nth(1).is_some())
            || (out.to.is_empty() && fields.contains("To"));
        let cc = addresses(copies.as_ref());
        if !cc.is_empty() || header_field(header, "Cc").is_none() {
            out.cc = Some(cc);
        }
        out.subject = crate::clip(&subject_of(message, &raw), SUBJECT_MAX);
        out.date = message.date().map(|d| d.to_timestamp()).unwrap_or(0);
        out.preview = body_preview(message, PREVIEW_CHARS * 2)
            .map(|p| one_line(&p, PREVIEW_CHARS))
            .unwrap_or_default();
        out.has_attachments = message.content_type().is_some_and(|ct| {
            ct.ctype().eq_ignore_ascii_case("multipart")
                && ct
                    .subtype()
                    .is_some_and(|s| s.eq_ignore_ascii_case("mixed"))
        });
    }
    // Conversa (spec 40, R16): só vêm quando pedidos.
    if let Some(v) = header_field(header, "Message-ID") {
        out.message_id = message_ids(&v, 1).pop().unwrap_or_default();
    }
    if let Some(v) = header_field(header, "In-Reply-To") {
        out.in_reply_to = message_ids(&v, 1).pop().unwrap_or_default();
    }
    if let Some(v) = header_field(header, "References") {
        let mut end = v.len().min(REFERENCES_BYTES);
        while !v.is_char_boundary(end) {
            end -= 1;
        }
        out.references = message_ids(&v[..end], REFERENCES_MAX);
    }
    out.thread = items
        .get("X-GM-THRID")
        .and_then(|t| t.text())
        .filter(|t| !t.is_empty() && t.len() <= 30 && t.bytes().all(|b| b.is_ascii_digit()))
        .map(Cow::into_owned);
    if out.date == 0 {
        out.date = items
            .get("INTERNALDATE")
            .and_then(|t| t.text())
            .and_then(|t| parse_internal_date(&t))
            .unwrap_or(0);
    }
    Some(out)
}

/// `References` lido até este tamanho e esta quantidade de ids (spec 40, R16).
const REFERENCES_BYTES: usize = 2048;
const REFERENCES_MAX: usize = 40;

/// Ids `<...>` de um cabeçalho (`Message-ID`, `In-Reply-To`,
/// `References`), até `max`; id longo demais ou com espaço é ignorado.
fn message_ids(value: &str, max: usize) -> Vec<String> {
    value
        .split('<')
        .skip(1)
        .filter_map(|p| p.split_once('>').map(|(id, _)| id.trim()))
        .filter(|id| !id.is_empty() && id.len() <= 250 && !id.chars().any(char::is_whitespace))
        .take(max)
        .map(|id| format!("<{id}>"))
        .collect()
}

/// Pasta que mostra o número de não lidas (spec 40, R1).
pub fn counts_unseen(role: Option<Role>) -> bool {
    !matches!(role, Some(Role::Trash | Role::Drafts | Role::All))
}

/// Pastas consultadas por rodada sem `LIST-STATUS` (spec 40, R2).
pub const COUNT_BATCH: usize = 12;

/// Lê `* STATUS <pasta> (UNSEEN n ...)`: pasta (como o servidor escreve) →
/// não lidas.
fn parse_status(responses: &[Response]) -> HashMap<String, u32> {
    let mut out = HashMap::new();
    for response in responses {
        let toks = tokens(response);
        let Some([name, Tok::List(items), ..]) = untagged(&toks, "STATUS") else {
            continue;
        };
        let Some(name) = name.text() else {
            continue;
        };
        let mut iter = items.iter();
        while let (Some(key), Some(value)) = (iter.next(), iter.next()) {
            if key.text().is_some_and(|k| k.eq_ignore_ascii_case("UNSEEN")) {
                if let Some(n) = value.number() {
                    out.insert(name.into_owned(), n);
                }
                break;
            }
        }
    }
    out
}

/// Caixa de Entrada do Gmail só com a aba Principal (spec 40, R5): o
/// número dela é o contador da conta (spec 09, R8), não o `UNSEEN`.
pub fn with_inbox_count(folders: &mut [Folder], account_count: Option<u32>) {
    if let Some(n) = account_count {
        for f in folders.iter_mut().filter(|f| f.role == Some(Role::Inbox)) {
            f.unseen = Some(n);
        }
    }
}

/// Texto numa linha só, sem espaços repetidos, até `max` caracteres.
/// Códigos de HTML escritos no texto puro (`&#8202;`, `&nbsp;`, comuns no
/// texto de abertura dos e-mails de propaganda) viram o caractere, e os
/// invisíveis (espaço de largura zero) somem.
fn one_line(text: &str, max: usize) -> String {
    let text = decode_entities(text);
    let joined = text
        .split(|c: char| c.is_whitespace() || invisible(c))
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    crate::clip(&joined, max)
}

fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}' | '\u{034F}' | '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FEFF}'
    )
}

/// `&#8202;`, `&#x200a;` e os nomes mais usados; o resto fica como está.
fn decode_entities(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('&') {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest[1..].find(';').map(|e| e + 1).filter(|&e| e <= 10);
        let decoded = end.and_then(|e| {
            let name = &rest[1..e];
            let c = if let Some(num) = name.strip_prefix('#') {
                let n = match num.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => num.parse().ok(),
                }?;
                char::from_u32(n).filter(|c| !c.is_control() || c.is_whitespace())?
            } else {
                match name {
                    "nbsp" | "ensp" | "emsp" | "thinsp" | "hairsp" => ' ',
                    "zwnj" | "zwj" | "shy" => '\u{200B}',
                    "amp" => '&',
                    "lt" => '<',
                    "gt" => '>',
                    "quot" => '"',
                    "apos" => '\'',
                    _ => return None,
                }
            };
            Some((c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out.into()
}

/// Texto em UTF-8 que o remetente rotulou como ISO-8859-1/Windows-1252
/// ("OperaÃ§Ã£o", "â–’"): volta para os bytes originais e, se formam UTF-8
/// válido com algum caractere acentuado, usa esse. Texto latino correto
/// ("Operação") não forma UTF-8 válido e fica como está.
pub fn fix_mojibake(text: &str) -> std::borrow::Cow<'_, str> {
    // Bytes 0x80–0x9F no Windows-1252.
    const CP1252: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž',
        '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}',
        'ž', 'Ÿ',
    ];
    if text.is_ascii() || !text.chars().any(|c| matches!(c, 'Â'..='ô')) {
        return text.into();
    }
    let mut bytes = Vec::with_capacity(text.len());
    for c in text.chars() {
        let b = if (c as u32) < 0x80 || ((c as u32) >= 0xA0 && (c as u32) <= 0xFF) {
            c as u32 as u8
        } else if let Some(i) = CP1252.iter().position(|&x| x == c) {
            0x80 + i as u8
        } else {
            return text.into();
        };
        bytes.push(b);
    }
    match String::from_utf8(bytes) {
        Ok(fixed) if !fixed.is_ascii() => fixed.into(),
        _ => text.into(),
    }
}

/// UTF-8 com os bytes inválidos lidos como Windows-1252 (rodapé em Latin-1
/// num e-mail UTF-8, ou um e-mail todo em Latin-1). Com `cut` (prévia de
/// 2 KB), um caractere cortado no fim sai.
fn utf8_or_cp1252(bytes: &[u8], cut: bool) -> String {
    let mut out = String::with_capacity(bytes.len());
    let mut rest = bytes;
    loop {
        match std::str::from_utf8(rest) {
            Ok(text) => {
                out.push_str(text);
                return out;
            }
            Err(e) => {
                let (good, bad) = rest.split_at(e.valid_up_to());
                // Válido até ali: já conferido.
                out.push_str(std::str::from_utf8(good).unwrap_or_default());
                let len = match e.error_len() {
                    Some(len) => len,
                    None if cut => return out,
                    None => bad.len(),
                };
                out.push_str(&mail_parser::Charset::Windows1252.decode(&bad[..len]));
                rest = &bad[len..];
            }
        }
    }
}

/// UTF-8 válido com acentos; com `cut`, aceita um caractere cortado no fim.
fn utf8_with_accents(bytes: &[u8], cut: bool) -> Option<String> {
    let text = match std::str::from_utf8(bytes) {
        Ok(t) => t,
        Err(e) if cut && e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    (!text.is_ascii()).then(|| text.to_owned())
}

/// Bytes já sem a codificação de transporte em texto, conforme o que o
/// remetente usou de fato (spec 38):
/// - sem charset, com charset UTF-8 ou desconhecido: UTF-8, com os bytes
///   inválidos lidos como Windows-1252 (o Latin-1 dos programas antigos),
///   em vez de `�`;
/// - rotulado como Latin (ISO-8859-1/2/15, Windows-1250/1252, US-ASCII) mas
///   formando UTF-8 válido com acentos: UTF-8 (texto latino de verdade
///   praticamente nunca forma UTF-8 válido), em vez de "OperaÃ§Ã£o";
/// - os demais charsets como rotulados.
pub fn decode_text(bytes: &[u8], label: Option<&str>) -> String {
    decode_text_cut(bytes, label, false)
}

/// [`decode_text`] de um começo cortado (`cut`: prévia da lista).
fn decode_text_cut(bytes: &[u8], label: Option<&str>, cut: bool) -> String {
    use mail_parser::Charset;
    let charset = label
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .and_then(|l| Charset::from_label(l.as_bytes()));
    match charset {
        None | Some(Charset::Utf8) => utf8_or_cp1252(bytes, cut),
        Some(
            c @ (Charset::Windows1252
            | Charset::Windows1250
            | Charset::Iso8859_2
            | Charset::Iso8859_15),
        ) => utf8_with_accents(bytes, cut).unwrap_or_else(|| c.decode(bytes).into_owned()),
        Some(c) => c.decode(bytes).into_owned(),
    }
}

/// Charset declarado no próprio HTML (`<meta charset>` ou `http-equiv`),
/// nos primeiros 4 KB.
fn meta_charset(bytes: &[u8]) -> Option<String> {
    let head = &bytes[..bytes.len().min(4096)];
    let lower = String::from_utf8_lossy(head).to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(at) = rest.find("<meta") {
        rest = &rest[at + 5..];
        let tag = &rest[..rest.find('>').unwrap_or(rest.len())];
        if let Some(c) = tag.find("charset=") {
            let value = tag[c + 8..].trim_start_matches(['"', '\'', ' ']);
            let end = value
                .find(|ch: char| {
                    !(ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ':' | '.'))
                })
                .unwrap_or(value.len());
            if end > 0 {
                // Como no navegador: UTF-16 declarado no HTML vale UTF-8.
                let label = &value[..end];
                return Some(
                    if label.starts_with("utf-16") || label.starts_with("unicode") {
                        "utf-8".to_owned()
                    } else {
                        label.to_owned()
                    },
                );
            }
        }
    }
    None
}

/// Texto de uma parte de texto ou HTML, com [`decode_text`]. No HTML sem
/// charset no cabeçalho da parte, vale o da `<meta>`.
fn part_text(part: &mail_parser::MessagePart<'_>) -> Option<String> {
    part_text_cut(part, false)
}

fn part_text_cut(part: &mail_parser::MessagePart<'_>, cut: bool) -> Option<String> {
    if !part.is_text() {
        return None;
    }
    let bytes = part.decoded();
    let declared = part
        .content_type()
        .and_then(|ct| ct.attribute("charset"))
        .map(str::to_owned)
        .filter(|l| !l.trim().is_empty());
    let label = declared.or_else(|| {
        part.is_content_type("text", "html")
            .then(|| meta_charset(&bytes))
            .flatten()
    });
    Some(decode_text_cut(&bytes, label.as_deref(), cut))
}

fn is_html(part: &mail_parser::MessagePart<'_>) -> bool {
    matches!(part.kind(), mail_parser::PartKind::Html)
}

/// Corpo em texto puro (o HTML vira texto quando não há versão em texto).
fn body_text(message: &mail_parser::Message<'_>) -> Option<String> {
    let part = message.text_body().next()?;
    let text = part_text(&part)?;
    Some(if is_html(&part) {
        mail_parser::html_to_text(&text)
    } else {
        text
    })
}

/// HTML do corpo, só quando o e-mail tem uma parte HTML de verdade.
fn body_html(message: &mail_parser::Message<'_>) -> Option<String> {
    let part = message.html_body().next()?;
    if !is_html(&part) {
        return None;
    }
    part_text(&part)
}

/// Prévia do corpo para a lista (dos primeiros 2 KB), com o mesmo cuidado
/// de charset.
fn body_preview(message: &mail_parser::Message<'_>, max: usize) -> Option<String> {
    let part = message
        .text_body()
        .next()
        .or_else(|| message.html_body().next())?;
    let text = part_text_cut(&part, true)?;
    Some(if is_html(&part) {
        mail_parser::preview_html(&text, max)
    } else {
        mail_parser::preview_text(&text, max).into_owned()
    })
}

/// Assunto com o charset certo: cabeçalho em 8 bits sem codificação
/// (`Subject: Operação` em Latin-1) é lido como Windows-1252, não `�`.
fn subject_of(message: &mail_parser::Message<'_>, raw: &[u8]) -> String {
    let subject = message.subject().unwrap_or("").trim();
    if subject.contains('\u{FFFD}') {
        if let Some(bytes) = raw_header(raw, "Subject") {
            if std::str::from_utf8(&bytes).is_err() && !bytes.windows(2).any(|w| w == b"=?") {
                return decode_text(&bytes, None).trim().to_owned();
            }
        }
    }
    fix_mojibake(subject).into_owned()
}

/// Valor cru (desdobrado) de um cabeçalho, em bytes.
fn raw_header(raw: &[u8], name: &str) -> Option<Vec<u8>> {
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .or_else(|| raw.windows(2).position(|w| w == b"\n\n"))
        .unwrap_or(raw.len());
    let mut value: Option<Vec<u8>> = None;
    for line in raw[..end].split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let continuation = line.first().is_some_and(|b| *b == b' ' || *b == b'\t');
        match (&mut value, continuation) {
            (Some(v), true) => {
                v.push(b' ');
                v.extend_from_slice(line.trim_ascii());
            }
            (Some(_), false) => break,
            (None, false) => {
                if line.len() > name.len()
                    && line[..name.len()].eq_ignore_ascii_case(name.as_bytes())
                    && line[name.len()] == b':'
                {
                    value = Some(line[name.len() + 1..].trim_ascii().to_vec());
                }
            }
            (None, true) => {}
        }
    }
    value
}

/// `INTERNALDATE` ("17-Jul-1996 02:44:25 -0700") em segundos UTC.
fn parse_internal_date(text: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let mut words = text.split_whitespace();
    let date = words.next()?;
    let time = words.next()?;
    let zone = words.next().unwrap_or("+0000");
    let mut d = date.split('-');
    let day: i64 = d.next()?.parse().ok()?;
    let month_name = d.next()?.to_ascii_lowercase();
    let month = MONTHS.iter().position(|m| *m == month_name)? as i64 + 1;
    let year: i64 = d.next()?.parse().ok()?;
    let mut t = time.split(':');
    let (h, m, s): (i64, i64, i64) = (
        t.next()?.parse().ok()?,
        t.next()?.parse().ok()?,
        t.next()?.parse().ok()?,
    );
    let sign = if zone.starts_with('-') { -1 } else { 1 };
    let digits = zone.trim_start_matches(['+', '-']);
    let zh: i64 = digits.get(..2)?.parse().ok()?;
    let zm: i64 = digits.get(2..4)?.parse().ok()?;
    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + h * 3600 + m * 60 + s - sign * (zh * 3600 + zm * 60))
}

/// Dias desde 1970-01-01 (algoritmo de Howard Hinnant).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

// ---------------------------------------------------------------------------
// Mensagem aberta

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Attachment {
    /// Posição entre os anexos (para baixar depois).
    pub index: u32,
    pub name: String,
    pub mime: String,
    pub size: u64,
    /// Cópia guardada para ler sem rede (spec 42, R26); só na resposta.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stored: bool,
}

/// `Deserialize` com `default` (spec 42): a cópia guardada de uma versão
/// anterior do próprio formato abre com os campos que faltarem vazios.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MessageView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invitation: Option<crate::invitation::Invitation>,
    pub uid: u32,
    pub subject: String,
    pub from: Vec<Addr>,
    pub to: Vec<Addr>,
    pub cc: Vec<Addr>,
    pub reply_to: Vec<Addr>,
    pub date: i64,
    pub message_id: String,
    pub references: Vec<String>,
    /// HTML já limpo (sem scripts, formulários nem endereços relativos).
    pub html: Option<String>,
    /// O HTML pede imagens ou estilos de fora (ficam bloqueados até o
    /// usuário pedir).
    pub has_remote: bool,
    pub text: String,
    pub attachments: Vec<Attachment>,
    pub seen: bool,
    pub flagged: bool,
    /// Endereço para sair da lista (`List-Unsubscribe`): `https:` ou
    /// `mailto:` (spec 28).
    pub unsubscribe: Option<String>,
    /// Quem mandou pede confirmação de leitura, e ela ainda não foi
    /// respondida: o endereço para onde ela iria (spec 56). Só na resposta;
    /// a cópia guardada sem rede não leva.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipt_to: Option<String>,
    /// Relatório de entrega (spec 61, R5): o que o servidor informou de
    /// cada destinatário. Vazio quando a mensagem não é um relatório.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub delivery: Vec<DeliveryLine>,
    /// Mostrada da cópia guardada, sem rede (spec 42, R7); só na resposta.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub offline: bool,
    /// Quando a cópia foi guardada (segundos Unix), com `offline`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<i64>,
}

/// Uma linha do relatório de entrega (spec 61, R5): o que o servidor
/// informou de um destinatário. Texto de fora, mostrado como texto.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeliveryLine {
    pub recipient: String,
    /// `delivered`, `relayed`, `expanded`, `delayed` ou `failed`.
    pub action: String,
    /// Código do servidor (`2.0.0`), se veio.
    pub status: String,
    /// O motivo que o servidor deu (`Diagnostic-Code`), se veio.
    pub detail: String,
}

/// Destinatários lidos de um relatório, no máximo.
const DELIVERY_MAX: usize = 20;
const DELIVERY_FIELD_MAX: usize = 200;
const DELIVERY_ACTIONS: [&str; 5] = ["delivered", "relayed", "expanded", "delayed", "failed"];

/// Marca invisível que muda a ordem ou a junção do texto (bidirecionais,
/// largura zero): num texto de fora, serve para disfarçar o que se lê.
fn is_format_mark(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// Campo de um bloco do relatório, numa linha, sem controles nem marcas
/// invisíveis, e cortado.
fn delivery_field(text: &str) -> String {
    let flat: String = text
        .chars()
        .filter(|c| !is_format_mark(*c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    crate::clip(
        &flat.split_whitespace().collect::<Vec<_>>().join(" "),
        DELIVERY_FIELD_MAX,
    )
}

/// Os blocos por destinatário de uma parte `message/delivery-status`
/// (RFC 3464): grupos de campos separados por linha em branco; o primeiro
/// fala da mensagem, os que têm `Final-Recipient` falam de um destinatário.
pub fn delivery_status(body: &[u8]) -> Vec<DeliveryLine> {
    // Relatório é pequeno: o que passar disso não é lido.
    let text = String::from_utf8_lossy(&body[..body.len().min(256 * 1024)]);
    let mut out = Vec::new();
    for block in text.replace("\r\n", "\n").split("\n\n") {
        let mut fields: Vec<(String, String)> = Vec::new();
        for line in block.split('\n') {
            if line.starts_with([' ', '\t']) {
                if let Some((_, value)) = fields.last_mut() {
                    value.push(' ');
                    value.push_str(line.trim());
                }
            } else if let Some((key, value)) = line.split_once(':') {
                fields.push((key.trim().to_ascii_lowercase(), value.trim().to_owned()));
            }
        }
        let get = |name: &str| {
            fields
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };
        // `rfc822; ana@x.com`: o endereço vem depois do tipo.
        let address = |v: &str| delivery_field(v.split_once(';').map_or(v, |(_, a)| a));
        let Some(last) = get("final-recipient") else {
            continue;
        };
        let action = get("action")
            .map(|a| {
                a.split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase()
            })
            .unwrap_or_default();
        if !DELIVERY_ACTIONS.contains(&action.as_str()) {
            continue;
        }
        // O endereço que a pessoa escreveu, quando o servidor o devolve.
        let recipient = get("original-recipient")
            .map(address)
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| address(last));
        // Só o que tem forma de endereço: uma frase no lugar dele não vira
        // linha do Papeo (o relatório original continua à vista).
        if !recipient.contains('@') || recipient.contains(char::is_whitespace) {
            continue;
        }
        out.push(DeliveryLine {
            recipient,
            action,
            status: delivery_field(get("status").unwrap_or("")),
            detail: delivery_field(
                get("diagnostic-code").map_or("", |v| v.split_once(';').map_or(v, |(_, d)| d)),
            ),
        });
        if out.len() == DELIVERY_MAX {
            break;
        }
    }
    out
}

/// O relatório de entrega de uma mensagem `multipart/report` (spec 61).
fn delivery_report(message: &mail_parser::Message<'_>) -> Vec<DeliveryLine> {
    // A primeira parte é a mensagem inteira.
    let mut parts = message.parts();
    if !parts
        .next()
        .is_some_and(|root| root.is_content_type("multipart", "report"))
    {
        return Vec::new();
    }
    parts
        .find(|part| part.is_content_type("message", "delivery-status"))
        .map(|part| delivery_status(&part.decoded()))
        .unwrap_or_default()
}

/// O convite da mensagem e os bytes dele.
fn first_invitation(message: &mail_parser::Message<'_>) -> Option<crate::invitation::Invitation> {
    message
        .parts()
        .filter(|p| {
            p.is_content_type("text", "calendar")
                || p.attachment_name()
                    .is_some_and(|n| n.to_ascii_lowercase().ends_with(".ics"))
        })
        .take(3)
        .find_map(|p| {
            let body = p.decoded();
            crate::invitation::parse(&body).map(|item| crate::invitation::Invitation {
                source: body.into_owned(),
                ..item
            })
        })
}

/// Bytes do convite de uma mensagem inteira, para responder (spec 69).
pub fn invitation_body(raw: &[u8]) -> Option<Vec<u8>> {
    first_invitation(&MessageParser::default().parse(raw)?).map(|item| item.source)
}

/// Monta a mensagem para a tela a partir do e-mail inteiro.
pub fn message_view(uid: u32, raw: &[u8]) -> MessageView {
    let mut view = MessageView {
        uid,
        ..Default::default()
    };
    let Some(message) = MessageParser::default().parse(raw) else {
        view.text = String::from_utf8_lossy(raw).into_owned();
        return view;
    };
    view.subject = crate::clip(&subject_of(&message, raw), 1000);
    view.from = addresses(message.from().as_ref());
    view.to = addresses(message.to().as_ref());
    view.cc = addresses(message.cc().as_ref());
    view.reply_to = addresses(message.reply_to().as_ref());
    view.date = message.date().map(|d| d.to_timestamp()).unwrap_or(0);
    view.message_id = message.message_id().unwrap_or("").trim().to_owned();
    let mut references: Vec<String> = message
        .references()
        .map(|list| list.iter().map(|r| r.trim().to_owned()).collect())
        .unwrap_or_default();
    if references.is_empty() {
        if let Some(list) = message.in_reply_to() {
            references.extend(list.iter().map(|r| r.trim().to_owned()));
        }
    }
    references.retain(|r| !r.is_empty() && r.len() < 1000);
    references.truncate(50);
    view.references = references;
    view.text = body_text(&message).unwrap_or_default();
    view.unsubscribe = header_field(raw, "List-Unsubscribe").and_then(|v| unsubscribe_target(&v));
    view.receipt_to = receipt_request(raw);
    view.delivery = delivery_report(&message);
    view.invitation = first_invitation(&message);

    // Imagens embutidas: `cid:` vira `data:` (só imagem, com teto).
    let mut inline: HashMap<String, String> = HashMap::new();
    let mut total = 0usize;
    for (index, part) in message.attachments().enumerate() {
        let mime = part
            .content_type()
            .map(|ct| match ct.subtype() {
                Some(sub) => format!("{}/{}", ct.ctype(), sub),
                None => ct.ctype().to_owned(),
            })
            .unwrap_or_else(|| "application/octet-stream".into())
            .to_ascii_lowercase();
        let cid = part.content_id().map(|c| {
            c.trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .to_owned()
        });
        let body = part.decoded();
        let size = body.len();
        if let Some(cid) = cid.filter(|c| !c.is_empty()) {
            if mime.starts_with("image/")
                && !mime.contains("svg")
                && size <= INLINE_IMAGE_MAX
                && total + size <= INLINE_TOTAL_MAX
            {
                use base64::Engine;
                total += size;
                let data = base64::engine::general_purpose::STANDARD.encode(&body);
                inline.insert(
                    cid.to_ascii_lowercase(),
                    format!("data:{mime};base64,{data}"),
                );
                if part.is_inline() && part.attachment_name().is_none() {
                    continue;
                }
            }
        }
        view.attachments.push(Attachment {
            index: index as u32,
            name: part
                .attachment_name()
                .map(|n| crate::clip(n.trim(), 200))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "anexo".to_owned()),
            mime,
            size: size as u64,
            stored: false,
        });
    }
    // Mensagem só com texto: a tela usa o texto puro.
    if let Some(html) = body_html(&message) {
        let (clean, remote) = sanitize_html(&html, inline);
        view.html = Some(clean);
        view.has_remote = remote;
    }
    view
}

/// Cabeçalho do pedido de confirmação de leitura (RFC 8098).
pub const RECEIPT_HEADER: &str = "Disposition-Notification-To";

/// Marca de "confirmação de leitura já respondida" (RFC 3503).
const RECEIPT_DONE: &str = "$MDNSent";

/// Endereço simples (`usuario@dominio`), só ASCII: o que pode ir sem
/// codificação num cabeçalho e no relatório.
fn plain_address(addr: &str) -> bool {
    let Some((local, domain)) = addr.rsplit_once('@') else {
        return false;
    };
    let label = |l: &str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    addr.len() <= 254
        && !local.is_empty()
        && local.len() <= 64
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~.".contains(&b))
        && domain.contains('.')
        && domain.split('.').all(label)
}

/// Endereço de um pedido de confirmação de leitura (valor do
/// `Disposition-Notification-To`): só um endereço, `a@b.c` ou
/// `Nome <a@b.c>`. Lista, grupo ou qualquer outra forma não vale: ninguém é
/// perguntado e nada é enviado.
pub fn receipt_address(value: &str) -> Option<String> {
    let value = value.trim();
    if value.len() > 400 || value.chars().any(|c| c.is_control()) {
        return None;
    }
    let addr = match value.strip_suffix('>') {
        Some(rest) => {
            let (name, addr) = rest.rsplit_once('<')?;
            // Fora das aspas, o nome não tem o que separa endereços.
            let mut quoted = false;
            for c in name.chars() {
                match c {
                    '"' => quoted = !quoted,
                    ',' | ';' | ':' | '<' | '>' if !quoted => return None,
                    _ => {}
                }
            }
            if quoted {
                return None;
            }
            addr
        }
        None => value,
    };
    plain_address(addr).then(|| addr.to_owned())
}

/// Valores de todas as ocorrências de um campo do cabeçalho principal
/// (linhas de continuação juntadas), sem decodificar.
fn header_fields(raw: &[u8], name: &str) -> Vec<String> {
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .or_else(|| raw.windows(2).position(|w| w == b"\n\n"))
        .unwrap_or(raw.len().min(256 * 1024));
    let header = String::from_utf8_lossy(&raw[..end]);
    let mut found: Vec<String> = Vec::new();
    let mut open = false;
    for line in header.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.starts_with([' ', '\t']) {
            if let (true, Some(v)) = (open, found.last_mut()) {
                v.push(' ');
                v.push_str(line.trim());
            }
            continue;
        }
        open = false;
        if let Some((key, value)) = line.split_once(':') {
            if key.trim().eq_ignore_ascii_case(name) {
                found.push(value.trim().to_owned());
                open = true;
            }
        }
    }
    found
}

/// Para onde a mensagem pede a confirmação de leitura (spec 56, R4): um
/// cabeçalho só, com um endereço só. Cabeçalho repetido não vale, e uma
/// confirmação de leitura não pede outra (RFC 8098, §2.1).
pub fn receipt_request(raw: &[u8]) -> Option<String> {
    let mut asked = header_fields(raw, RECEIPT_HEADER);
    if asked.len() != 1 {
        return None;
    }
    let report = header_field(raw, "Content-Type").is_some_and(|ct| {
        let ct = ct.to_ascii_lowercase();
        ct.contains("multipart/report") && ct.contains("disposition-notification")
    });
    if report {
        return None;
    }
    receipt_address(&asked.pop()?)
}

/// Confirmação de leitura pronta para enviar (spec 56).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptReport {
    /// Para quem vai: o endereço pedido pela mensagem.
    pub to: String,
    pub subject: String,
    /// `Message-ID` da mensagem lida, com `<>`.
    pub message_id: Option<String>,
    /// `Content-Type` do relatório (com o separador das partes).
    pub content_type: String,
    /// As partes do relatório, só ASCII com linhas curtas (7bit).
    pub body: String,
}

/// Monta a confirmação de leitura (RFC 8098) da mensagem com este
/// cabeçalho, lida por `reader` (o endereço da conta). `None`: a mensagem
/// não pede confirmação para um endereço válido, ou `reader` não é um
/// endereço simples.
pub fn receipt_report(header: &[u8], reader: &str) -> Option<ReceiptReport> {
    use base64::Engine;
    let reader = reader.trim();
    if !plain_address(reader) {
        return None;
    }
    let to = receipt_request(header)?;
    let message = MessageParser::default().parse(header);
    let subject: String = message
        .as_ref()
        .map(|m| subject_of(m, header))
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let subject = crate::clip(&subject, 200);
    let message_id = message
        .as_ref()
        .and_then(|m| m.message_id())
        .map(|id| id.trim().trim_start_matches('<').trim_end_matches('>'))
        .filter(|id| {
            !id.is_empty()
                && id.len() < 500
                && id
                    .bytes()
                    .all(|b| b.is_ascii_graphic() && b != b'<' && b != b'>')
        })
        .map(|id| format!("<{id}>"));
    let text = format!(
        "{}\r\n\r\n{}\r\n",
        trf(
            "Esta é uma confirmação de leitura da mensagem \"{assunto}\", enviada para {endereco}.",
            &[("assunto", &subject), ("endereco", &reader)],
        ),
        tr("Ela só diz que a mensagem foi aberta na tela de quem a recebeu; não garante que foi lida ou entendida."),
    );
    let boundary = format!("papeo-{}", crate::new_item_id());
    let mut body = String::new();
    body.push_str(&format!(
        "--{boundary}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n"
    ));
    let encoded = base64::engine::general_purpose::STANDARD.encode(text);
    for line in encoded.as_bytes().chunks(76) {
        body.push_str(&String::from_utf8_lossy(line));
        body.push_str("\r\n");
    }
    body.push_str(&format!(
        "--{boundary}\r\nContent-Type: message/disposition-notification\r\n\r\nReporting-UA: Papeo\r\nFinal-Recipient: rfc822;{reader}\r\n"
    ));
    if let Some(id) = &message_id {
        body.push_str(&format!("Original-Message-ID: {id}\r\n"));
    }
    body.push_str(&format!(
        "Disposition: manual-action/MDN-sent-manually; displayed\r\n\r\n--{boundary}--\r\n"
    ));
    Some(ReceiptReport {
        to,
        subject: trf("Lida: {assunto}", &[("assunto", &subject)]),
        message_id,
        content_type: format!(
            "multipart/report; report-type=disposition-notification; boundary=\"{boundary}\""
        ),
        body,
    })
}

/// Rascunho aberto para continuar no editor (spec 18).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DraftView {
    /// Endereço de quem envia (spec 67).
    pub from: String,
    /// O escolhido que já não estava em Meus endereços ao salvar.
    pub chosen_from: Option<String>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub text: String,
    /// HTML do texto (limpo, spec 31), se o rascunho tem parte HTML.
    pub html: Option<String>,
    pub message_id: String,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    /// (nome, tipo, bytes).
    pub attachments: Vec<(String, String, Vec<u8>)>,
    /// O rascunho pede confirmação de leitura (spec 56).
    pub receipt: bool,
    /// O rascunho pede confirmação de entrega (spec 61).
    pub delivery: bool,
    /// Lembrar em tantos dias se ninguém responder (spec 65).
    pub remind_days: Option<u32>,
}

/// Corte do assunto nos resumos das listas.
const SUBJECT_MAX: usize = 300;

/// Cabeçalho do Papeo que guarda, só no rascunho, o prazo do lembrete sem
/// resposta (spec 65), em dias.
pub const REMIND_HEADER: &str = "X-Papeo-Remind";

/// Cabeçalho do Papeo que guarda, só no rascunho, o remetente escolhido que
/// saiu de Meus endereços (spec 67, R4): sem ele o editor voltaria com o
/// principal, e o e-mail sairia por outro endereço sem a pessoa saber.
pub const FROM_HEADER: &str = "X-Papeo-From";

/// Endereço que cabe em `FROM_HEADER`.
pub fn from_header(email: &str) -> bool {
    email.contains('@') && email.len() <= 254 && email.chars().all(|c| c.is_ascii_graphic())
}

/// Prazo aceito para o lembrete sem resposta, em dias (spec 65).
pub fn remind_days(days: Option<u32>) -> Option<u32> {
    days.filter(|d| (1..=60).contains(d))
}

/// Cabeçalho do Papeo que guarda, só no rascunho, o pedido de confirmação
/// de entrega (spec 61): o pedido em si vai no envelope, não na mensagem.
pub const DELIVERY_HEADER: &str = "X-Papeo-Delivery";

/// Cabeçalhos do Papeo com endereços ainda incompletos de um rascunho
/// (valor: base64 das linhas, para não depender de codificação de
/// cabeçalho).
pub const UNPARSED_TO: &str = "X-Papeo-Unparsed-To";
pub const UNPARSED_CC: &str = "X-Papeo-Unparsed-Cc";
pub const UNPARSED_BCC: &str = "X-Papeo-Unparsed-Bcc";

pub fn encode_unparsed(list: &[String]) -> String {
    use base64::Engine;
    let text: String = list
        .iter()
        .map(|a| a.replace(['\r', '\n'], " "))
        .collect::<Vec<_>>()
        .join("\n");
    let encoded = base64::engine::general_purpose::STANDARD.encode(text);
    // Pedaços de 76 com espaço entre eles: a linha pode ser dobrada dentro
    // do limite de 998 caracteres do cabeçalho.
    encoded
        .as_bytes()
        .chunks(76)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lê um cabeçalho do Papeo do bloco de cabeçalhos bruto (com dobras).
fn unparsed(raw: &[u8], name: &str) -> Vec<String> {
    use base64::Engine;
    let text = String::from_utf8_lossy(raw);
    let head = text.split("\r\n\r\n").next().unwrap_or("");
    let head = head.split("\n\n").next().unwrap_or("");
    let mut value: Option<String> = None;
    for line in head.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(v) = value.as_mut() {
            if line.starts_with([' ', '\t']) {
                v.push_str(line.trim());
                continue;
            }
            break;
        }
        if let Some((key, rest)) = line.split_once(':') {
            if key.trim().eq_ignore_ascii_case(name) {
                value = Some(rest.trim().to_owned());
            }
        }
    }
    let Some(bytes) = value.and_then(|v| {
        let compact: String = v.split_whitespace().collect();
        base64::engine::general_purpose::STANDARD
            .decode(compact)
            .ok()
    }) else {
        return Vec::new();
    };
    String::from_utf8_lossy(&bytes)
        .split('\n')
        .map(|a| crate::clip(a.trim(), 300))
        .filter(|a| !a.is_empty())
        .take(100)
        .collect()
}

/// Teto da soma dos anexos de um rascunho aberto (igual ao do envio).
pub const DRAFT_ATTACHMENTS_MAX: usize = 25 * 1024 * 1024;

/// Endereço como o editor escreve: `Nome <email>` (nome entre aspas se
/// tiver caracteres especiais).
fn editable(a: &Addr) -> String {
    if a.name.is_empty() {
        return a.email.clone();
    }
    let name = if a.name.contains([',', ';', '<', '>', '@', '"']) {
        format!("\"{}\"", a.name.replace(['"', '\\'], ""))
    } else {
        a.name.clone()
    };
    if a.email.is_empty() {
        name
    } else {
        format!("{name} <{}>", a.email)
    }
}

/// Lê um rascunho inteiro para o editor. `None` se os anexos passam do teto.
pub fn draft_view(raw: &[u8]) -> Option<DraftView> {
    let Some(message) = MessageParser::default().parse(raw) else {
        return Some(DraftView {
            text: String::from_utf8_lossy(raw).into_owned(),
            ..Default::default()
        });
    };
    let list = |l: Option<&AddressList<'_>>| addresses(l).iter().map(editable).collect();
    let ids = |v: Option<Vec<String>>| -> Vec<String> {
        v.unwrap_or_default()
            .into_iter()
            .map(|r| r.trim().to_owned())
            .filter(|r| !r.is_empty() && r.len() < 1000)
            .take(50)
            .collect()
    };
    // Imagens do texto (spec 64, R5): voltam ao lugar como `data:` e não
    // aparecem de novo nos anexos.
    let cid_of = |part: &mail_parser::MessagePart<'_>| {
        part.content_id()
            .map(|c| {
                c.trim()
                    .trim_start_matches('<')
                    .trim_end_matches('>')
                    .to_ascii_lowercase()
            })
            .filter(|c| !c.is_empty())
    };
    let mut inline = HashMap::new();
    let mut inline_total = 0usize;
    for part in message.attachments() {
        let (Some(cid), Some(ct)) = (cid_of(&part), part.content_type()) else {
            continue;
        };
        let body = part.decoded();
        inline_total += body.len();
        if ct.ctype().eq_ignore_ascii_case("image") && inline_total <= DRAFT_ATTACHMENTS_MAX {
            use base64::Engine;
            let data = base64::engine::general_purpose::STANDARD.encode(&body);
            let kind = ct.subtype().unwrap_or_default().to_ascii_lowercase();
            inline.insert(cid, format!("data:image/{kind};base64,{data}"));
        }
    }
    let (html, used) = body_html(&message)
        .map(|h| crate::signature::sanitize_body_html_with(&h, inline))
        .unwrap_or_default();
    let mut view = DraftView {
        from: addresses(message.from().as_ref())
            .into_iter()
            .next()
            .map(|a| a.email)
            .unwrap_or_default(),
        chosen_from: header_field(raw, FROM_HEADER)
            .map(|v| v.trim().to_owned())
            .filter(|v| from_header(v)),
        to: list(message.to().as_ref()),
        cc: list(message.cc().as_ref()),
        bcc: list(message.bcc().as_ref()),
        subject: crate::clip(&subject_of(&message, raw), 1000),
        text: body_text(&message).unwrap_or_default(),
        message_id: message.message_id().unwrap_or("").trim().to_owned(),
        in_reply_to: ids(message
            .in_reply_to()
            .map(|l| l.iter().map(|r| r.to_string()).collect()))
        .into_iter()
        .next(),
        references: ids(message
            .references()
            .map(|l| l.iter().map(|r| r.to_string()).collect())),
        html: Some(html).filter(|h| !h.trim().is_empty()),
        attachments: Vec::new(),
        receipt: header_field(raw, RECEIPT_HEADER).is_some(),
        delivery: header_field(raw, DELIVERY_HEADER).is_some(),
        remind_days: remind_days(
            header_field(raw, REMIND_HEADER).and_then(|v| v.trim().parse().ok()),
        ),
    };
    view.to.extend(unparsed(raw, UNPARSED_TO));
    view.cc.extend(unparsed(raw, UNPARSED_CC));
    view.bcc.extend(unparsed(raw, UNPARSED_BCC));
    let mut total = 0usize;
    for part in message.attachments() {
        let mime = part
            .content_type()
            .map(|ct| match ct.subtype() {
                Some(sub) => format!("{}/{}", ct.ctype(), sub),
                None => ct.ctype().to_owned(),
            })
            .unwrap_or_else(|| "application/octet-stream".into())
            .to_ascii_lowercase();
        let body = part.decoded().into_owned();
        total += body.len();
        if total > DRAFT_ATTACHMENTS_MAX {
            return None;
        }
        if cid_of(&part).is_some_and(|c| used.contains(&c)) {
            continue;
        }
        let name = part
            .attachment_name()
            .map(|n| crate::clip(n.trim(), 200))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "anexo".to_owned());
        view.attachments.push((name, mime, body));
    }
    Some(view)
}

/// Bytes e nome do anexo `index` (posição em [`MessageView::attachments`]).
pub fn attachment(raw: &[u8], index: u32) -> Option<(String, Vec<u8>)> {
    let message = MessageParser::default().parse(raw)?;
    let part = message.attachments().nth(index as usize)?;
    let name = part
        .attachment_name()
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "anexo".to_owned());
    Some((name, part.decoded().into_owned()))
}

/// Teto do tamanho no servidor de uma mensagem baixada inteira para
/// encaminhar (spec 42, R27).
pub const FORWARD_FETCH_MAX_BYTES: u64 = 100 * 1024 * 1024;

/// Baixar a mensagem inteira para encaminhar só vale até um teto fixo. O
/// corte pelo limite do editor é por anexo (`forward_parts`): a mensagem pode
/// ter um anexo grande que não foi pedido ao lado de um pequeno que foi.
pub fn forward_fetch_fits(message_size: u64) -> bool {
    message_size <= FORWARD_FETCH_MAX_BYTES
}

/// Anexos de uma mensagem encaminhada, no máximo (spec 42, R27).
pub const FORWARD_MAX_PARTS: usize = 64;

/// Por que um anexo da original não foi para o editor (spec 42, R28–R29).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForwardMissing {
    /// Somado aos anteriores, passaria do limite do editor.
    TooBig,
    /// Não está na mensagem.
    NotFound,
    /// Sem cópia guardada e o servidor falhou: o erro dele.
    Failed(String),
}

/// Um anexo do encaminhamento: o índice e o nome com o conteúdo, ou por que
/// não veio.
pub type ForwardPart = (u32, Result<(String, Vec<u8>), ForwardMissing>);

/// Monta os anexos para encaminhar (spec 42, R27–R29): cada índice pedido
/// (sem repetir, na ordem, até `FORWARD_MAX_PARTS`) vem da cópia guardada
/// (`stored`, já conferida) ou, para os que faltam, de uma única busca no
/// servidor (`fetch`, alinhada aos índices que recebe). Falha do servidor
/// marca só os que faltavam; os guardados seguem. Na ordem pedida, o que
/// somado passaria de `limit` bytes fica de fora (`TooBig`).
pub fn forward_parts(
    indices: &[u32],
    limit: u64,
    mut stored: impl FnMut(u32) -> Option<(String, Vec<u8>)>,
    fetch: impl FnOnce(&[u32]) -> Result<Vec<Option<(String, Vec<u8>)>>, String>,
) -> Vec<ForwardPart> {
    let mut wanted: Vec<u32> = Vec::new();
    for &i in indices {
        if !wanted.contains(&i) && wanted.len() < FORWARD_MAX_PARTS {
            wanted.push(i);
        }
    }
    // Cada índice com o resultado, ainda vazio para os que vão ao servidor.
    type Slot = (u32, Option<Result<(String, Vec<u8>), ForwardMissing>>);
    let mut parts: Vec<Slot> = wanted.iter().map(|&i| (i, stored(i).map(Ok))).collect();
    let missing: Vec<u32> = parts
        .iter()
        .filter(|(_, p)| p.is_none())
        .map(|(i, _)| *i)
        .collect();
    if !missing.is_empty() {
        let fetched = fetch(&missing);
        for (pos, (_, part)) in parts.iter_mut().filter(|(_, p)| p.is_none()).enumerate() {
            *part = Some(match &fetched {
                Ok(files) => files
                    .get(pos)
                    .cloned()
                    .flatten()
                    .ok_or(ForwardMissing::NotFound),
                Err(e) => Err(ForwardMissing::Failed(e.clone())),
            });
        }
    }
    let mut total = 0u64;
    parts
        .into_iter()
        .map(|(i, part)| {
            let part = match part.unwrap_or(Err(ForwardMissing::NotFound)) {
                Ok((name, bytes)) => {
                    let size = bytes.len() as u64;
                    if total + size > limit {
                        Err(ForwardMissing::TooBig)
                    } else {
                        total += size;
                        Ok((name, bytes))
                    }
                }
                Err(e) => Err(e),
            };
            (i, part)
        })
        .collect()
}

/// Atributos de uma tag HTML (`<body bgcolor="#eee" class=x>`), em
/// minúsculas no nome. Lê só até o `>` da tag.
fn tag_attributes(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let b = tag.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i] != b'>' {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        if start == i {
            if i < b.len() && b[i] != b'>' {
                i += 1;
            }
            continue;
        }
        let name = tag[start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let from = i + 1;
                let to = b[from..]
                    .iter()
                    .position(|&c| c == q)
                    .map_or(b.len(), |p| from + p);
                value = tag[from..to].to_owned();
                i = (to + 1).min(b.len());
            } else {
                let from = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                value = tag[from..i].to_owned();
            }
        }
        out.push((name, value));
    }
    out
}

/// `<div>` de abertura com o estilo do `<body>` do e-mail (fundo, cor do
/// texto, `style` e `class`). Os valores passam pela mesma limpeza do resto.
fn body_wrapper(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut style = String::new();
    let mut class = String::new();
    let mut at = 0;
    while let Some(p) = lower[at..].find("<body") {
        let start = at + p + 5;
        at = start;
        // `<bodyx>` não é o body.
        if !lower[start..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_whitespace() || c == '>' || c == '/')
        {
            continue;
        }
        for (name, value) in tag_attributes(&html[start..]) {
            let value = value.trim();
            match name.as_str() {
                "bgcolor" if !value.is_empty() => {
                    style = format!("background-color:{value};{style}");
                }
                "text" if !value.is_empty() => style = format!("color:{value};{style}"),
                "style" => {
                    style.push_str(value);
                    style.push(';');
                }
                "class" => class = value.to_owned(),
                _ => {}
            }
        }
        break;
    }
    // O valor volta como estava no HTML (entidades como `&quot;` seguem
    // valendo); só a aspa que fecharia o atributo vira entidade.
    let escape = |v: &str| v.replace('"', "&quot;");
    let class = class.trim();
    let mut open = if class.is_empty() {
        "<div class=\"papeo-body\"".to_owned()
    } else {
        format!("<div class=\"papeo-body {}\"", escape(class))
    };
    if !style.is_empty() {
        open.push_str(&format!(" style=\"{}\"", escape(&style)));
    }
    open.push('>');
    open
}

/// Limpa o HTML de um e-mail para mostrar num quadro isolado: tira scripts,
/// formulários, eventos e endereços relativos; troca `cid:` pela imagem
/// embutida. Diz se sobrou algo de fora (imagem, fonte ou estilo remoto).
/// Versão das regras de limpeza do HTML: a cópia guardada para ler sem rede
/// (spec 42) com outra versão é tratada como não guardada. Suba ao mudar o
/// que `sanitize_html` deixa passar.
pub const SANITIZER_VERSION: u32 = 1;

pub fn sanitize_html(html: &str, inline: HashMap<String, String>) -> (String, bool) {
    let remote = Arc::new(AtomicBool::new(false));
    let seen_remote = remote.clone();
    let mut builder = ammonia::Builder::default();
    builder
        .rm_clean_content_tags(["style"])
        .add_tags([
            "style", "font", "center", "big", "small", "u", "s", "strike", "tt", "caption", "col",
            "colgroup",
        ])
        .add_clean_content_tags(["title"])
        .add_generic_attributes([
            "style",
            "class",
            "align",
            "valign",
            "bgcolor",
            "color",
            "width",
            "height",
            "border",
            "cellpadding",
            "cellspacing",
            "dir",
            "face",
            "size",
            "id",
            "nowrap",
            "hspace",
            "vspace",
            "lang",
            "title",
            "role",
        ])
        .add_url_schemes(["cid", "data"])
        .url_relative(ammonia::UrlRelative::Deny)
        .link_rel(Some("noopener noreferrer"))
        .attribute_filter(move |element, attribute, value| {
            let lower = value.trim_start().to_ascii_lowercase();
            if attribute == "src" || attribute == "href" {
                if lower.starts_with("cid:") {
                    if element != "img" {
                        return None;
                    }
                    let key = value.trim_start()[4..].trim().to_ascii_lowercase();
                    return inline.get(&key).map(|d| Cow::Owned(d.clone()));
                }
                if lower.starts_with("data:") {
                    let ok = element == "img"
                        && attribute == "src"
                        && lower.starts_with("data:image/")
                        && !lower.starts_with("data:image/svg");
                    return ok.then_some(Cow::Borrowed(value));
                }
                if element != "a"
                    && (lower.starts_with("http:")
                        || lower.starts_with("https:")
                        || lower.starts_with("//"))
                {
                    seen_remote.store(true, Ordering::Relaxed);
                }
            }
            if attribute == "style" && lower.contains("url(") {
                seen_remote.store(true, Ordering::Relaxed);
            }
            Some(Cow::Borrowed(value))
        });
    // O `<body>` some na limpeza: fundo, cor e classe dele passam para uma
    // `div` em volta do conteúdo (spec 38).
    let wrapped = format!("{}{html}</div>", body_wrapper(html));
    let clean = builder.clean(&wrapped).to_string();
    let lower = clean.to_ascii_lowercase();
    // `<style>` passa inteiro: `url(...)` ou `@import` contam como remoto.
    let styled_remote =
        lower.contains("<style") && (lower.contains("url(") || lower.contains("@import"));
    (clean, remote.load(Ordering::Relaxed) || styled_remote)
}

// ---------------------------------------------------------------------------
// Sessão de leitura

/// Pasta aberta (SELECT).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Selected {
    path: String,
    exists: u32,
    validity: Option<u32>,
}

/// Conexão IMAP já autenticada, usada pelo leitor.
pub struct Reader<S: Transport> {
    imap: Imap<S>,
    caps: Vec<String>,
    gmail: bool,
    selected: Option<Selected>,
    folders: Option<Vec<Folder>>,
    /// Pede os cabeçalhos de conversa na lista (spec 40, R14/R16).
    threads: bool,
    /// Próxima pasta do rodízio de `STATUS` (spec 40, R2).
    count_cursor: usize,
}

impl<S: Transport> Reader<S> {
    /// Recebe uma sessão autenticada. `gmail` liga a busca do Gmail.
    pub fn new(mut imap: Imap<S>, gmail: bool) -> ImapResult<Self> {
        imap.allow_large(MESSAGE_MAX);
        let caps = imap.capabilities()?;
        Ok(Self {
            imap,
            caps,
            gmail,
            selected: None,
            folders: None,
            threads: false,
            count_cursor: 0,
        })
    }

    fn has_cap(&self, cap: &str) -> bool {
        self.caps.iter().any(|c| c == cap)
    }

    pub fn noop(&mut self) -> ImapResult<()> {
        self.imap.noop()
    }

    pub fn logout(&mut self) {
        self.imap.logout();
    }

    /// Liga ou desliga os cabeçalhos de conversa na lista (spec 40).
    pub fn set_threads(&mut self, on: bool) {
        self.threads = on;
    }

    /// Pastas da conta (guardadas até `refresh`). Os números de não lidas
    /// já lidos continuam até a próxima rodada (spec 40).
    pub fn folders(&mut self, refresh: bool) -> ImapResult<Vec<Folder>> {
        if refresh || self.folders.is_none() {
            let responses = self
                .imap
                .command(vec![Part::Text("LIST \"\" \"*\"".into())])?;
            let mut fresh = parse_list(&responses);
            if let Some(old) = &self.folders {
                for f in &mut fresh {
                    f.unseen = old.iter().find(|o| o.path == f.path).and_then(|o| o.unseen);
                }
            }
            self.folders = Some(fresh);
        }
        Ok(self.folders.clone().unwrap_or_default())
    }

    /// Não lidas por pasta (spec 40, R2): com `LIST-STATUS`, um comando só
    /// (que também atualiza as pastas); sem ele, `STATUS` de até
    /// `COUNT_BATCH` pastas em rodízio, parando quando `budget` passa. As
    /// que ficaram de fora mantêm o número anterior. Pasta que recusa o
    /// `STATUS` fica sem número (R6).
    pub fn folder_counts(&mut self, budget: std::time::Duration) -> ImapResult<Vec<Folder>> {
        if self.has_cap("LIST-STATUS") {
            let responses = self.imap.command(vec![Part::Text(
                "LIST \"\" \"*\" RETURN (STATUS (UNSEEN))".into(),
            )])?;
            let counts = parse_status(&responses);
            let mut folders = parse_list(&responses);
            for f in &mut folders {
                f.unseen = counts_unseen(f.role)
                    .then(|| counts.get(&f.path).copied())
                    .flatten();
            }
            self.folders = Some(folders.clone());
            return Ok(folders);
        }
        let mut folders = self.folders(false)?;
        let eligible: Vec<usize> = (0..folders.len())
            .filter(|&i| counts_unseen(folders[i].role))
            .collect();
        let n = eligible.len();
        let start = std::time::Instant::now();
        let mut done = 0;
        let mut failure = None;
        while done < COUNT_BATCH.min(n) && start.elapsed() < budget {
            let i = eligible[(self.count_cursor + done) % n];
            let path = folders[i].path.clone();
            let mut parts = vec![Part::Text("STATUS".into())];
            push_string(&mut parts, &path);
            parts.push(Part::Text("(UNSEEN)".into()));
            match self.imap.command(parts) {
                Ok(responses) => folders[i].unseen = parse_status(&responses).get(&path).copied(),
                Err(ImapError::Rejected(_) | ImapError::Protocol(_)) => folders[i].unseen = None,
                Err(e) => {
                    failure = Some(e);
                    break;
                }
            }
            done += 1;
        }
        if n > 0 {
            self.count_cursor = (self.count_cursor + done) % n;
        }
        self.folders = Some(folders.clone());
        match failure {
            Some(e) => Err(e),
            None => Ok(folders),
        }
    }

    /// Caminho da pasta com o papel `role`, se houver.
    pub fn role_path(&mut self, role: Role) -> ImapResult<Option<String>> {
        Ok(self
            .folders(false)?
            .into_iter()
            .find(|f| f.role == Some(role))
            .map(|f| f.path))
    }

    /// Abre a pasta (sempre de novo: o total pode ter mudado).
    fn select(&mut self, path: &str) -> ImapResult<u32> {
        check_path(path)?;
        let mut parts = vec![Part::Text("SELECT".into())];
        push_string(&mut parts, path);
        self.selected = None;
        let responses = self.imap.command(parts)?;
        let exists = responses
            .iter()
            .rev()
            .find_map(|r| {
                let mut words = r.line.split_whitespace();
                let (Some("*"), Some(n), Some(w)) = (words.next(), words.next(), words.next())
                else {
                    return None;
                };
                w.eq_ignore_ascii_case("EXISTS")
                    .then(|| n.parse::<u32>().ok())
                    .flatten()
            })
            .unwrap_or(0);
        let validity = responses.iter().find_map(|r| uid_validity(&r.line));
        self.selected = Some(Selected {
            path: path.to_owned(),
            exists,
            validity,
        });
        Ok(exists)
    }

    /// Garante a pasta aberta sem reabrir à toa.
    fn ensure(&mut self, path: &str) -> ImapResult<()> {
        if self.selected.as_ref().is_some_and(|s| s.path == path) {
            return Ok(());
        }
        self.select(path).map(|_| ())
    }

    /// Página `page` (0 = mais novas) da pasta, ou da busca por `query`.
    pub fn list(&mut self, path: &str, page: u32, query: &str) -> ImapResult<Page> {
        self.list_from(path, page.saturating_mul(PAGE_SIZE), query, Filter::All)
    }

    /// Até `PAGE_SIZE` mensagens depois das `skip` mais novas (rolagem
    /// infinita: `skip` é quantas já estão na tela).
    pub fn list_from(
        &mut self,
        path: &str,
        skip: u32,
        query: &str,
        filter: Filter,
    ) -> ImapResult<Page> {
        self.list_terms(path, skip, query, filter, &SearchTerms::default())
    }

    /// Como `list_from`, com os filtros da pesquisa (spec 66).
    pub fn list_terms(
        &mut self,
        path: &str,
        skip: u32,
        query: &str,
        filter: Filter,
        terms: &SearchTerms,
    ) -> ImapResult<Page> {
        let exists = self.select(path)?;
        let query = query.trim();
        if query.is_empty() && filter == Filter::All && terms.is_empty() {
            if exists == 0 {
                return Ok(self.page(Vec::new(), 0));
            }
            let Some((low, high)) = seq_range(exists, skip) else {
                return Ok(self.page(Vec::new(), exists));
            };
            let mut messages = self.fetch_summaries(&format!("{low}:{high}"), false)?;
            messages.sort_by_key(|m| std::cmp::Reverse(m.uid));
            return Ok(self.page(messages, exists));
        }
        let mut uids = self.search(query, filter, terms)?;
        let total = uids.len() as u32;
        let chunk = uid_window(&mut uids, skip as usize, PAGE_SIZE as usize);
        if chunk.is_empty() {
            return Ok(self.page(Vec::new(), total));
        }
        let set = chunk
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let mut messages = self.fetch_summaries(&set, true)?;
        messages.sort_by_key(|m| std::cmp::Reverse(m.uid));
        Ok(self.page(messages, total))
    }

    /// Busca global (spec 47 R9): até `limit` mensagens mais novas da pasta
    /// que batem com `query` (o mesmo `UID SEARCH` do leitor), sem paginar
    /// e baixando só os resumos delas. Texto vazio: nada.
    pub fn search_top(&mut self, path: &str, query: &str, limit: usize) -> ImapResult<Page> {
        self.search_top_while(path, query, limit, || true)
    }

    /// Libera a conexão no limite de um comando IMAP. Nunca deixa uma
    /// resposta pela metade para a próxima operação do leitor.
    pub fn search_top_while(
        &mut self,
        path: &str,
        query: &str,
        limit: usize,
        mut current: impl FnMut() -> bool,
    ) -> ImapResult<Page> {
        let query = query.trim();
        if query.is_empty() || limit == 0 || !current() {
            return Ok(Page::default());
        }
        self.select(path)?;
        if !current() {
            return Ok(Page::default());
        }
        let mut uids = self.search(query, Filter::All, &SearchTerms::default())?;
        if !current() {
            return Ok(Page::default());
        }
        let total = uids.len() as u32;
        let uids = uid_window(&mut uids, 0, limit);
        if uids.is_empty() {
            return Ok(self.page(Vec::new(), total));
        }
        let set = uids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let mut messages = self.fetch_summaries(&set, true)?;
        messages.sort_by_key(|m| std::cmp::Reverse(m.uid));
        Ok(self.page(messages, total))
    }

    /// Quantas mensagens da pasta batem com a pesquisa (spec 66, R3). Pasta
    /// vazia não gasta uma busca.
    pub fn count_terms(
        &mut self,
        path: &str,
        query: &str,
        filter: Filter,
        terms: &SearchTerms,
    ) -> ImapResult<u32> {
        if self.select(path)? == 0 {
            return Ok(0);
        }
        Ok(self.search(query.trim(), filter, terms)?.len() as u32)
    }

    /// Página com a UIDVALIDITY da pasta aberta.
    fn page(&self, messages: Vec<Summary>, total: u32) -> Page {
        Page {
            messages,
            total,
            validity: self.selected.as_ref().and_then(|s| s.validity),
        }
    }

    /// Confere, antes de uma ação por UID vinda de uma lista, que a pasta
    /// ainda é a daquela lista (`expected`: a UIDVALIDITY que a lista ou a
    /// mensagem trouxe). Mudou, ou a lista não tinha geração e o servidor
    /// informa uma (lista guardada antes deste campo): `Stale`, e nada é
    /// feito. Servidor que não informa UIDVALIDITY: não há o que conferir.
    /// `fresh`: abre a pasta de novo (ações que mudam algo), em vez de
    /// confiar na seleção desta conexão.
    pub fn check_validity(
        &mut self,
        path: &str,
        expected: Option<u32>,
        fresh: bool,
    ) -> ImapResult<()> {
        if fresh {
            self.select(path)?;
        } else {
            self.ensure(path)?;
        }
        let now = self.selected.as_ref().and_then(|s| s.validity);
        if generation_matches(expected, now) {
            Ok(())
        } else {
            Err(ImapError::Stale)
        }
    }

    fn fetch_summaries(&mut self, set: &str, by_uid: bool) -> ImapResult<Vec<Summary>> {
        let command = if by_uid { "UID FETCH" } else { "FETCH" };
        // Conversas (spec 40, R16): mais cabeçalhos no mesmo FETCH, só com a
        // opção ligada.
        let (gm, extra) = match (self.threads, self.gmail && self.has_cap("X-GM-EXT-1")) {
            (false, _) => ("", ""),
            (true, gmail) => (if gmail { " X-GM-THRID" } else { "" },
                " MESSAGE-ID IN-REPLY-TO REFERENCES AUTO-SUBMITTED X-AUTOREPLY X-AUTORESPOND PRECEDENCE"),
        };
        let responses = self.imap.command(vec![Part::Text(format!(
            "{command} {set} (UID FLAGS INTERNALDATE RFC822.SIZE{gm} BODY.PEEK[HEADER.FIELDS (FROM TO CC SUBJECT DATE CONTENT-TYPE CONTENT-TRANSFER-ENCODING{extra})] BODY.PEEK[TEXT]<0.2048>)"
        ))])?;
        let mut out: Vec<Summary> = responses
            .iter()
            .filter_map(|r| {
                let toks = tokens(r);
                let items = fetch_items(&toks)?;
                let mut row = summary(&items)?;
                if self.threads {
                    row.automated = items.get("BODY[HEADER").map(|h| automated(h.bytes()));
                }
                Some(row)
            })
            .collect();
        out.sort_by_key(|s| s.uid);
        out.dedup_by_key(|s| s.uid);
        Ok(out)
    }

    /// UIDs que batem com `query` e o filtro na pasta aberta.
    fn search(&mut self, query: &str, filter: Filter, terms: &SearchTerms) -> ImapResult<Vec<u32>> {
        let query = crate::clip(query, QUERY_MAX);
        let gmail = self.gmail && self.has_cap("X-GM-EXT-1");
        // Gmail: a busca do próprio Gmail entende "tem anexo".
        let raw = match (gmail, filter, query.is_empty()) {
            (true, Filter::Attachments, true) => "has:attachment".to_owned(),
            (true, Filter::Attachments, false) => format!("has:attachment {query}"),
            _ => query.to_string(),
        };
        let utf8 = !raw.is_ascii() || !terms.is_ascii();
        let mut parts = vec![Part::Text(
            if utf8 {
                "UID SEARCH CHARSET UTF-8"
            } else {
                "UID SEARCH"
            }
            .into(),
        )];
        match filter {
            Filter::All => {}
            Filter::Unread => parts.push(Part::Text("UNSEEN".into())),
            Filter::Flagged => parts.push(Part::Text("FLAGGED".into())),
            // Sem o Gmail: e-mail com anexo quase sempre é multipart/mixed.
            Filter::Attachments if !gmail => {
                parts.push(Part::Text("HEADER Content-Type \"multipart/mixed\"".into()))
            }
            Filter::Attachments => {}
        }
        terms.push(&mut parts);
        if !raw.is_empty() {
            parts.push(Part::Text(if gmail { "X-GM-RAW" } else { "TEXT" }.into()));
            push_string(&mut parts, &raw);
        } else if filter == Filter::All && terms.is_empty() {
            parts.push(Part::Text("ALL".into()));
        }
        self.search_criteria(parts)
    }

    /// Roda um `UID SEARCH` pronto e lê os UIDs.
    fn search_criteria(&mut self, parts: Vec<Part>) -> ImapResult<Vec<u32>> {
        let responses = self.imap.command(parts)?;
        let mut uids: Vec<u32> = responses
            .iter()
            .filter_map(|r| {
                let toks = tokens(r);
                untagged(&toks, "SEARCH")
                    .map(|rest| rest.iter().filter_map(Tok::number).collect::<Vec<_>>())
            })
            .flatten()
            .collect();
        uids.sort_unstable();
        uids.dedup();
        Ok(uids)
    }

    /// Abre a mensagem para ler. Grande (`size_hint` acima de
    /// `PARTIAL_FROM`, ou desconhecido e grande no servidor) e com partes:
    /// baixa só o texto e as imagens do corpo (spec 28).
    pub fn open_message(
        &mut self,
        path: &str,
        uid: u32,
        mark_seen: bool,
        size_hint: Option<u32>,
    ) -> ImapResult<Opened> {
        if size_hint.is_none_or(|s| s > PARTIAL_FROM) {
            if let Some(opened) = self.open_partial(path, uid, mark_seen)? {
                return Ok(opened);
            }
        }
        let (raw, seen, flagged, receipt_done) = self.fetch_raw(path, uid, mark_seen)?;
        let mut view = message_view(uid, &raw);
        view.seen = seen || mark_seen;
        view.flagged = flagged;
        if receipt_done {
            view.receipt_to = None;
        }
        Ok(Opened {
            view,
            raw: Some(raw),
        })
    }

    /// `None`: pequena ou de uma parte só (abre inteira).
    fn open_partial(
        &mut self,
        path: &str,
        uid: u32,
        mark_seen: bool,
    ) -> ImapResult<Option<Opened>> {
        use crate::mail_parts::{assemble, decoded_size, leaves, parse, wanted, Node};
        self.ensure(path)?;
        let responses = self.imap.command(vec![Part::Text(format!(
            "UID FETCH {uid} (UID RFC822.SIZE BODYSTRUCTURE)"
        ))])?;
        let mut size = 0;
        let mut root = None;
        for r in &responses {
            let toks = tokens(r);
            let Some(items) = fetch_items(&toks) else {
                continue;
            };
            if items.get("UID").and_then(|t| t.number()) != Some(uid) {
                continue;
            }
            size = items
                .get("RFC822.SIZE")
                .and_then(|t| t.number())
                .unwrap_or(0);
            root = items.get("BODYSTRUCTURE").and_then(|t| parse(t));
        }
        let root = match root {
            Some(root @ Node::Multi { .. }) if size > PARTIAL_FROM => root,
            _ => return Ok(None),
        };
        let all = leaves(&root);
        let mut images = 0usize;
        let fetch: Vec<&str> = all
            .iter()
            .filter(|l| wanted(l, INLINE_IMAGE_MAX as u32))
            .filter(|l| {
                if !l.mime.starts_with("image/") {
                    return true;
                }
                images += l.size as usize;
                images <= INLINE_TOTAL_MAX
            })
            .map(|l| l.part.as_str())
            .collect();
        let header = if mark_seen {
            "BODY[HEADER]"
        } else {
            "BODY.PEEK[HEADER]"
        };
        let mut items = format!("UID FLAGS {header}");
        for l in &all {
            items.push_str(&format!(" BODY.PEEK[{}.MIME]", l.part));
        }
        for p in &fetch {
            items.push_str(&format!(" BODY.PEEK[{p}]"));
        }
        let responses = self
            .imap
            .command(vec![Part::Text(format!("UID FETCH {uid} ({items})"))])?;
        let mut got: HashMap<String, Vec<u8>> = HashMap::new();
        let mut flags: Option<Tok> = None;
        for r in &responses {
            let toks = tokens(r);
            let Some(map) = fetch_items(&toks) else {
                continue;
            };
            if map.get("UID").and_then(|t| t.number()) != Some(uid) {
                continue;
            }
            for (key, value) in map {
                if key == "FLAGS" {
                    flags = Some(value.clone());
                } else if key.starts_with("BODY[") {
                    got.insert(key, value.bytes().to_vec());
                }
            }
        }
        let Some(head) = got.get("BODY[HEADER").cloned() else {
            return Err(ImapError::Rejected(tr("mensagem não encontrada").into()));
        };
        // Pedaço pedido que não veio (ou veio vazio): abre inteira, em vez
        // de mostrar um e-mail em branco.
        let missing = all.iter().any(|l| {
            l.size > 0
                && fetch.contains(&l.part.as_str())
                && got
                    .get(&format!("BODY[{}]", l.part))
                    .is_none_or(|b| b.is_empty())
        });
        if missing {
            return Ok(None);
        }
        let mime = |p: &str| got.get(&format!("BODY[{p}.MIME]")).cloned();
        let body = |p: &str| {
            fetch
                .contains(&p)
                .then(|| got.get(&format!("BODY[{p}]")).cloned())
                .flatten()
        };
        let raw = assemble(&head, &root, &mime, &body);
        let mut view = message_view(uid, &raw);
        // Anexos que vieram vazios: o tamanho pela estrutura.
        let mut empty = all
            .iter()
            .filter(|l| !fetch.contains(&l.part.as_str()))
            .map(|l| decoded_size(l.size));
        for a in view.attachments.iter_mut().filter(|a| a.size == 0) {
            if let Some(size) = empty.next() {
                a.size = size;
            }
        }
        let flags = flags.as_ref();
        view.seen = has_flag(flags.as_ref(), "\\Seen") || mark_seen;
        view.flagged = has_flag(flags.as_ref(), "\\Flagged");
        if has_flag(flags.as_ref(), RECEIPT_DONE) {
            view.receipt_to = None;
        }
        Ok(Some(Opened { view, raw: None }))
    }

    /// Tamanho da mensagem no servidor (`RFC822.SIZE`), sem baixar nada.
    pub fn message_size(&mut self, path: &str, uid: u32) -> ImapResult<u64> {
        self.ensure(path)?;
        let responses = self.imap.command(vec![Part::Text(format!(
            "UID FETCH {uid} (UID RFC822.SIZE)"
        ))])?;
        for r in &responses {
            let toks = tokens(r);
            let Some(items) = fetch_items(&toks) else {
                continue;
            };
            if items.get("UID").and_then(|t| t.number()) != Some(uid) {
                continue;
            }
            if let Some(size) = items.get("RFC822.SIZE").and_then(|t| t.number()) {
                return Ok(u64::from(size));
            }
        }
        Err(ImapError::Rejected(tr("mensagem não encontrada").into()))
    }

    /// E-mail inteiro (sem marcar como lido) e as marcações dele: lida,
    /// com estrela e confirmação de leitura já respondida (`$MDNSent`).
    /// Com `mark_seen`, o próprio servidor marca como lida (sem outro
    /// comando: uma ida e volta a menos).
    pub fn fetch_raw(
        &mut self,
        path: &str,
        uid: u32,
        mark_seen: bool,
    ) -> ImapResult<(Vec<u8>, bool, bool, bool)> {
        self.ensure(path)?;
        let body = if mark_seen { "BODY[]" } else { "BODY.PEEK[]" };
        let responses = self.imap.command(vec![Part::Text(format!(
            "UID FETCH {uid} (UID FLAGS {body})"
        ))])?;
        for r in &responses {
            let toks = tokens(r);
            let Some(items) = fetch_items(&toks) else {
                continue;
            };
            if items.get("UID").and_then(|t| t.number()) != Some(uid) {
                continue;
            }
            let Some(body) = items.get("BODY[]") else {
                continue;
            };
            let flags = items.get("FLAGS");
            return Ok((
                body.bytes().to_vec(),
                has_flag(flags, "\\Seen"),
                has_flag(flags, "\\Flagged"),
                has_flag(flags, RECEIPT_DONE),
            ));
        }
        Err(ImapError::Rejected(tr("mensagem não encontrada").into()))
    }

    /// Cabeçalho da mensagem (sem marcar como lida) e se a confirmação de
    /// leitura dela já foi respondida (`$MDNSent`), como o servidor diz
    /// agora (spec 56).
    pub fn receipt_header(&mut self, path: &str, uid: u32) -> ImapResult<(Vec<u8>, bool)> {
        self.ensure(path)?;
        let responses = self.imap.command(vec![Part::Text(format!(
            "UID FETCH {uid} (UID FLAGS BODY.PEEK[HEADER])"
        ))])?;
        for r in &responses {
            let toks = tokens(r);
            let Some(items) = fetch_items(&toks) else {
                continue;
            };
            if items.get("UID").and_then(|t| t.number()) != Some(uid) {
                continue;
            }
            let Some(header) = items.get("BODY[HEADER") else {
                continue;
            };
            return Ok((
                header.bytes().to_vec(),
                has_flag(items.get("FLAGS"), RECEIPT_DONE),
            ));
        }
        Err(ImapError::Rejected(tr("mensagem não encontrada").into()))
    }

    /// Marca a confirmação de leitura como respondida (`$MDNSent`). O
    /// servidor que não guarda palavras-chave recusa: quem chama decide o
    /// que fazer com o erro.
    pub fn mark_receipt(&mut self, path: &str, uid: u32) -> ImapResult<()> {
        self.ensure(path)?;
        self.imap.command(vec![Part::Text(format!(
            "UID STORE {uid} +FLAGS.SILENT ({RECEIPT_DONE})"
        ))])?;
        Ok(())
    }

    /// Liga ou desliga marcações (`\Seen`, `\Flagged`, `\Answered`).
    pub fn set_flags(
        &mut self,
        path: &str,
        uids: &[u32],
        flags: &[&str],
        on: bool,
    ) -> ImapResult<()> {
        if uids.is_empty() || flags.is_empty() {
            return Ok(());
        }
        for flag in flags {
            if !matches!(*flag, "\\Seen" | "\\Flagged" | "\\Answered" | "\\Deleted") {
                return Err(ImapError::Protocol(trf(
                    "marcação inválida: {marca}",
                    &[("marca", &clip(flag))],
                )));
            }
        }
        self.ensure(path)?;
        let sign = if on { '+' } else { '-' };
        self.imap.command(vec![Part::Text(format!(
            "UID STORE {} {sign}FLAGS.SILENT ({})",
            uid_set(uids),
            flags.join(" ")
        ))])?;
        Ok(())
    }

    /// Move mensagens para outra pasta.
    /// Move e devolve os UIDs novos no destino (na ordem de `uids`), quando
    /// o servidor informa (UIDPLUS); senão, vazio.
    pub fn move_to(&mut self, path: &str, uids: &[u32], target: &str) -> ImapResult<Vec<u32>> {
        self.moved(path, uids, target).map(|m| m.uids)
    }

    /// Como `move_to`, com a geração do destino.
    pub fn moved(&mut self, path: &str, uids: &[u32], target: &str) -> ImapResult<Moved> {
        if uids.is_empty() || path == target {
            return Ok(Moved::default());
        }
        let (moved, copied) = self.transfer(path, uids, target)?;
        if copied {
            self.expunge(&uid_set(uids))?;
        }
        Ok(moved)
    }

    /// Move; sem `MOVE` no servidor, só copia (`true`: falta apagar daqui).
    fn transfer(&mut self, path: &str, uids: &[u32], target: &str) -> ImapResult<(Moved, bool)> {
        check_path(target)?;
        self.ensure(path)?;
        let set = uid_set(uids);
        let verb = if self.has_cap("MOVE") { "MOVE" } else { "COPY" };
        let mut parts = vec![Part::Text(format!("UID {verb} {set}"))];
        push_string(&mut parts, target);
        let responses = self.imap.command(parts)?;
        let mut lines: Vec<&str> = responses.iter().map(|r| r.line.as_str()).collect();
        let done = self.imap.last_ok.clone();
        lines.push(&done);
        let (validity, pairs) = copied(&lines);
        let moved = Moved {
            uids: uids
                .iter()
                .filter_map(|u| pairs.iter().find(|(from, _)| from == u).map(|(_, to)| *to))
                .collect(),
            validity,
        };
        Ok((moved, verb == "COPY"))
    }

    /// Maior UID da pasta (0: vazia) e a geração dela: de onde as regras
    /// começam numa conta nova (spec 71, R3).
    pub fn newest(&mut self, path: &str) -> ImapResult<(u32, Option<u32>)> {
        let exists = self.select(path)?;
        let validity = self.selected.as_ref().and_then(|s| s.validity);
        if exists == 0 {
            return Ok((0, validity));
        }
        let responses = self
            .imap
            .command(vec![Part::Text(format!("FETCH {exists} (UID)"))])?;
        let top = responses
            .iter()
            .filter_map(|r| fetch_items(&tokens(r))?.get("UID")?.number())
            .max();
        top.map(|uid| (uid, validity)).ok_or_else(|| {
            ImapError::Protocol(tr("O servidor não informou a última mensagem.").into())
        })
    }

    /// Aplica as regras às mensagens com UID maior que `after` (spec 71),
    /// até `RULES_BATCH` por vez, das mais antigas para as novas. `done`:
    /// marcas das que uma regra já tratou (não são tratadas de novo). `run`
    /// recebe o que foi feito também quando a rodada cai no meio.
    pub fn rules_after(
        &mut self,
        path: &str,
        validity: Option<u32>,
        after: u32,
        rules: &[MailRule],
        done: &[String],
        run: &mut RuleRun,
    ) -> ImapResult<()> {
        self.check_validity(path, validity, true)?;
        // `n:*` devolve a última mesmo quando ela é menor que `n`.
        let mut uids = self.search_criteria(vec![Part::Text(format!(
            "UID SEARCH UID {}:*",
            after.saturating_add(1)
        ))])?;
        uids.retain(|u| *u > after);
        let more = uids.len() > RULES_BATCH;
        uids.truncate(RULES_BATCH);
        if !uids.is_empty() {
            let mut rows = self.identified(&uids)?;
            rows.retain(|m| !done.contains(&crate::mail_rules::mark(m)));
            self.run_rules(path, rules, rows, run)?;
        }
        run.last = uids.last().copied().unwrap_or(after);
        run.more = more;
        Ok(())
    }

    /// "Aplicar agora" (spec 71, R3): as mensagens da pasta que podem bater
    /// com as regras, e a geração dela. `rules_on` confirma e age.
    pub fn rules_find(
        &mut self,
        path: &str,
        rules: &[MailRule],
    ) -> ImapResult<(Vec<u32>, Option<u32>)> {
        let mut found: Vec<u32> = Vec::new();
        let exists = self.select(path)?;
        let validity = self.selected.as_ref().and_then(|s| s.validity);
        if exists == 0 {
            return Ok((found, validity));
        }
        for rule in rules.iter().filter(|r| r.enabled) {
            let terms = rule.terms();
            found.extend(match self.search("", Filter::All, &terms) {
                // Servidor que não busca com acento: a peneira fica só com o
                // resto, e quem confirma é `matches`.
                Err(ImapError::Rejected(_)) if !terms.is_ascii() => {
                    self.search("", Filter::All, &terms.ascii_only())?
                }
                other => other?,
            });
        }
        found.sort_unstable();
        found.dedup();
        Ok((found, validity))
    }

    /// Aplica as regras a estas mensagens (até `RULES_BATCH` por chamada).
    pub fn rules_on(
        &mut self,
        path: &str,
        validity: Option<u32>,
        uids: &[u32],
        rules: &[MailRule],
        run: &mut RuleRun,
    ) -> ImapResult<()> {
        self.check_validity(path, validity, true)?;
        let rows = self.identified(uids)?;
        self.run_rules(path, rules, rows, run)
    }

    /// Resumos com o `Message-ID` (a marca das regras depende dele).
    fn identified(&mut self, uids: &[u32]) -> ImapResult<Vec<Summary>> {
        let before = std::mem::replace(&mut self.threads, true);
        let rows = self.fetch_summaries(&uid_set(uids), true);
        self.threads = before;
        rows
    }

    /// A primeira regra que bate com a mensagem é a que vale. Pasta de
    /// destino recusada: a mensagem fica, e a pasta entra em `failed`.
    fn run_rules(
        &mut self,
        path: &str,
        rules: &[MailRule],
        rows: Vec<Summary>,
        run: &mut RuleRun,
    ) -> ImapResult<()> {
        run.validity = self.selected.as_ref().and_then(|s| s.validity);
        let active: Vec<&MailRule> = rules.iter().filter(|r| r.enabled).collect();
        let mut groups: Vec<Vec<&Summary>> = vec![Vec::new(); active.len()];
        for m in &rows {
            if let Some(i) = active.iter().position(|r| r.matches(m)) {
                groups[i].push(m);
            }
        }
        for (rule, group) in active.iter().zip(groups) {
            let pick = |keep: &dyn Fn(&Summary) -> bool| -> Vec<u32> {
                group.iter().filter(|m| keep(m)).map(|m| m.uid).collect()
            };
            let uids = pick(&|_| true);
            if uids.is_empty() {
                continue;
            }
            let moves = !rule.folder.is_empty() && rule.folder != path;
            // Conferida antes de marcar: sem destino, nada muda na mensagem.
            // A Lixeira não é destino: regra nenhuma exclui.
            if moves {
                let ok = |list: Vec<Folder>| {
                    list.iter()
                        .any(|f| f.path == rule.folder && f.role != Some(Role::Trash))
                };
                if !ok(self.folders(false)?) && !ok(self.folders(true)?) {
                    run.fail(&rule.folder);
                    continue;
                }
            }
            run.acted = true;
            let mut marked: Vec<(&str, Vec<u32>)> = Vec::new();
            let mut refused = None;
            // Já há uma cópia no destino: repetir duplicaria a mensagem.
            let mut copied = false;
            for (on, flag, open) in [
                (rule.seen, "\\Seen", pick(&|m| !m.seen)),
                (rule.flagged, "\\Flagged", pick(&|m| !m.flagged)),
            ] {
                if on && !open.is_empty() && refused.is_none() {
                    match self.set_flags(path, &open, &[flag], true) {
                        Err(ImapError::Rejected(text)) => {
                            run.unmarked = true;
                            refused = Some(text);
                        }
                        other => {
                            other?;
                            marked.push((flag, open));
                        }
                    }
                }
            }
            if moves && refused.is_none() {
                let result = match self.transfer(path, &uids, &rule.folder) {
                    Ok((_, true)) => {
                        copied = true;
                        // Já conta como tratada, mesmo se a conexão cair.
                        run.done
                            .extend(group.iter().map(|m| crate::mail_rules::mark(m)));
                        self.expunge(&uid_set(&uids))
                    }
                    other => other.map(|_| ()),
                };
                match result {
                    Err(ImapError::Rejected(text)) => {
                        run.fail(&rule.folder);
                        refused = Some(text);
                    }
                    other => {
                        other?;
                        run.moved += uids.len() as u32;
                        run.gone.extend(&uids);
                    }
                }
            }
            if let Some(text) = refused {
                // Ficou na Caixa de Entrada: não pode ficar como lida.
                for (flag, open) in marked {
                    match self.set_flags(path, &open, &[flag], false) {
                        Err(ImapError::Rejected(_)) => {}
                        other => other?,
                    }
                }
                run.refused |= !copied && !lasting(&text);
                continue;
            }
            run.marked += marked
                .iter()
                .map(|(_, open)| open.len() as u32)
                .sum::<u32>();
            if !copied {
                run.done
                    .extend(group.iter().map(|m| crate::mail_rules::mark(m)));
            }
        }
        Ok(())
    }

    /// Marca todas as mensagens da pasta como lidas (um comando só).
    pub fn mark_all_seen(&mut self, path: &str) -> ImapResult<()> {
        if self.select(path)? == 0 {
            return Ok(());
        }
        self.imap
            .command(vec![Part::Text("STORE 1:* +FLAGS.SILENT (\\Seen)".into())])?;
        Ok(())
    }

    /// Apaga de vez (marca `\Deleted` e expurga).
    fn expunge(&mut self, set: &str) -> ImapResult<()> {
        self.imap.command(vec![Part::Text(format!(
            "UID STORE {set} +FLAGS.SILENT (\\Deleted)"
        ))])?;
        if self.has_cap("UIDPLUS") {
            self.imap
                .command(vec![Part::Text(format!("UID EXPUNGE {set}"))])?;
            return Ok(());
        }
        // Sem UIDPLUS, EXPUNGE apaga tudo o que estiver marcado na pasta:
        // só expurga se não houver outras marcadas (por outro programa).
        // Senão, ficam marcadas (e fora da lista) até outro expurgo.
        let mine: Vec<u32> = set.split(',').filter_map(|u| u.parse().ok()).collect();
        let marked = self.search_criteria(vec![Part::Text("UID SEARCH DELETED".into())])?;
        if marked.iter().all(|u| mine.contains(u)) {
            self.imap.command(vec![Part::Text("EXPUNGE".into())])?;
        }
        Ok(())
    }

    /// Manda para a Lixeira; já na Lixeira (ou sem Lixeira), apaga de vez.
    /// Leva à Lixeira (devolve os UIDs novos lá, para desfazer) ou, sem
    /// ela ou já nela, apaga de vez (vazio).
    pub fn delete(&mut self, path: &str, uids: &[u32]) -> ImapResult<Vec<u32>> {
        self.deleted(path, uids).map(|m| m.uids)
    }

    /// Como `delete`, com a geração da Lixeira.
    pub fn deleted(&mut self, path: &str, uids: &[u32]) -> ImapResult<Moved> {
        if uids.is_empty() {
            return Ok(Moved::default());
        }
        match self.role_path(Role::Trash)? {
            Some(trash) if trash != path => self.moved(path, uids, &trash),
            _ => {
                self.ensure(path)?;
                self.expunge(&uid_set(uids))?;
                Ok(Moved::default())
            }
        }
    }

    /// UIDs da pasta com este `Message-ID` (rascunhos do Papeo).
    fn with_message_id(&mut self, path: &str, message_id: &str) -> ImapResult<Vec<u32>> {
        if !searchable_id(message_id) {
            return Err(ImapError::Protocol(
                tr("identificador do rascunho inválido").into(),
            ));
        }
        self.ensure(path)?;
        let mut parts = vec![Part::Text("UID SEARCH HEADER Message-ID".into())];
        push_string(&mut parts, message_id);
        self.search_criteria(parts)
    }

    /// Resumos com os cabeçalhos de conversa, mesmo com a opção desligada.
    fn threaded(&mut self, set: &str, by_uid: bool) -> ImapResult<Vec<Summary>> {
        let before = std::mem::replace(&mut self.threads, true);
        let result = self.fetch_summaries(set, by_uid);
        self.threads = before;
        result
    }

    /// A cópia em Enviados do e-mail que acabou de sair (spec 65, R2), pelo
    /// `Message-ID`. `loose`: o servidor pode ter trocado o `Message-ID`;
    /// vale a única das últimas com o mesmo assunto e destinatário, enviada
    /// desde `since` (segundos).
    pub fn find_sent(
        &mut self,
        message_id: &str,
        loose: Option<(&str, &str, i64)>,
    ) -> ImapResult<Option<SentRef>> {
        let Some(folder) = self.role_path(Role::Sent)? else {
            return Ok(None);
        };
        // De novo: a cópia chegou depois da última abertura da pasta.
        let total = self.select(&folder)?;
        let Some(validity) = self
            .selected
            .as_ref()
            .and_then(|s| s.validity)
            .filter(|v| *v > 0)
        else {
            return Ok(None);
        };
        let found = |uid, message_id: &str| SentRef {
            folder: folder.clone(),
            uid,
            validity,
            message_id: message_id.to_owned(),
        };
        if let Some(uid) = self.with_message_id(&folder, message_id)?.last() {
            return Ok(Some(found(*uid, message_id)));
        }
        let Some((subject, to, since)) = loose.filter(|_| total > 0) else {
            return Ok(None);
        };
        let rows = self.threaded(
            &format!("{}:{total}", total.saturating_sub(9).max(1)),
            false,
        )?;
        // O resumo corta o assunto longo.
        let subject = crate::clip(subject, SUBJECT_MAX);
        let mut same = rows.iter().filter(|m| {
            m.date >= since
                && m.subject.trim() == subject.trim()
                && searchable_id(&m.message_id)
                && m.to.iter().any(|a| a.email.eq_ignore_ascii_case(to))
        });
        Ok(match (same.next(), same.next()) {
            (Some(m), None) => Some(found(m.uid, &m.message_id)),
            _ => None,
        })
    }

    /// Outra pessoa já respondeu a `sent` (spec 65, R4, R6)? Procura na
    /// Caixa de Entrada e no arquivo; no Gmail, em Todos os e-mails, pela
    /// conversa. `own`: endereços da própria pessoa.
    pub fn answered(&mut self, sent: &SentRef, own: &[String]) -> ImapResult<bool> {
        let id = format!("<{}>", bare_id(&sent.message_id));
        if !searchable_id(&id) {
            return Ok(false);
        }
        let gmail = self.gmail && self.has_cap("X-GM-EXT-1");
        let mut thread = None;
        if gmail {
            match self.check_validity(&sent.folder, Some(sent.validity), true) {
                Ok(()) => {
                    thread = self
                        .threaded(&sent.uid.to_string(), true)?
                        .into_iter()
                        .find(|m| m.uid == sent.uid && bare_id(&m.message_id) == bare_id(&id))
                        .and_then(|m| m.thread);
                }
                Err(ImapError::Stale) => {}
                Err(e) => return Err(e),
            }
        }
        let mut folders = Vec::new();
        if gmail {
            folders.extend(self.role_path(Role::All)?);
        }
        if folders.is_empty() {
            for role in [Role::Inbox, Role::Archive] {
                folders.extend(self.role_path(role)?);
            }
        }
        for folder in folders {
            self.select(&folder)?;
            let mut parts = vec![Part::Text("UID SEARCH".into())];
            match &thread {
                Some(thread) => parts.push(Part::Text(format!("X-GM-THRID {thread}"))),
                None => {
                    parts.push(Part::Text("OR HEADER In-Reply-To".into()));
                    push_string(&mut parts, &id);
                    parts.push(Part::Text("HEADER References".into()));
                    push_string(&mut parts, &id);
                }
            }
            let uids = self.search_criteria(parts)?;
            // As mais novas bastam: uma resposta de verdade já conclui.
            let recent = &uids[uids.len().saturating_sub(50)..];
            if recent.is_empty() {
                continue;
            }
            if self
                .threaded(&uid_set(recent), true)?
                .iter()
                .any(|m| replies_to(m, &id, own))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Grava o rascunho e só então apaga as versões anteriores dele (mesmo
    /// `Message-ID`).
    pub fn save_draft(&mut self, path: &str, message: &[u8], message_id: &str) -> ImapResult<()> {
        check_path(path)?;
        let old = self.with_message_id(path, message_id)?;
        let mut parts = vec![Part::Text("APPEND".into())];
        push_string(&mut parts, path);
        parts.push(Part::Text("(\\Seen \\Draft)".into()));
        parts.push(Part::Literal(message.to_vec()));
        self.imap.command(parts)?;
        if !old.is_empty() {
            self.ensure(path)?;
            self.expunge(&uid_set(&old))?;
        }
        Ok(())
    }

    /// Apaga de vez todas as versões de um rascunho do Papeo.
    pub fn discard_drafts(&mut self, path: &str, message_id: &str) -> ImapResult<()> {
        check_path(path)?;
        let old = self.with_message_id(path, message_id)?;
        if old.is_empty() {
            return Ok(());
        }
        self.expunge(&uid_set(&old))
    }

    /// Apaga de vez mensagens (rascunho de outro programa substituído).
    pub fn discard(&mut self, path: &str, uids: &[u32]) -> ImapResult<()> {
        if uids.is_empty() {
            return Ok(());
        }
        check_path(path)?;
        self.ensure(path)?;
        self.expunge(&uid_set(uids))
    }

    /// Apaga de vez o rascunho de outro programa substituído pelo editor,
    /// só se o UID ainda for dele: mesmo `Message-ID` (ou, sem um, marcado
    /// como rascunho). Senão, não mexe.
    pub fn discard_checked(&mut self, path: &str, uid: u32, message_id: &str) -> ImapResult<()> {
        check_path(path)?;
        self.ensure(path)?;
        let mut parts = vec![Part::Text(format!("UID SEARCH UID {uid}"))];
        if searchable_id(message_id) {
            parts.push(Part::Text("HEADER Message-ID".into()));
            push_string(&mut parts, message_id);
        } else {
            parts.push(Part::Text("DRAFT".into()));
        }
        if !self.search_criteria(parts)?.contains(&uid) {
            return Ok(());
        }
        self.expunge(&uid.to_string())
    }

    /// Guarda uma mensagem pronta numa pasta (ex.: Enviados), já lida.
    pub fn append(&mut self, path: &str, message: &[u8]) -> ImapResult<()> {
        check_path(path)?;
        let mut parts = vec![Part::Text("APPEND".into())];
        push_string(&mut parts, path);
        parts.push(Part::Text("(\\Seen)".into()));
        parts.push(Part::Literal(message.to_vec()));
        self.imap.command(parts)?;
        Ok(())
    }
}

/// A cópia em Enviados de um e-mail com lembrete (spec 65).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentRef {
    pub folder: String,
    pub uid: u32,
    pub validity: u32,
    pub message_id: String,
}

fn bare_id(id: &str) -> &str {
    id.trim().trim_start_matches('<').trim_end_matches('>')
}

/// Resposta automática de servidor que não a marca nos cabeçalhos (as mesmas
/// regras da sugestão em `communication/mail.ts`). Na dúvida, o lembrete
/// continua aberto.
fn looks_automatic(from: &str, subject: &str) -> bool {
    let user = from.split('@').next().unwrap_or("").to_lowercase();
    let subject = subject.trim().to_lowercase();
    ["postmaster", "mailer-daemon", "no-reply", "noreply"].contains(&user.as_str())
        || [
            "automatic reply",
            "out of office",
            "out of the office",
            "resposta automática",
            "resposta automatica",
            "ausente",
            "delivery status notification",
            "confirmação de leitura",
            "read receipt",
        ]
        .iter()
        .any(|s| subject.starts_with(s))
}

/// `m` é resposta de outra pessoa, escrita por ela, à mensagem `id`?
fn replies_to(m: &Summary, id: &str, own: &[String]) -> bool {
    let same = |other: &str| bare_id(other) == bare_id(id);
    !m.from.email.is_empty()
        && !own
            .iter()
            .any(|o| o.trim().eq_ignore_ascii_case(&m.from.email))
        && m.automated == Some(false)
        && !looks_automatic(&m.from.email, &m.subject)
        && (same(&m.in_reply_to) || m.references.iter().any(|r| same(r)))
}

/// Identificador que pode ir numa busca de cabeçalho (sem aspas, espaços
/// nem controles).
fn searchable_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && id
            .bytes()
            .all(|b| (0x21..0x7f).contains(&b) && b != b'"' && b != b'\\')
}

fn uid_set(uids: &[u32]) -> String {
    let mut sorted = uids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    sorted
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// `* OK [UIDVALIDITY 3857529045] ...` → 3857529045.
/// A geração da lista (`expected`) ainda vale para a pasta aberta (`now`)?
pub fn generation_matches(expected: Option<u32>, now: Option<u32>) -> bool {
    match (expected, now) {
        (Some(e), Some(n)) => e == n,
        (None, Some(_)) => false,
        (_, None) => true,
    }
}

fn uid_validity(line: &str) -> Option<u32> {
    let upper = line.to_ascii_uppercase();
    let at = upper.find("[UIDVALIDITY ")? + "[UIDVALIDITY ".len();
    let rest = &line[at..];
    let end = rest.find(']')?;
    rest[..end].trim().parse().ok()
}

/// Nome de pasta vindo da tela: sem quebras de linha nem controles.
fn check_path(path: &str) -> ImapResult<()> {
    if path.is_empty() || path.len() > 1000 || path.chars().any(char::is_control) {
        return Err(ImapError::Protocol(tr("pasta inválida").into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// Geração da lista contra a da pasta aberta: outra, ou lista sem
    /// geração (guardada antes do campo) num servidor que informa, não vale.
    #[test]
    fn generation_must_match_the_list() {
        assert!(generation_matches(Some(7), Some(7)));
        assert!(!generation_matches(Some(7), Some(8)));
        assert!(!generation_matches(None, Some(8)));
        // Servidor sem UIDVALIDITY: não há o que conferir.
        assert!(generation_matches(None, None));
        assert!(generation_matches(Some(7), None));
    }

    #[test]
    fn uid_validity_is_read_from_select() {
        assert_eq!(
            uid_validity("* OK [UIDVALIDITY 3857529045] UIDs valid"),
            Some(3857529045)
        );
        assert_eq!(uid_validity("* ok [uidvalidity 7]"), Some(7));
        assert_eq!(uid_validity("* 3 EXISTS"), None);
    }

    #[test]
    fn subject_sent_as_utf8_but_labeled_latin1_is_fixed() {
        use mail_parser::MessageParser;
        let raw = b"Subject: =?iso-8859-1?Q?[TIM]_Opera=C3=A7=C3=A3o?=\r\n\r\nx";
        let m = MessageParser::default().parse(&raw[..]).unwrap();
        assert_eq!(super::fix_mojibake(m.subject().unwrap()), "[TIM] Operação");
        // Windows-1252 (o "–" e o "’" vêm de 0x96 e 0x92).
        assert_eq!(super::fix_mojibake("Operaâ–’â–’o"), "Opera▒▒o");
        // Texto certo, com ou sem acento, fica igual.
        for ok in ["Operação", "Ãgua fria", "Olá, João", "plain", "Ação — 50%"] {
            assert_eq!(super::fix_mojibake(ok), ok);
        }
    }

    #[test]
    fn preview_decodes_html_codes_and_drops_invisibles() {
        let text = "Oferta&#8202;&#8202; para &zwnj;&nbsp;&zwnj;&nbsp; você &#x2764; &amp; mais &foo; &#9999999; fim\u{200B}\u{200C}";
        assert_eq!(
            super::one_line(text, 200),
            "Oferta para você ❤ & mais &foo; &#9999999; fim"
        );
    }

    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};

    fn plain(ct: &str, body: &[u8]) -> Vec<u8> {
        let mut v = format!(
            "From: a@b.c\r\nSubject: oi\r\nMIME-Version: 1.0\r\nContent-Type: {ct}\r\nContent-Transfer-Encoding: 8bit\r\n\r\n"
        )
        .into_bytes();
        v.extend_from_slice(body);
        v
    }

    #[test]
    fn body_charset_follows_what_the_sender_used() {
        let latin: &[u8] = b"Opera\xe7\xe3o \x80 10";
        let utf8 = "Operação € 10".as_bytes();
        let want = "Operação € 10";
        for (ct, body) in [
            ("text/plain; charset=iso-8859-1", latin),
            ("text/plain", latin),
            ("text/plain; charset=utf-8", latin),
            ("text/plain; charset=x-desconhecido", latin),
            ("text/plain; charset=iso-8859-1", utf8),
            ("text/plain; charset=us-ascii", utf8),
            ("text/plain; charset=utf-8", utf8),
        ] {
            assert_eq!(message_view(1, &plain(ct, body)).text, want, "{ct}");
        }
        // UTF-8 cortado no meio de "ç" (prévia de 2 KB): não vira mojibake.
        let cut = &"Ação. Operação".as_bytes()[..14];
        assert_eq!(decode_text_cut(cut, Some("utf-8"), true), "Ação. Opera");
        assert_eq!(
            decode_text_cut(cut, Some("iso-8859-1"), true),
            "Ação. Opera"
        );
        assert_eq!(decode_text_cut(cut, None, true), "Ação. Opera");
        // UTF-8 com rodapé em Latin-1: só o rodapé muda de leitura.
        let mut mixed = "Operação ".as_bytes().to_vec();
        mixed.extend_from_slice(b"rodap\xe9");
        assert_eq!(decode_text(&mixed, Some("utf-8")), "Operação rodapé");
        // Charset de outra escrita continua como rotulado.
        assert_eq!(decode_text(b"\xc1\xc2", Some("koi8-r")), "аб");
        // HTML sem charset no cabeçalho: vale a `<meta>`.
        let html = b"<html><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=iso-8859-2\"></head><body>\xb1</body></html>";
        let v = message_view(1, &plain("text/html", html));
        assert!(v.html.unwrap().contains('ą'));
        // Prévia da lista com o mesmo cuidado.
        let r = response(
            "* 1 FETCH (UID 7 FLAGS () BODY[HEADER.FIELDS (SUBJECT CONTENT-TYPE)] {0} BODY[TEXT]<0> {0})",
            &[b"Subject: oi\r\nContent-Type: text/plain\r\n\r\n", latin],
        );
        let toks = tokens(&r);
        let s = summary(&fetch_items(&toks).unwrap()).unwrap();
        assert_eq!(s.preview, want);
    }

    #[test]
    fn raw_latin1_subject_is_read() {
        let v = message_view(1, b"From: a@b.c\r\nSubject: Opera\xe7\xe3o\r\n\r\noi");
        assert_eq!(v.subject, "Operação");
        let v = message_view(1, "From: a@b.c\r\nSubject: Operação\r\n\r\noi".as_bytes());
        assert_eq!(v.subject, "Operação");
    }

    #[test]
    fn body_style_survives_cleaning() {
        let (html, remote) = sanitize_html(
            "<html><head><style>.x{color:red}</style></head><body bgcolor=\"#eeeeee\" text=#333 class=\"b\" style=\"margin:0\" onload=\"x()\"><p class=x>oi</p></body></html>",
            HashMap::new(),
        );
        assert!(html.starts_with("<div class=\"papeo-body b\" style=\"color:#333;background-color:#eeeeee;margin:0;\">"), "{html}");
        assert!(html.contains("<style>.x{color:red}</style>"));
        assert!(!html.contains("onload"));
        assert!(!remote);
        // Fundo remoto no body conta como de fora.
        let (_, remote) = sanitize_html(
            "<body style=\"background:url(https://t.x/a.png)\">oi</body>",
            HashMap::new(),
        );
        assert!(remote);
        // Aspas no valor não abrem atributo novo.
        let (html, _) = sanitize_html("<body class='a\" onclick=\"x'>oi</body>", HashMap::new());
        assert!(html.contains("a&quot; onclick=&quot;x\""), "{html}");
        // Sem body: só o invólucro.
        let (html, _) = sanitize_html("<p>oi</p>", HashMap::new());
        assert_eq!(html, "<div class=\"papeo-body\"><p>oi</p></div>");
    }

    #[test]
    fn deep_nesting_does_not_overflow() {
        let line = format!("* 1 FETCH (BODYSTRUCTURE {})", "(".repeat(200_000));
        let toks = tokens_of_line(&line);
        assert!(!toks.is_empty());
    }

    #[test]
    fn reads_copied_uids() {
        let lines = [
            "* OK [COPYUID 38505 304,319:320 3956:3958] Done",
            "A3 OK done",
        ];
        assert_eq!(
            copied(&lines).1,
            vec![(304, 3956), (319, 3957), (320, 3958)]
        );
        assert_eq!(copied(&lines).0, Some(38505));
        assert!(copied(&["A1 OK [COPYUID 1 1:3 5] errado"]).1.is_empty());
        assert_eq!(copied(&["A1 OK [COPYUID 1 1:3 5] errado"]).0, None);
        assert!(copied(&["A1 OK sem código"]).1.is_empty());
    }

    #[test]
    fn finds_unsubscribe() {
        let raw = b"From: a@x.com\r\nList-Unsubscribe: <mailto:sair@x.com?subject=sair>,\r\n <https://x.com/sair?u=1>\r\nSubject: oi\r\n\r\ncorpo\r\nList-Unsubscribe: <https://falso>\r\n";
        let value = header_field(raw, "list-unsubscribe").unwrap();
        assert_eq!(
            unsubscribe_target(&value).as_deref(),
            Some("https://x.com/sair?u=1")
        );
        assert_eq!(
            unsubscribe_target("<mailto:sair@x.com>").as_deref(),
            Some("mailto:sair@x.com")
        );
        assert_eq!(unsubscribe_target("<javascript:alert(1)>"), None);
        assert_eq!(unsubscribe_target("<https://x.com/a b>"), None);
        assert!(header_field(raw, "X-Nada").is_none());
        let view = message_view(1, raw);
        assert_eq!(view.unsubscribe.as_deref(), Some("https://x.com/sair?u=1"));
    }

    #[test]
    fn lists_from_offset() {
        assert_eq!(seq_range(120, 0), Some((71, 120)));
        // Uma excluída na tela: a próxima leva começa onde a anterior parou.
        assert_eq!(seq_range(119, 49), Some((21, 70)));
        assert_eq!(seq_range(120, 100), Some((1, 20)));
        assert_eq!(seq_range(120, 120), None);
        assert_eq!(seq_range(0, 0), None);
        assert_eq!(seq_range(3, 0), Some((1, 3)));
    }

    fn response(line: &str, literals: &[&[u8]]) -> Response {
        Response {
            line: line.to_owned(),
            literals: literals.iter().map(|l| l.to_vec()).collect(),
        }
    }

    #[test]
    fn tokens_read_lists_strings_and_literals() {
        let r = response(
            "* 3 FETCH (UID 9 FLAGS (\\Seen \\Flagged) BODY[HEADER.FIELDS (FROM SUBJECT)] {5} BODY[TEXT]<0> NIL INTERNALDATE \"1-Jan-2024 10:00:00 +0000\")",
            &[b"hello"],
        );
        let toks = tokens(&r);
        let items = fetch_items(&toks).unwrap();
        assert_eq!(items["UID"].number(), Some(9));
        assert_eq!(items["BODY[HEADER"].bytes(), b"hello");
        assert_eq!(*items["BODY[TEXT]"], Tok::Nil);
        assert!(has_flag(items.get("FLAGS"), "\\seen"));
        assert_eq!(
            parse_internal_date(&items["INTERNALDATE"].text().unwrap()),
            Some(1_704_103_200)
        );
        let q = response("* LIST () \"/\" \"a \\\"b\\\\\"", &[]);
        assert_eq!(tokens(&q)[4], Tok::Str(b"a \"b\\".to_vec()));
    }

    #[test]
    fn internal_dates_with_zone() {
        assert_eq!(
            parse_internal_date("17-Jul-1996 02:44:25 -0700"),
            Some(837_596_665)
        );
        assert_eq!(
            parse_internal_date(" 1-Mar-2000 00:00:00 +0000"),
            Some(951_868_800)
        );
        assert_eq!(parse_internal_date("lixo"), None);
    }

    #[test]
    fn modified_utf7_names() {
        assert_eq!(decode_mutf7("Itens Exclu&AO0-dos"), "Itens Excluídos");
        assert_eq!(decode_mutf7("Lixo Eletr&APQ-nico"), "Lixo Eletrônico");
        assert_eq!(decode_mutf7("A &- B"), "A & B");
        assert_eq!(decode_mutf7("&ZeVnLIqe-"), "日本語");
        assert_eq!(decode_mutf7("sem fim &abc"), "sem fim &abc");
    }

    #[test]
    fn folders_with_roles_and_names() {
        let responses = vec![
            response("* LIST (\\HasNoChildren) \"/\" INBOX", &[]),
            response("* LIST (\\Noselect \\HasChildren) \"/\" \"[Gmail]\"", &[]),
            response(
                "* LIST (\\HasNoChildren \\Sent) \"/\" \"[Gmail]/E-mails enviados\"",
                &[],
            ),
            response(
                "* LIST (\\HasNoChildren) \"/\" \"Itens Exclu&AO0-dos\"",
                &[],
            ),
            response("* LIST (\\HasNoChildren) \"/\" {8}", &[b"Projetos"]),
            response("* LIST (\\HasNoChildren) NIL Enviados", &[]),
            response("* LIST (\\HasNoChildren) \".\" \"Projetos.2024\"", &[]),
        ];
        let folders = parse_list(&responses);
        let names: Vec<(&str, Option<Role>, u32)> = folders
            .iter()
            .map(|f| (f.name.as_str(), f.role, f.depth))
            .collect();
        assert_eq!(
            names,
            vec![
                ("Caixa de Entrada", Some(Role::Inbox), 0),
                ("E-mails enviados", Some(Role::Sent), 1),
                ("Itens Excluídos", Some(Role::Trash), 0),
                ("Projetos", None, 0),
                // Já há Enviados marcado pelo servidor: este fica comum.
                ("Enviados", None, 0),
                ("2024", None, 1),
            ]
        );
        assert_eq!(folders[2].path, "Itens Exclu&AO0-dos");
    }

    #[test]
    fn server_flags_win_over_name_guesses() {
        let responses = vec![
            response("* LIST () \"/\" Trash", &[]),
            response("* LIST (\\Trash) \"/\" \"[Gmail]/Lixeira\"", &[]),
        ];
        let folders = parse_list(&responses);
        let trash: Vec<&str> = folders
            .iter()
            .filter(|f| f.role == Some(Role::Trash))
            .map(|f| f.path.as_str())
            .collect();
        assert_eq!(trash, vec!["[Gmail]/Lixeira"]);
    }

    /// Resumo mínimo de uma mensagem numa resposta FETCH.
    fn fetch_line(w: &mut TcpStream, uid: u32, subject: &str) {
        let head = format!("From: a@x.com\r\nSubject: {subject}\r\n\r\n");
        w.write_all(
            format!(
                "* {uid} FETCH (UID {uid} FLAGS () RFC822.SIZE 10 BODY[HEADER.FIELDS (FROM TO SUBJECT DATE CONTENT-TYPE CONTENT-TRANSFER-ENCODING)] {{{}}}\r\n{head} BODY[TEXT]<0> {{2}}\r\nok)\r\n",
                head.len()
            )
            .as_bytes(),
        )
        .unwrap();
    }

    #[test]
    fn search_session_ignores_an_old_close_and_stops_on_lock() {
        let session = SearchSession::default();
        assert!(!session.active(0));
        let a = session.begin();
        let b = session.begin();
        session.end(a);
        assert!(!session.active(a));
        assert!(session.active(b));
        session.end(b);
        assert!(!session.active(b));
        let c = session.begin();
        session.invalidate();
        assert!(!session.active(c));
    }

    #[test]
    fn uid_window_matches_full_sort_on_sparse_unordered_searches() {
        for len in [0, 1, 49, 50, 51, 337, 10_000] {
            let input: Vec<u32> = (0..len).map(|i| (i * 7919) % 10007 + 1).collect();
            let mut sorted = input.clone();
            sorted.sort_unstable_by(|a, b| b.cmp(a));
            for skip in [0, 1, 5, 50, 200, 9_995, usize::MAX] {
                for limit in [0, 1, 5, 50, usize::MAX] {
                    let mut scratch = input.clone();
                    let expected: Vec<_> = sorted.iter().copied().skip(skip).take(limit).collect();
                    assert_eq!(uid_window(&mut scratch, skip, limit), expected);
                }
            }
        }
    }

    #[test]
    fn uid_window_cuts_only_the_page_if_search_is_already_ordered() {
        let mut ascending = vec![1, 20, 33, 50, 98, 100, u32::MAX];
        let mut descending: Vec<_> = ascending.iter().copied().rev().collect();
        let original = descending.clone();
        assert_eq!(uid_window(&mut ascending, 1, 3), &[100, 98, 50]);
        assert_eq!(ascending, [1, 20, 33, 100, 98, 50, u32::MAX]);
        assert_eq!(uid_window(&mut descending, 1, 3), &[100, 98, 50]);
        assert_eq!(descending, original);
        assert_eq!(uid_window(&mut descending, 6, usize::MAX), &[1]);
        assert!(uid_window(&mut descending, 7, 1).is_empty());
    }

    #[test]
    fn cancelled_global_search_leaves_reader_ready_without_fetch() {
        let (stream, server) = fake_server(|r, w| {
            let (tag, _) = read(r);
            writeln!(w, "* CAPABILITY IMAP4rev1\r\n{tag} OK\r").unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "SELECT \"INBOX\"");
            writeln!(w, "* 7 EXISTS\r\n{tag} OK\r").unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID SEARCH TEXT \"texto\"");
            writeln!(w, "* SEARCH 1 2 3 4\r\n{tag} OK\r").unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "NOOP");
            writeln!(w, "{tag} OK\r").unwrap();
        });
        let mut reader = Reader::new(Imap::connect(stream).unwrap(), false).unwrap();
        let mut n = 0;
        let page = reader
            .search_top_while("INBOX", "texto", 5, || {
                n += 1;
                n < 3
            })
            .unwrap();
        assert!(page.messages.is_empty());
        reader.noop().unwrap();
        server.join().unwrap();
    }

    #[test]
    fn global_search_takes_five_newest_per_folder() {
        let (stream, server) = fake_server(|r, w| {
            let (tag, _) = read(r);
            w.write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            // Caixa de Entrada: 7 achadas, só as 5 mais novas são baixadas.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "SELECT \"INBOX\"");
            w.write_all(
                format!("* 9 EXISTS\r\n* OK [UIDVALIDITY 11] ok\r\n{tag} OK\r\n").as_bytes(),
            )
            .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID SEARCH TEXT \"proposta\"");
            w.write_all(format!("* SEARCH 1 2 3 4 5 6 7\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert!(cmd.starts_with("UID FETCH 7,6,5,4,3 ("), "{cmd}");
            for uid in [3, 4, 5, 6, 7] {
                fetch_line(w, uid, "proposta");
            }
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            // Enviados: 2 achadas.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "SELECT \"Sent\"");
            w.write_all(
                format!("* 2 EXISTS\r\n* OK [UIDVALIDITY 22] ok\r\n{tag} OK\r\n").as_bytes(),
            )
            .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID SEARCH TEXT \"proposta\"");
            w.write_all(format!("* SEARCH 40 41\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert!(cmd.starts_with("UID FETCH 41,40 ("), "{cmd}");
            fetch_line(w, 40, "proposta enviada");
            fetch_line(w, 41, "proposta enviada");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
        });
        let imap = Imap::connect(stream).unwrap();
        let mut reader = Reader::new(imap, false).unwrap();
        let inbox = reader.search_top("INBOX", " proposta ", 5).unwrap();
        assert_eq!(inbox.total, 7);
        assert_eq!(inbox.validity, Some(11));
        let uids: Vec<u32> = inbox.messages.iter().map(|m| m.uid).collect();
        assert_eq!(uids, vec![7, 6, 5, 4, 3]);
        let sent = reader.search_top("Sent", "proposta", 5).unwrap();
        assert_eq!(sent.validity, Some(22));
        assert_eq!(sent.messages.len(), 2);
        assert_eq!(sent.messages[0].subject, "proposta enviada");
        // Texto vazio não vai ao servidor.
        assert!(reader
            .search_top("INBOX", "  ", 5)
            .unwrap()
            .messages
            .is_empty());
        drop(reader);
        server.join().unwrap();
    }

    #[test]
    fn no_expunge_of_others_without_uidplus() {
        let (stream, server) = fake_server(|r, w| {
            let (tag, _) = read(r);
            w.write_all(format!("* CAPABILITY IMAP4rev1\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "SELECT \"INBOX\"");
            w.write_all(format!("* 3 EXISTS\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID COPY 5 \"Arquivo\"");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID STORE 5 +FLAGS.SILENT (\\Deleted)");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            // Outra marcada por outro programa: não expurga.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID SEARCH DELETED");
            w.write_all(format!("* SEARCH 2 5\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            // Só a nossa: expurga.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID COPY 6 \"Arquivo\"");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            let (tag, _) = read(r);
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID SEARCH DELETED");
            w.write_all(format!("* SEARCH 6\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "EXPUNGE");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
        });
        let imap = Imap::connect(stream).unwrap();
        let mut reader = Reader::new(imap, false).unwrap();
        reader.move_to("INBOX", &[5], "Arquivo").unwrap();
        reader.move_to("INBOX", &[6], "Arquivo").unwrap();
        drop(reader);
        server.join().unwrap();
    }

    #[test]
    fn summary_from_header_and_text() {
        let header = b"From: =?UTF-8?Q?Jo=C3=A3o?= <joao@x.com>\r\nTo: ana@y.com\r\nCc: bia@x.com, dani@x.com\r\nSubject: Ol\xc3\xa1\r\nDate: Sat, 20 Nov 2021 14:22:01 -0800\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n";
        let r = response(
            "* 1 FETCH (UID 42 FLAGS (\\Answered) RFC822.SIZE 900 BODY[HEADER.FIELDS (FROM TO SUBJECT DATE CONTENT-TYPE)] {0} BODY[TEXT]<0> {0})",
            &[header, b"Primeira linha\r\n\r\n  segunda   linha\r\n"],
        );
        let toks = tokens(&r);
        let s = summary(&fetch_items(&toks).unwrap()).unwrap();
        assert_eq!(s.uid, 42);
        assert_eq!(s.from.name, "João");
        assert_eq!(s.from.email, "joao@x.com");
        assert!(!s.incomplete_participants);
        assert_eq!(s.to[0].email, "ana@y.com");
        let copied = s.cc.as_ref().unwrap();
        assert_eq!(copied.len(), 2);
        assert_eq!(copied[1].email, "dani@x.com");
        assert_eq!(s.subject, "Olá");
        assert_eq!(s.date, 1_637_446_921);
        assert!(s.answered && !s.seen);
        assert_eq!(s.size, 900);
        assert_eq!(s.preview, "Primeira linha segunda linha");
    }

    #[test]
    fn summaries_with_coauthors_or_repeated_addresses_cannot_imply_a_thread() {
        for rest in [
            ", beta@x.com",
            "\r\nFrom: beta@x.com",
            "\r\nTo: c@x.com\r\nTo: d@x.com",
            "\r\nCc: c@x.com\r\nCc: d@x.com",
            "\r\nTo: eu@example.test, Undisclosed recipients:;",
            "\r\nTo: eu@example.test\r\nCc: ana@x.com, Equipe:;",
            "\r\nTo: Outros:;, eu@example.test",
        ] {
            let header = format!("From: ana@x.com{rest}\r\nSubject: Orçamento\r\n\r\n");
            let r = response(
                "* 1 FETCH (UID 42 BODY[HEADER.FIELDS (FROM TO CC SUBJECT)] {0})",
                &[header.as_bytes()],
            );
            let toks = tokens(&r);
            let s = summary(&fetch_items(&toks).unwrap()).unwrap();
            assert!(s.incomplete_participants, "{rest:?}");
            assert!(serde_json::to_value(&s).unwrap()["incompleteParticipants"]
                .as_bool()
                .unwrap());
        }
    }

    #[test]
    fn html_is_cleaned() {
        let mut inline = HashMap::new();
        inline.insert("logo@x".to_owned(), "data:image/png;base64,AAAA".to_owned());
        let (html, remote) = sanitize_html(
            concat!(
                "<html><head><title>T</title><style>p{color:red}</style>",
                "<script>alert(1)</script></head><body onload=x()>",
                "<p style=\"color:blue\" onclick=\"x()\">Oi</p>",
                "<a href=\"javascript:alert(1)\">a</a><a href=\"https://x.com\">b</a>",
                "<a href=\"data:text/html,hi\">c</a><a href=\"/rel\">d</a>",
                "<img src=\"cid:LOGO@x\"><img src=\"cid:outro\">",
                "<img src=\"data:image/svg+xml,<svg/>\"><img src=\"data:image/gif;base64,R0\">",
                "<form action=\"https://x\"><input name=a></form><iframe src=x></iframe>",
                "</body></html>"
            ),
            inline,
        );
        assert!(
            !html.contains("script") && !html.contains("alert"),
            "{html}"
        );
        assert!(
            !html.contains("onclick") && !html.contains("onload"),
            "{html}"
        );
        assert!(!html.contains("<title") && !html.contains(">T<"), "{html}");
        assert!(html.contains("<style>p{color:red}</style>"), "{html}");
        assert!(html.contains("style=\"color:blue\""), "{html}");
        assert!(html.contains("href=\"https://x.com\""), "{html}");
        assert!(html.contains("rel=\"noopener noreferrer\""), "{html}");
        assert!(
            !html.contains("data:text") && !html.contains("/rel"),
            "{html}"
        );
        assert!(
            html.contains("src=\"data:image/png;base64,AAAA\""),
            "{html}"
        );
        assert!(!html.contains("cid:") && !html.contains("svg"), "{html}");
        assert!(html.contains("data:image/gif;base64,R0"), "{html}");
        assert!(
            !html.contains("<form") && !html.contains("<input") && !html.contains("<iframe"),
            "{html}"
        );
        assert!(!remote);

        let (_, remote) = sanitize_html("<img src=\"https://t.x/p.gif\">", HashMap::new());
        assert!(remote);
        let (_, remote) = sanitize_html(
            "<div style=\"background:url(http://x/a.png)\">",
            HashMap::new(),
        );
        assert!(remote);
        let (_, remote) = sanitize_html("<style>@import 'http://x/a.css';</style>", HashMap::new());
        assert!(remote);
        let (_, remote) = sanitize_html("<a href=\"https://x\">link</a>", HashMap::new());
        assert!(!remote);
    }

    #[test]
    fn message_view_with_inline_image_and_attachment() {
        let raw = concat!(
            "From: Ana <ana@x.com>\r\n",
            "To: Bia <bia@y.com>, carlos@z.com\r\n",
            "Cc: dani@w.com\r\n",
            "Subject: =?UTF-8?B?UmVsYXTDs3Jpbw==?=\r\n",
            "Message-ID: <m1@x.com>\r\n",
            "References: <m0@x.com>\r\n",
            "Date: Sat, 20 Nov 2021 14:22:01 -0800\r\n",
            "Content-Type: multipart/mixed; boundary=\"B\"\r\n\r\n",
            "--B\r\n",
            "Content-Type: multipart/related; boundary=\"R\"\r\n\r\n",
            "--R\r\n",
            "Content-Type: text/html; charset=utf-8\r\n\r\n",
            "<p>Veja <img src=\"cid:img1\"></p>\r\n",
            "--R\r\n",
            "Content-Type: image/png\r\n",
            "Content-ID: <img1>\r\n",
            "Content-Disposition: inline\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "iVBORw0KGgo=\r\n",
            "--R--\r\n",
            "--B\r\n",
            "Content-Type: application/pdf; name=\"conta.pdf\"\r\n",
            "Content-Disposition: attachment; filename=\"conta.pdf\"\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "JVBERi0=\r\n",
            "--B--\r\n"
        );
        let view = message_view(7, raw.as_bytes());
        assert_eq!(view.subject, "Relatório");
        assert_eq!(view.from[0].name, "Ana");
        assert_eq!(view.to.len(), 2);
        assert_eq!(view.cc[0].email, "dani@w.com");
        assert_eq!(view.message_id, "m1@x.com");
        assert_eq!(view.references, vec!["m0@x.com"]);
        let html = view.html.unwrap();
        assert!(
            html.contains("src=\"data:image/png;base64,iVBORw0KGgo=\""),
            "{html}"
        );
        assert_eq!(view.attachments.len(), 1, "{:?}", view.attachments);
        assert_eq!(view.attachments[0].name, "conta.pdf");
        assert_eq!(view.attachments[0].mime, "application/pdf");
        let (name, bytes) = attachment(raw.as_bytes(), view.attachments[0].index).unwrap();
        assert_eq!(name, "conta.pdf");
        assert_eq!(bytes, b"%PDF-");
    }

    #[test]
    fn plain_text_message_has_no_html() {
        let view = message_view(1, b"From: a@x.com\r\nSubject: oi\r\n\r\nso texto <b>\r\n");
        assert!(view.html.is_none());
        assert!(view.text.contains("so texto <b>"));
    }

    fn fake_server(
        script: impl FnOnce(&mut BufReader<TcpStream>, &mut TcpStream) + Send + 'static,
    ) -> (TcpStream, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut out = stream.try_clone().unwrap();
            let mut reader = BufReader::new(stream);
            out.write_all(b"* OK pronto\r\n").unwrap();
            script(&mut reader, &mut out);
        });
        (TcpStream::connect(addr).unwrap(), handle)
    }

    fn read(reader: &mut BufReader<TcpStream>) -> (String, String) {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let (tag, rest) = line.trim_end().split_once(' ').unwrap();
        (tag.to_owned(), rest.to_owned())
    }

    #[test]
    fn reader_opens_big_message_in_parts_and_more() {
        let (stream, server) = fake_server(|r, w| {
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "CAPABILITY");
            w.write_all(format!("* CAPABILITY IMAP4rev1 UIDPLUS MOVE\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "SELECT \"INBOX\"");
            w.write_all(format!("* 3 EXISTS\r\n{tag} OK\r\n").as_bytes())
                .unwrap();

            // Estrutura primeiro; grande: só o texto.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID FETCH 7 (UID RFC822.SIZE BODYSTRUCTURE)");
            w.write_all(format!("* 3 FETCH (UID 7 RFC822.SIZE 5000000 BODYSTRUCTURE ((\"TEXT\" \"PLAIN\" (\"CHARSET\" \"utf-8\") NIL NIL \"7BIT\" 5 1 NIL NIL NIL)(\"APPLICATION\" \"PDF\" (\"NAME\" \"a.pdf\") NIL NIL \"BASE64\" 4000000 NIL (\"ATTACHMENT\" (\"FILENAME\" \"a.pdf\")) NIL) \"MIXED\" (\"BOUNDARY\" \"x\") NIL NIL))\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(
                cmd,
                "UID FETCH 7 (UID FLAGS BODY[HEADER] BODY.PEEK[1.MIME] BODY.PEEK[2.MIME] BODY.PEEK[1])"
            );
            let head = b"From: a@x.com\r\nSubject: grande\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n";
            let m1 = b"Content-Type: text/plain; charset=utf-8\r\n\r\n";
            let m2 = b"Content-Type: application/pdf\r\nContent-Disposition: attachment; filename=a.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\n";
            w.write_all(
                format!(
                    "* 3 FETCH (UID 7 FLAGS (\\Seen) BODY[HEADER] {{{}}}\r\n",
                    head.len()
                )
                .as_bytes(),
            )
            .unwrap();
            w.write_all(head).unwrap();
            w.write_all(format!(" BODY[1.MIME] {{{}}}\r\n", m1.len()).as_bytes())
                .unwrap();
            w.write_all(m1).unwrap();
            w.write_all(format!(" BODY[2.MIME] {{{}}}\r\n", m2.len()).as_bytes())
                .unwrap();
            w.write_all(m2).unwrap();
            w.write_all(b" BODY[1] {5}\r\nhello)\r\n").unwrap();
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();

            // Mover devolve o UID novo (COPYUID).
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID MOVE 7 \"Arquivo\"");
            w.write_all(
                format!("* OK [COPYUID 9 7 99] ok\r\n* 3 EXPUNGE\r\n{tag} OK\r\n").as_bytes(),
            )
            .unwrap();

            // Marcar todas como lidas.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "SELECT \"INBOX\"");
            w.write_all(format!("* 2 EXISTS\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "STORE 1:* +FLAGS.SILENT (\\Seen)");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();

            // Filtro: não lidas.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "SELECT \"INBOX\"");
            w.write_all(format!("* 2 EXISTS\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID SEARCH UNSEEN");
            w.write_all(format!("* SEARCH\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
        });
        let imap = Imap::connect(stream).unwrap();
        let mut reader = Reader::new(imap, false).unwrap();
        let opened = reader.open_message("INBOX", 7, true, None).unwrap();
        assert!(opened.raw.is_none());
        assert_eq!(opened.view.subject, "grande");
        assert!(opened.view.text.contains("hello"));
        assert!(opened.view.seen);
        assert_eq!(opened.view.attachments.len(), 1);
        assert_eq!(opened.view.attachments[0].name, "a.pdf");
        assert_eq!(opened.view.attachments[0].size, 3_000_000);

        assert_eq!(reader.move_to("INBOX", &[7], "Arquivo").unwrap(), vec![99]);
        reader.mark_all_seen("INBOX").unwrap();
        let page = reader.list_from("INBOX", 0, "", Filter::Unread).unwrap();
        assert_eq!(page.total, 0);
        server.join().unwrap();
    }

    /// Responde o CAPABILITY com `caps` (spec 40).
    fn caps(r: &mut BufReader<TcpStream>, w: &mut TcpStream, caps: &str) {
        let (tag, cmd) = read(r);
        assert_eq!(cmd, "CAPABILITY");
        w.write_all(format!("* CAPABILITY IMAP4rev1 {caps}\r\n{tag} OK\r\n").as_bytes())
            .unwrap();
    }

    #[test]
    fn folder_counts_uses_list_status() {
        let (stream, server) = fake_server(|r, w| {
            caps(r, w, "LIST-STATUS");
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "LIST \"\" \"*\" RETURN (STATUS (UNSEEN))");
            w.write_all(
                format!(
                    "* LIST () \"/\" INBOX\r\n* STATUS INBOX (UNSEEN 4)\r\n\
                     * LIST (\\Trash) \"/\" Lixeira\r\n* STATUS Lixeira (UNSEEN 9)\r\n\
                     * LIST () \"/\" \"Listas\"\r\n* STATUS \"Listas\" (UNSEEN 0)\r\n{tag} OK\r\n"
                )
                .as_bytes(),
            )
            .unwrap();
        });
        let mut reader = Reader::new(Imap::connect(stream).unwrap(), false).unwrap();
        let folders = reader
            .folder_counts(std::time::Duration::from_secs(3))
            .unwrap();
        let count = |p: &str| folders.iter().find(|f| f.path == p).unwrap().unseen;
        assert_eq!(count("INBOX"), Some(4));
        // Lixeira não conta (R1).
        assert_eq!(count("Lixeira"), None);
        assert_eq!(count("Listas"), Some(0));
        drop(reader);
        server.join().unwrap();
    }

    #[test]
    fn folder_counts_rotates_twelve_at_a_time() {
        let (stream, server) = fake_server(|r, w| {
            caps(r, w, "");
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "LIST \"\" \"*\"");
            let mut list = String::new();
            for i in 0..15 {
                list.push_str(&format!("* LIST () \"/\" P{i:02}\r\n"));
            }
            list.push_str("* LIST (\\Drafts) \"/\" Rascunhos\r\n");
            w.write_all(format!("{list}{tag} OK\r\n").as_bytes())
                .unwrap();
            let mut asked = Vec::new();
            // Primeira rodada: 12; a segunda continua de onde parou.
            for _ in 0..24 {
                let (tag, cmd) = read(r);
                let name = cmd
                    .strip_prefix("STATUS \"")
                    .and_then(|c| c.strip_suffix("\" (UNSEEN)"))
                    .unwrap()
                    .to_owned();
                w.write_all(format!("* STATUS \"{name}\" (UNSEEN 1)\r\n{tag} OK\r\n").as_bytes())
                    .unwrap();
                asked.push(name);
            }
            assert!(!asked.iter().any(|n| n == "Rascunhos"));
            assert_eq!(
                &asked[..12],
                &(0..12).map(|i| format!("P{i:02}")).collect::<Vec<_>>()[..]
            );
            assert_eq!(asked[12], "P12");
            assert_eq!(asked[15], "P00");
        });
        let mut reader = Reader::new(Imap::connect(stream).unwrap(), false).unwrap();
        let budget = std::time::Duration::from_secs(3);
        let first = reader.folder_counts(budget).unwrap();
        assert_eq!(first.iter().filter(|f| f.unseen.is_some()).count(), 12);
        let second = reader.folder_counts(budget).unwrap();
        // A pasta que ficou de fora na primeira entra na segunda; as já
        // contadas mantêm o número.
        assert_eq!(second.iter().filter(|f| f.unseen.is_some()).count(), 15);
        assert!(second
            .iter()
            .find(|f| f.path == "Rascunhos")
            .unwrap()
            .unseen
            .is_none());
        drop(reader);
        server.join().unwrap();
    }

    #[test]
    fn status_refusal_is_silent() {
        let (stream, server) = fake_server(|r, w| {
            caps(r, w, "");
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "LIST \"\" \"*\"");
            w.write_all(
                format!("* LIST () \"/\" INBOX\r\n* LIST () \"/\" Velha\r\n{tag} OK\r\n")
                    .as_bytes(),
            )
            .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "STATUS \"INBOX\" (UNSEEN)");
            w.write_all(format!("* STATUS INBOX (UNSEEN 2)\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "STATUS \"Velha\" (UNSEEN)");
            w.write_all(format!("{tag} NO [NONEXISTENT] nope\r\n").as_bytes())
                .unwrap();
        });
        let mut reader = Reader::new(Imap::connect(stream).unwrap(), false).unwrap();
        let folders = reader
            .folder_counts(std::time::Duration::from_secs(3))
            .unwrap();
        assert_eq!(folders[0].unseen, Some(2));
        assert_eq!(folders[1].unseen, None);
        drop(reader);
        server.join().unwrap();
    }

    #[test]
    fn gmail_inbox_uses_account_count() {
        let mut folders = vec![
            Folder {
                path: "INBOX".into(),
                name: "Caixa de Entrada".into(),
                depth: 0,
                role: Some(Role::Inbox),
                unseen: Some(40),
            },
            Folder {
                path: "[Gmail]/Enviados".into(),
                name: "Enviados".into(),
                depth: 1,
                role: Some(Role::Sent),
                unseen: Some(1),
            },
        ];
        with_inbox_count(&mut folders, None);
        assert_eq!(folders[0].unseen, Some(40));
        with_inbox_count(&mut folders, Some(3));
        assert_eq!(folders[0].unseen, Some(3));
        assert_eq!(folders[1].unseen, Some(1));
    }

    #[test]
    fn fetch_asks_thread_headers_only_when_enabled() {
        let (stream, server) = fake_server(|r, w| {
            caps(r, w, "X-GM-EXT-1");
            for want_thread in [false, true] {
                let (tag, cmd) = read(r);
                assert_eq!(cmd, "SELECT \"INBOX\"");
                w.write_all(format!("* 1 EXISTS\r\n{tag} OK\r\n").as_bytes())
                    .unwrap();
                let (tag, cmd) = read(r);
                assert_eq!(
                    cmd.contains("MESSAGE-ID IN-REPLY-TO REFERENCES"),
                    want_thread,
                    "{cmd}"
                );
                assert_eq!(cmd.contains("X-GM-THRID"), want_thread, "{cmd}");
                assert!(cmd.contains("FROM TO CC SUBJECT"), "{cmd}");
                w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            }
        });
        let mut reader = Reader::new(Imap::connect(stream).unwrap(), true).unwrap();
        reader.list("INBOX", 0, "").unwrap();
        reader.set_threads(true);
        reader.list("INBOX", 0, "").unwrap();
        drop(reader);
        server.join().unwrap();
        // Fora do Gmail, só os cabeçalhos.
        let (stream, server) = fake_server(|r, w| {
            caps(r, w, "");
            let (tag, _) = read(r);
            w.write_all(format!("* 1 EXISTS\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert!(
                cmd.contains("REFERENCES") && !cmd.contains("X-GM-THRID"),
                "{cmd}"
            );
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
        });
        let mut reader = Reader::new(Imap::connect(stream).unwrap(), false).unwrap();
        reader.set_threads(true);
        reader.list("INBOX", 0, "").unwrap();
        drop(reader);
        server.join().unwrap();
    }

    #[test]
    fn tracks_human_replies_only() {
        assert!(automated(b"Auto-Submitted: auto-replied\r\n"));
        assert!(automated(
            b"Content-Type: multipart/report; report-type=delivery-status\r\n"
        ));
        assert!(automated(b"X-Autoreply: yes\r\n"));
        assert!(automated(b"Precedence: Bulk\r\n"));
        assert!(!automated(b"Auto-Submitted: no\r\nSubject: Re: Pedido\r\n"));
        assert_eq!(
            serde_json::from_str::<Summary>("{}").unwrap().automated,
            None
        );
    }

    #[test]
    fn reads_gm_thrid() {
        let header = b"Subject: Re: oi\r\nMessage-ID: <b@x>\r\nIn-Reply-To: <a@x>\r\nReferences: <a@x>\r\n\r\n";
        let r = response(
            "* 1 FETCH (UID 7 X-GM-THRID 1278455344230334865 FLAGS () BODY[HEADER.FIELDS (SUBJECT MESSAGE-ID)] {0} BODY[TEXT]<0> {0})",
            &[header, b""],
        );
        let toks = tokens(&r);
        let s = summary(&fetch_items(&toks).unwrap()).unwrap();
        assert_eq!(s.thread.as_deref(), Some("1278455344230334865"));
        assert_eq!(s.message_id, "<b@x>");
        assert_eq!(s.in_reply_to, "<a@x>");
        assert_eq!(s.references, ["<a@x>"]);
        // Valor que não é número do servidor: ignorado.
        let r = response(
            "* 1 FETCH (UID 7 X-GM-THRID abc FLAGS () BODY[HEADER.FIELDS (SUBJECT)] {0})",
            &[b"Subject: x\r\n\r\n"],
        );
        let toks = tokens(&r);
        assert_eq!(summary(&fetch_items(&toks).unwrap()).unwrap().thread, None);
    }

    #[test]
    fn references_are_limited() {
        let many: String = (0..100)
            .map(|i| format!("<id{i}@exemplo.com.br> "))
            .collect();
        let header = format!("Subject: x\r\nReferences: {many}\r\n\r\n");
        let r = response(
            "* 1 FETCH (UID 7 FLAGS () BODY[HEADER.FIELDS (SUBJECT REFERENCES)] {0})",
            &[header.as_bytes()],
        );
        let toks = tokens(&r);
        let s = summary(&fetch_items(&toks).unwrap()).unwrap();
        // 2 KB lidos, no máximo 40 ids; o resto é ignorado.
        assert!(s.references.len() <= 40, "{}", s.references.len());
        assert_eq!(s.references.len(), 40);
        assert_eq!(s.references[0], "<id0@exemplo.com.br>");
        let short = message_ids(&many[..200], 40);
        assert!(short.len() < 10);
        // Id com espaço ou vazio não entra.
        assert_eq!(message_ids("<a b> <> <c@d>", 5), ["<c@d>"]);
    }

    #[test]
    fn reader_lists_pages_moves_and_deletes() {
        let (stream, server) = fake_server(|r, w| {
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "CAPABILITY");
            w.write_all(format!("* CAPABILITY IMAP4rev1 UIDPLUS\r\n{tag} OK\r\n").as_bytes())
                .unwrap();

            let (tag, cmd) = read(r);
            assert_eq!(cmd, "SELECT \"INBOX\"");
            w.write_all(
                format!("* 120 EXISTS\r\n* OK [UIDVALIDITY 5]\r\n{tag} OK [READ-WRITE]\r\n")
                    .as_bytes(),
            )
            .unwrap();
            let (tag, cmd) = read(r);
            assert!(cmd.starts_with("FETCH 21:70 (UID FLAGS"), "{cmd}");
            let header = b"From: a@x.com\r\nSubject: um\r\n\r\n";
            w.write_all(
                format!(
                    "* 21 FETCH (UID 300 FLAGS () BODY[HEADER.FIELDS (FROM)] {{{}}}\r\n",
                    header.len()
                )
                .as_bytes(),
            )
            .unwrap();
            w.write_all(header).unwrap();
            w.write_all(b" BODY[TEXT]<0> {2}\r\nok)\r\n").unwrap();
            w.write_all(
                b"* 22 FETCH (UID 301 FLAGS (\\Seen) BODY[HEADER.FIELDS (FROM)] {2}\r\n\r\n)\r\n",
            )
            .unwrap();
            // Aviso solto (sem cabeçalho) e marcada para apagar: fora da lista.
            w.write_all(b"* 22 FETCH (UID 301 FLAGS (\\Seen))\r\n")
                .unwrap();
            w.write_all(b"* 23 FETCH (UID 302 FLAGS (\\Deleted) BODY[HEADER.FIELDS (FROM)] {2}\r\n\r\n)\r\n")
                .unwrap();
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();

            // Apagar: busca a Lixeira, COPY + expurgo (sem MOVE).
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "LIST \"\" \"*\"");
            w.write_all(
                format!("* LIST (\\Trash) \"/\" Lixeira\r\n* LIST () \"/\" INBOX\r\n{tag} OK\r\n")
                    .as_bytes(),
            )
            .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID COPY 300,301 \"Lixeira\"");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID STORE 300,301 +FLAGS.SILENT (\\Deleted)");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID EXPUNGE 300,301");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();

            // Na própria Lixeira: apaga de vez.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "SELECT \"Lixeira\"");
            w.write_all(format!("* 1 EXISTS\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID STORE 9 +FLAGS.SILENT (\\Deleted)");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID EXPUNGE 9");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();

            // Busca com acento: CHARSET e literal.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "SELECT \"INBOX\"");
            w.write_all(format!("* 3 EXISTS\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (search_tag, cmd) = read(r);
            assert_eq!(cmd, "UID SEARCH CHARSET UTF-8 TEXT {7}");
            w.write_all(b"+ ok\r\n").unwrap();
            let mut bytes = [0u8; 7];
            std::io::Read::read_exact(r, &mut bytes).unwrap();
            assert_eq!(&bytes, "relató".as_bytes());
            let mut end = String::new();
            r.read_line(&mut end).unwrap();
            w.write_all(format!("* SEARCH 4 8\r\n{search_tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert!(cmd.starts_with("UID FETCH 8,4 (UID"), "{cmd}");
            w.write_all(
                format!("* 2 FETCH (UID 8 BODY[HEADER] {{2}}\r\n\r\n)\r\n* 1 FETCH (UID 4 BODY[HEADER] {{2}}\r\n\r\n)\r\n{tag} OK\r\n").as_bytes(),
            )
            .unwrap();

            // Mensagem inteira.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID FETCH 8 (UID FLAGS BODY.PEEK[])");
            w.write_all(b"* 2 FETCH (UID 8 FLAGS (\\Seen) BODY[] {4}\r\nabcd)\r\n")
                .unwrap();
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
        });
        let imap = Imap::connect(stream).unwrap();
        let mut reader = Reader::new(imap, false).unwrap();
        let page = reader.list("INBOX", 1, "").unwrap();
        assert_eq!(page.total, 120);
        assert_eq!(
            page.messages.iter().map(|m| m.uid).collect::<Vec<_>>(),
            vec![301, 300]
        );
        assert_eq!(page.messages[1].subject, "um");
        assert_eq!(page.messages[1].preview, "ok");
        assert!(page.messages[0].seen);

        reader.delete("INBOX", &[301, 300]).unwrap();
        reader.delete("Lixeira", &[9]).unwrap();

        let page = reader.list("INBOX", 0, "relató").unwrap();
        assert_eq!(page.total, 2);
        assert_eq!(
            page.messages.iter().map(|m| m.uid).collect::<Vec<_>>(),
            vec![8, 4]
        );

        let (raw, seen, flagged, receipt_done) = reader.fetch_raw("INBOX", 8, false).unwrap();
        assert_eq!(raw, b"abcd");
        assert!(seen && !flagged && !receipt_done);
        drop(reader);
        server.join().unwrap();
    }

    #[test]
    fn flags_are_checked() {
        let (stream, server) = fake_server(|r, w| {
            let (tag, _) = read(r);
            w.write_all(format!("* CAPABILITY IMAP4rev1 MOVE\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, _) = read(r);
            w.write_all(format!("* 2 EXISTS\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID STORE 1,2 -FLAGS.SILENT (\\Seen \\Flagged)");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID MOVE 2 \"Arquivo\"");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            let (_, cmd) = read(r);
            assert_eq!(cmd, "APPEND \"Enviados\" (\\Seen) {5}");
            w.write_all(b"+ ok\r\n").unwrap();
            let mut bytes = [0u8; 5];
            std::io::Read::read_exact(r, &mut bytes).unwrap();
            assert_eq!(&bytes, b"Hello");
            let mut end = String::new();
            r.read_line(&mut end).unwrap();
            w.write_all(b"p5 OK\r\n").unwrap();
        });
        let imap = Imap::connect(stream).unwrap();
        let mut reader = Reader::new(imap, false).unwrap();
        reader
            .set_flags("INBOX", &[2, 1], &["\\Seen", "\\Flagged"], false)
            .unwrap();
        assert!(reader
            .set_flags("INBOX", &[1], &["\\Seen) (x"], true)
            .is_err());
        reader.move_to("INBOX", &[2], "Arquivo").unwrap();
        reader.append("Enviados", b"Hello").unwrap();
        assert!(reader.move_to("INBOX", &[1], "a\r\nb").is_err());
        drop(reader);
        server.join().unwrap();
    }

    fn reply_mail(from: &str, extra: &str) -> Vec<u8> {
        format!(
            "From: {from}\r\nTo: eu@x.com\r\nSubject: Re: Proposta\r\nDate: Tue, 01 Dec 2026 12:00:00 +0000\r\nMessage-ID: <r-{from}>\r\n{extra}\r\noi\r\n"
        )
        .into_bytes()
    }

    fn reminder_server(inbox: &[Vec<u8>]) -> crate::fake_imap::FakeImap {
        use crate::fake_imap::{FakeFolder, FakeImap};
        let sent = |id: &str, subject: &str| {
            format!("From: eu@x.com\r\nTo: Ana <ana@y.com>\r\nSubject: {subject}\r\nDate: Tue, 01 Dec 2026 10:00:00 +0000\r\nMessage-ID: {id}\r\n\r\noi\r\n").into_bytes()
        };
        let mut entry = FakeFolder::new("INBOX", 1);
        for raw in inbox {
            entry.add(raw.clone(), &[]);
        }
        let mut out = FakeFolder::new("Sent", 1).special("\\Sent");
        out.add(sent("<velho@x.com>", "Outra"), &["\\Seen"]);
        out.add(sent("<meu@x.com>", "Proposta"), &["\\Seen"]);
        FakeImap::start(vec![
            entry,
            out,
            FakeFolder::new("Arquivo", 1).special("\\Archive"),
        ])
    }

    #[test]
    fn sent_copy_is_found_by_id_or_by_the_only_match() {
        let server = reminder_server(&[]);
        let mut r = server.reader(false);
        let found = r.find_sent("<meu@x.com>", None).unwrap().unwrap();
        assert_eq!((found.folder.as_str(), found.uid), ("Sent", 2));
        assert!(found.validity > 0);
        assert_eq!(found.message_id, "<meu@x.com>");
        // O servidor trocou o identificador.
        let since = 1_796_119_200; // 2026-12-01 10:00 UTC
        assert_eq!(r.find_sent("<sumiu@x.com>", None).unwrap(), None);
        let loose = |subject, to, since| Some((subject, to, since));
        let found = r
            .find_sent("<sumiu@x.com>", loose("Proposta", "ANA@y.com", since))
            .unwrap()
            .unwrap();
        assert_eq!((found.uid, found.message_id.as_str()), (2, "<meu@x.com>"));
        for other in [
            loose("Proposta 2", "ana@y.com", since),
            loose("Proposta", "bia@y.com", since),
            loose("Proposta", "ana@y.com", since + 1),
        ] {
            assert_eq!(r.find_sent("<sumiu@x.com>", other).unwrap(), None);
        }
    }

    #[test]
    fn only_a_real_reply_answers_the_reminder() {
        let own = ["eu@x.com".to_owned(), "vendas@x.com".to_owned()];
        let re = "In-Reply-To: <meu@x.com>\r\n";
        let ignored = [
            reply_mail("ana@y.com", "In-Reply-To: <outro@x.com>\r\n"),
            reply_mail("ana@y.com", ""),
            reply_mail("EU@x.com", re),
            reply_mail("vendas@x.com", re),
            reply_mail("no-reply@y.com", re),
            reply_mail(
                "ana@y.com",
                &format!("{re}Auto-Submitted: auto-replied\r\n"),
            ),
            reply_mail(
                "robo@y.com",
                &format!("{re}Content-Type: multipart/report; boundary=b\r\n"),
            ),
        ];
        let sent = SentRef {
            folder: "Sent".into(),
            uid: 2,
            validity: 1,
            message_id: "<meu@x.com>".into(),
        };
        let server = reminder_server(&ignored);
        assert!(!server.reader(false).answered(&sent, &own).unwrap());
        // Fora do escritório, sem cabeçalho que o diga.
        assert!(looks_automatic("ana@y.com", "Resposta automática: férias"));
        assert!(!looks_automatic("ana@y.com", "Re: Proposta"));

        // Resposta direta e resposta mais adiante na conversa.
        for extra in [
            re,
            "In-Reply-To: <r1@y.com>\r\nReferences: <meu@x.com> <r1@y.com>\r\n",
        ] {
            let server = reminder_server(&[reply_mail("ana@y.com", extra)]);
            assert!(server.reader(false).answered(&sent, &own).unwrap());
        }
        // Já arquivada.
        let server = reminder_server(&[]);
        server
            .state()
            .folder_mut("Arquivo")
            .unwrap()
            .add(reply_mail("ana@y.com", re), &[]);
        assert!(server.reader(false).answered(&sent, &own).unwrap());
        // Identificador que quebraria o comando não vai ao servidor.
        let bad = SentRef {
            message_id: "<a\" b>".into(),
            ..sent
        };
        assert!(!server.reader(false).answered(&bad, &own).unwrap());
    }

    #[test]
    fn draft_images_go_back_to_the_text() {
        let raw = concat!(
            "From: eu@x.com\r\nX-Papeo-Remind: 3\r\nMIME-Version: 1.0\r\n",
            "Content-Type: multipart/related; boundary=b\r\n\r\n",
            "--b\r\nContent-Type: text/html\r\n\r\n<p>a<img src=\"cid:Um@papeo\" width=\"9\"><img src=\"https://x/r.png\"></p>\r\n",
            "--b\r\nContent-Type: image/png\r\nContent-ID: <um@papeo>\r\nContent-Disposition: inline\r\nContent-Transfer-Encoding: base64\r\n\r\nAAAA\r\n",
            "--b\r\nContent-Type: image/png; name=solta.png\r\nContent-ID: <dois@papeo>\r\nContent-Disposition: attachment; filename=solta.png\r\nContent-Transfer-Encoding: base64\r\n\r\nAAAA\r\n",
            "--b--\r\n"
        );
        let v = draft_view(raw.as_bytes()).unwrap();
        let html = v.html.unwrap();
        assert!(
            html.contains("src=\"data:image/png;base64,AAAA\"") && html.contains("width=\"9\""),
            "{html}"
        );
        assert!(!html.contains("https:") && !html.contains("cid:"), "{html}");
        // A que não está no texto continua anexo.
        assert_eq!(v.attachments.len(), 1);
        assert_eq!(v.attachments[0].0, "solta.png");
        assert_eq!(v.remind_days, Some(3));
        let v = draft_view(b"X-Papeo-Remind: 900\r\n\r\noi").unwrap();
        assert_eq!(v.remind_days, None);
    }

    #[test]
    fn draft_is_saved_before_old_versions_go() {
        let (stream, server) = fake_server(|r, w| {
            let (tag, _) = read(r);
            w.write_all(format!("* CAPABILITY IMAP4rev1 UIDPLUS\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "SELECT \"Rascunhos\"");
            w.write_all(format!("* 1 EXISTS\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(
                cmd,
                "UID SEARCH HEADER Message-ID \"<papeo-draft-1@papeo.draft>\""
            );
            w.write_all(format!("* SEARCH 7\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            // A versão nova entra antes de a antiga sair.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "APPEND \"Rascunhos\" (\\Seen \\Draft) {2}");
            w.write_all(b"+ ok\r\n").unwrap();
            let mut bytes = [0u8; 2];
            std::io::Read::read_exact(r, &mut bytes).unwrap();
            assert_eq!(&bytes, b"v2");
            let mut end = String::new();
            r.read_line(&mut end).unwrap();
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID STORE 7 +FLAGS.SILENT (\\Deleted)");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID EXPUNGE 7");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            // Descartar sem versões salvas: só procura.
            let (tag, cmd) = read(r);
            assert_eq!(
                cmd,
                "UID SEARCH HEADER Message-ID \"<papeo-draft-2@papeo.draft>\""
            );
            w.write_all(format!("* SEARCH\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
        });
        let imap = Imap::connect(stream).unwrap();
        let mut reader = Reader::new(imap, false).unwrap();
        reader
            .save_draft("Rascunhos", b"v2", "<papeo-draft-1@papeo.draft>")
            .unwrap();
        reader
            .discard_drafts("Rascunhos", "<papeo-draft-2@papeo.draft>")
            .unwrap();
        // Identificador com aspas ou espaço não vai para o servidor.
        assert!(reader.discard_drafts("Rascunhos", "a\" b").is_err());
        drop(reader);
        server.join().unwrap();
    }

    #[test]
    fn draft_view_reads_what_the_editor_needs() {
        let raw = "From: eu@x.com\r\nTo: \"Silva, Ana\" <ana@x.com>, bia@x.com\r\nBcc: Chefe <c@x.com>\r\nSubject: Re: oi\r\nMessage-ID: <papeo-draft-9@papeo.draft>\r\nIn-Reply-To: <orig@x.com>\r\nReferences: <a@x.com> <orig@x.com>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nTexto\r\n--b\r\nContent-Type: application/pdf; name=a.pdf\r\nContent-Disposition: attachment; filename=a.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0=\r\n--b--\r\n";
        let v = draft_view(raw.as_bytes()).unwrap();
        assert_eq!(
            v.to,
            [
                "\"Silva Ana\" <ana@x.com>".replace("Silva Ana", "Silva, Ana"),
                "bia@x.com".into()
            ]
        );
        assert_eq!(v.bcc, ["Chefe <c@x.com>"]);
        assert_eq!(v.subject, "Re: oi");
        assert_eq!(v.text.trim(), "Texto");
        assert_eq!(v.message_id, "papeo-draft-9@papeo.draft");
        assert_eq!(v.in_reply_to.as_deref(), Some("orig@x.com"));
        assert_eq!(v.references, ["a@x.com", "orig@x.com"]);
        assert_eq!(v.attachments.len(), 1);
        assert_eq!(v.attachments[0].0, "a.pdf");
        assert_eq!(v.attachments[0].2, b"%PDF-");
        // Endereço incompleto guardado pelo Papeo volta ao campo dele.
        let enc = encode_unparsed(&["ana@".into(), "Zé <".into()]);
        let raw = format!("From: eu@x.com\r\n{UNPARSED_BCC}: {enc}\r\nSubject: x\r\n\r\noi\r\n");
        let v = draft_view(raw.as_bytes()).unwrap();
        assert_eq!(v.bcc, ["ana@", "Zé <"]);
        assert!(v.to.is_empty());
        // Valor longo: quebrado em pedaços (e dobrado em linhas) volta igual.
        let many: Vec<String> = (0..40).map(|i| format!("pessoa{i}@")).collect();
        let enc = encode_unparsed(&many);
        assert!(enc.split(' ').all(|c| c.len() <= 76));
        let folded = enc.replace(' ', "\r\n ");
        let raw = format!("From: eu@x.com\r\n{UNPARSED_TO}: {folded}\r\n\r\noi\r\n");
        assert_eq!(draft_view(raw.as_bytes()).unwrap().to, many);
    }

    /// Relatório de entrega como os servidores mandam (RFC 3464).
    fn report(status: &str) -> Vec<u8> {
        format!(
            "From: postmaster@exemplo.test\r\nTo: ana@exemplo.test\r\nSubject: Delivery Status\r\n\
             MIME-Version: 1.0\r\n\
             Content-Type: multipart/report; report-type=delivery-status; boundary=\"b1\"\r\n\r\n\
             --b1\r\nContent-Type: text/plain\r\n\r\nYour message was processed.\r\n\
             --b1\r\nContent-Type: message/delivery-status\r\n\r\n{status}\r\n\
             --b1\r\nContent-Type: text/rfc822-headers\r\n\r\nSubject: oi\r\n\r\n--b1--\r\n"
        )
        .into_bytes()
    }

    #[test]
    fn delivery_report_is_read_per_recipient() {
        let status = "Reporting-MTA: dns; mx.exemplo.test\r\nOriginal-Envelope-Id: abc\r\n\r\n\
            Final-Recipient: rfc822; bia@exemplo.test\r\nAction: delivered\r\nStatus: 2.0.0\r\n\r\n\
            Original-Recipient: rfc822;carla@exemplo.test\r\nFinal-Recipient: RFC822; c@outro.test\r\n\
            Action: Relayed (to a server)\r\nStatus: 2.0.0\r\n\r\n\
            Final-Recipient: rfc822; dani@exemplo.test\r\nAction: failed\r\nStatus: 5.1.1\r\n\
            Diagnostic-Code: smtp; 550 5.1.1 User\r\n unknown\u{7}\r\n\r\n\
            Final-Recipient: rfc822; eva@exemplo.test\r\nAction: inventada\r\n\r\n\
            Action: delayed\r\nStatus: 4.4.1\r\n\r\n\
            Final-Recipient: rfc822;\r\nAction: delayed\r\n\r\n\
            Final-Recipient: rfc822; sua conta foi bloqueada, acesse x@y.test\r\nAction: failed\r\n\r\n\
            Final-Recipient: rfc822; sem-arroba\r\nAction: failed\r\n\r\n\
            Final-Recipient: rfc822; lista@exemplo.test\r\nAction: expanded\r\nStatus: 2.0.0\r\n\r\n\
            Final-Recipient: rfc822; fa\u{202E}bio@exemplo.test\r\nAction: delayed\r\nStatus: 4.4.1\r\n\
            Diagnostic-Code: smtp; 451 \u{2066}tente\u{2069} depois\r\n";
        let view = message_view(1, &report(status));
        let lines: Vec<(&str, &str, &str, &str)> = view
            .delivery
            .iter()
            .map(|l| {
                (
                    l.recipient.as_str(),
                    l.action.as_str(),
                    l.status.as_str(),
                    l.detail.as_str(),
                )
            })
            .collect();
        assert_eq!(
            lines,
            [
                ("bia@exemplo.test", "delivered", "2.0.0", ""),
                // O endereço que a pessoa escreveu, não o do repasse.
                ("carla@exemplo.test", "relayed", "2.0.0", ""),
                (
                    "dani@exemplo.test",
                    "failed",
                    "5.1.1",
                    "550 5.1.1 User unknown"
                ),
                ("lista@exemplo.test", "expanded", "2.0.0", ""),
                // Sem as marcas que mudam a ordem do texto.
                ("fabio@exemplo.test", "delayed", "4.4.1", "451 tente depois"),
            ]
        );
        // O texto do relatório continua lá.
        assert!(
            view.text.contains("Your message was processed."),
            "{}",
            view.text
        );
        // Volta igual da cópia guardada; cópia de antes do campo abre sem ele.
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(json["delivery"][0]["recipient"], "bia@exemplo.test");
        assert_eq!(serde_json::from_value::<MessageView>(json).unwrap(), view);
        let old: MessageView = serde_json::from_str(r#"{"uid":3,"subject":"s"}"#).unwrap();
        assert!(old.delivery.is_empty());
    }

    #[test]
    fn delivery_report_has_limits_and_is_not_guessed() {
        // Mensagem comum que só cita os campos não é relatório.
        let plain = b"From: a@x.com\r\nSubject: s\r\n\r\nFinal-Recipient: rfc822; b@x.com\r\nAction: delivered\r\n";
        assert!(message_view(1, plain).delivery.is_empty());
        let json = serde_json::to_value(message_view(1, plain)).unwrap();
        assert!(json.get("delivery").is_none(), "{json}");
        // Relatório sem a parte de situação, ou vazio.
        assert!(message_view(1, &report("")).delivery.is_empty());
        // No máximo 20 destinatários, com os campos cortados.
        let many: String = (0..40)
            .map(|i| {
                format!(
                    "Final-Recipient: rfc822; p{i}@{}.test\r\nAction: failed\r\nStatus: 5.0.0\r\nDiagnostic-Code: smtp; {}\r\n\r\n",
                    "x".repeat(300),
                    "motivo ".repeat(80)
                )
            })
            .collect();
        let lines =
            message_view(1, &report(&format!("Reporting-MTA: dns; mx\r\n\r\n{many}"))).delivery;
        assert_eq!(lines.len(), DELIVERY_MAX);
        // Cortado em 200, com a reticência.
        assert!(lines
            .iter()
            .all(|l| l.recipient.chars().count() == DELIVERY_FIELD_MAX + 1
                && l.detail.chars().count() <= DELIVERY_FIELD_MAX + 1
                && l.detail.ends_with('…')));
        // Só fim de linha `\n` também é lido.
        let unix = delivery_status(
            b"Reporting-MTA: dns; mx\n\nFinal-Recipient: rfc822; z@x.com\nAction: delivered\n",
        );
        assert_eq!(unix.len(), 1);
        assert_eq!(unix[0].recipient, "z@x.com");
    }

    #[test]
    fn delivery_choice_comes_back_from_the_draft() {
        let raw = format!("From: eu@x.com\r\n{DELIVERY_HEADER}: 1\r\nSubject: s\r\n\r\noi\r\n");
        assert!(draft_view(raw.as_bytes()).unwrap().delivery);
        assert!(
            !draft_view(b"From: eu@x.com\r\nSubject: s\r\n\r\noi\r\n")
                .unwrap()
                .delivery
        );
    }

    #[test]
    fn receipt_request_is_a_single_plain_address() {
        assert_eq!(receipt_address("ana@x.com").as_deref(), Some("ana@x.com"));
        assert_eq!(
            receipt_address(" Ana Lima <ana.lima+1@mail.x.com> ").as_deref(),
            Some("ana.lima+1@mail.x.com")
        );
        assert_eq!(
            receipt_address("\"Lima, Ana\" <ana@x.com>").as_deref(),
            Some("ana@x.com")
        );
        // Mais de um endereço, grupo, quebra de linha ou forma estranha:
        // ninguém é perguntado.
        for bad in [
            "",
            "ana@x.com, bia@x.com",
            "Ana <ana@x.com>, Bia <bia@x.com>",
            "Lima, Ana <ana@x.com>",
            "grupo: ana@x.com;",
            "ana@x.com\r\nBcc: bia@x.com",
            "ana@x.com (Ana)",
            "<ana@x.com> sobra",
            "\"Ana <ana@x.com>",
            "ana@localhost",
            "ana@x..com",
            "ana lima@x.com",
            "@x.com",
            "aná@x.com",
            "<<ana@x.com>>",
        ] {
            assert_eq!(receipt_address(bad), None, "{bad:?}");
        }
        // Lido da mensagem (cabeçalho dobrado, maiúsculas à vontade).
        let v = message_view(
            1,
            b"From: a@x.com\r\ndisposition-notification-to: Chefe\r\n <chefe@x.com>\r\n\r\noi",
        );
        assert_eq!(v.receipt_to.as_deref(), Some("chefe@x.com"));
        assert!(message_view(1, b"From: a@x.com\r\n\r\noi")
            .receipt_to
            .is_none());
        // Cabeçalho repetido (dois destinos) e confirmação que pede
        // confirmação: ninguém é perguntado.
        let twice = b"From: a@x.com\r\nDisposition-Notification-To: a@x.com\r\nSubject: oi\r\nDisposition-Notification-To:\r\n b@y.com\r\n\r\noi";
        assert_eq!(receipt_request(twice), None);
        assert_eq!(message_view(1, twice).receipt_to, None);
        assert!(receipt_report(twice, "eu@y.com").is_none());
        let report = b"From: a@x.com\r\nDisposition-Notification-To: a@x.com\r\nContent-Type: Multipart/Report;\r\n report-type=disposition-notification; boundary=b\r\n\r\n--b--";
        assert_eq!(receipt_request(report), None);
        // A cópia guardada (JSON) só leva o campo quando ele existe.
        assert!(!serde_json::to_string(&MessageView::default())
            .unwrap()
            .contains("receiptTo"));
        // Rascunho: a escolha volta ao editor.
        let draft = b"From: eu@x.com\r\nDisposition-Notification-To: eu@x.com\r\n\r\noi\r\n";
        assert!(draft_view(draft).unwrap().receipt);
        assert!(!draft_view(b"From: eu@x.com\r\n\r\noi\r\n").unwrap().receipt);
    }

    #[test]
    fn receipt_report_follows_the_standard() {
        use base64::Engine;
        let header = "From: Chefe <chefe@x.com>\r\nSubject: =?utf-8?q?Reuni=C3=A3o?=\r\nMessage-ID: <abc@x.com>\r\nDisposition-Notification-To: chefe@x.com\r\n\r\n";
        let r = receipt_report(header.as_bytes(), " eu@y.com ").unwrap();
        assert_eq!(r.to, "chefe@x.com");
        assert_eq!(r.subject, "Lida: Reunião");
        assert_eq!(r.message_id.as_deref(), Some("<abc@x.com>"));
        let boundary = r
            .content_type
            .strip_prefix("multipart/report; report-type=disposition-notification; boundary=\"")
            .and_then(|b| b.strip_suffix('"'))
            .unwrap();
        let body = r.body.clone();
        // 7bit: só ASCII, linhas curtas, sempre CRLF.
        assert!(body.is_ascii());
        assert!(body
            .split("\r\n")
            .all(|l| l.len() <= 76 && !l.contains('\n')));
        let parts: Vec<&str> = body.split(&format!("--{boundary}")).collect();
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0], "");
        assert_eq!(parts[3], "--\r\n");
        let (head, text) = parts[1].split_once("\r\n\r\n").unwrap();
        assert_eq!(
            head,
            "\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64"
        );
        let text = base64::engine::general_purpose::STANDARD
            .decode(text.replace("\r\n", ""))
            .unwrap();
        let text = String::from_utf8(text).unwrap();
        assert!(text.contains("\"Reunião\""), "{text}");
        assert!(text.contains("eu@y.com"), "{text}");
        assert_eq!(
            parts[2],
            "\r\nContent-Type: message/disposition-notification\r\n\r\nReporting-UA: Papeo\r\nFinal-Recipient: rfc822;eu@y.com\r\nOriginal-Message-ID: <abc@x.com>\r\nDisposition: manual-action/MDN-sent-manually; displayed\r\n\r\n"
        );
        // Assunto e identificador hostis não viram linhas do relatório.
        let header = "From: a@x.com\r\nSubject: =?utf-8?b?b2kNCkRpc3Bvc2l0aW9uOiB4?=\r\nMessage-ID: <a b@x.com>\r\nDisposition-Notification-To: <a@x.com>\r\n\r\n";
        let r = receipt_report(header.as_bytes(), "eu@y.com").unwrap();
        assert!(!r.subject.contains(['\r', '\n']), "{:?}", r.subject);
        assert_eq!(r.message_id, None);
        let body = r.body;
        assert!(!body.contains("Original-Message-ID"));
        assert_eq!(body.matches("Disposition:").count(), 1);
        // Sem pedido, com pedido inválido ou com a conta fora do padrão: nada.
        assert!(receipt_report(b"From: a@x.com\r\nSubject: oi\r\n\r\n", "eu@y.com").is_none());
        assert!(receipt_report(
            b"From: a@x.com\r\nDisposition-Notification-To: a@x.com, b@x.com\r\n\r\n",
            "eu@y.com"
        )
        .is_none());
        assert!(receipt_report(
            b"From: a@x.com\r\nDisposition-Notification-To: a@x.com\r\n\r\n",
            "eu@y.com\r\nX: 1"
        )
        .is_none());
    }

    #[test]
    fn receipt_mark_is_read_and_written() {
        let (stream, server) = fake_server(|r, w| {
            caps(r, w, "UIDPLUS");
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "SELECT \"INBOX\"");
            w.write_all(format!("* 2 EXISTS\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let pedido = "From: a@x.com\r\nDisposition-Notification-To: a@x.com\r\n\r\n";
            // Ainda não respondida.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID FETCH 5 (UID FLAGS BODY.PEEK[HEADER])");
            w.write_all(
                format!(
                    "* 1 FETCH (UID 5 FLAGS (\\Seen) BODY[HEADER] {{{}}}\r\n{pedido})\r\n{tag} OK\r\n",
                    pedido.len()
                )
                .as_bytes(),
            )
            .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID STORE 5 +FLAGS.SILENT ($MDNSent)");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            // Respondida: a mensagem abre sem o pedido.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID FETCH 5 (UID FLAGS BODY.PEEK[HEADER])");
            w.write_all(
                format!(
                    "* 1 FETCH (UID 5 FLAGS (\\Seen $mdnsent) BODY[HEADER] {{{}}}\r\n{pedido})\r\n{tag} OK\r\n",
                    pedido.len()
                )
                .as_bytes(),
            )
            .unwrap();
            let raw = format!("{pedido}oi");
            for flags in ["\\Seen", "\\Seen $MDNSent"] {
                let (tag, cmd) = read(r);
                assert_eq!(cmd, "UID FETCH 5 (UID FLAGS BODY.PEEK[])");
                w.write_all(
                    format!(
                        "* 1 FETCH (UID 5 FLAGS ({flags}) BODY[] {{{}}}\r\n{raw})\r\n{tag} OK\r\n",
                        raw.len()
                    )
                    .as_bytes(),
                )
                .unwrap();
            }
            // Servidor que não guarda a marca: o erro chega a quem chamou.
            let (tag, _) = read(r);
            w.write_all(format!("{tag} NO sem palavras-chave\r\n").as_bytes())
                .unwrap();
        });
        let imap = Imap::connect(stream).unwrap();
        let mut reader = Reader::new(imap, false).unwrap();
        let (header, done) = reader.receipt_header("INBOX", 5).unwrap();
        assert!(!done);
        assert!(receipt_report(&header, "eu@y.com").is_some());
        reader.mark_receipt("INBOX", 5).unwrap();
        assert!(reader.receipt_header("INBOX", 5).unwrap().1);
        let open = reader.open_message("INBOX", 5, false, Some(10)).unwrap();
        assert_eq!(open.view.receipt_to.as_deref(), Some("a@x.com"));
        let open = reader.open_message("INBOX", 5, false, Some(10)).unwrap();
        assert_eq!(open.view.receipt_to, None);
        assert!(reader.mark_receipt("INBOX", 5).is_err());
        drop(reader);
        server.join().unwrap();
    }

    #[test]
    fn foreign_draft_is_only_discarded_if_still_there() {
        let (stream, server) = fake_server(|r, w| {
            let (tag, _) = read(r);
            w.write_all(format!("* CAPABILITY IMAP4rev1 UIDPLUS\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "SELECT \"Drafts\"");
            w.write_all(format!("* 3 EXISTS\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            // O UID 4 virou outra mensagem: não apaga.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID SEARCH UID 4 HEADER Message-ID \"abc@x.com\"");
            w.write_all(format!("* SEARCH\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            // Sem Message-ID: só se ainda estiver marcado como rascunho.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID SEARCH UID 5 DRAFT");
            w.write_all(format!("* SEARCH 5\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID STORE 5 +FLAGS.SILENT (\\Deleted)");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID EXPUNGE 5");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
        });
        let imap = Imap::connect(stream).unwrap();
        let mut reader = Reader::new(imap, false).unwrap();
        reader.discard_checked("Drafts", 4, "abc@x.com").unwrap();
        reader.discard_checked("Drafts", 5, "").unwrap();
        drop(reader);
        server.join().unwrap();
    }

    /// Pasta recriada (UIDVALIDITY 8 → 9) entre a lista e a ação: a ação
    /// da lista antiga não chega ao servidor; a da lista nova, sim. Lista
    /// sem geração (guardada antes do campo) também não age.
    #[test]
    fn action_from_an_old_generation_is_not_sent() {
        let (stream, server) = fake_server(|r, w| {
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "CAPABILITY");
            w.write_all(format!("* CAPABILITY IMAP4rev1 UIDPLUS MOVE\r\n{tag} OK\r\n").as_bytes())
                .unwrap();
            // Três conferências (geração antiga, sem geração, a atual):
            // cada uma abre a pasta de novo.
            for _ in 0..3 {
                let (tag, cmd) = read(r);
                assert_eq!(cmd, "SELECT \"INBOX\"");
                w.write_all(
                    format!("* 3 EXISTS\r\n* OK [UIDVALIDITY 9] ok\r\n{tag} OK\r\n").as_bytes(),
                )
                .unwrap();
            }
            // Só a da geração atual chega aqui.
            let (tag, cmd) = read(r);
            assert_eq!(cmd, "UID STORE 7 +FLAGS.SILENT (\\Deleted)");
            w.write_all(format!("{tag} OK\r\n").as_bytes()).unwrap();
        });
        let imap = Imap::connect(stream).unwrap();
        let mut reader = Reader::new(imap, false).unwrap();
        assert!(matches!(
            reader.check_validity("INBOX", Some(8), true),
            Err(ImapError::Stale)
        ));
        assert!(matches!(
            reader.check_validity("INBOX", None, true),
            Err(ImapError::Stale)
        ));
        reader.check_validity("INBOX", Some(9), true).unwrap();
        reader
            .set_flags("INBOX", &[7], &["\\Deleted"], true)
            .unwrap();
        drop(reader);
        server.join().unwrap();
    }

    /// Encaminhar com rede: os anexos vêm da original, numa só busca
    /// (spec 42, R27).
    #[test]
    fn forward_takes_attachments_from_server() {
        let raw = b"From: a@x\r\nSubject: s\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\noi\r\n--b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=boleto.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERg==\r\n--b\r\nContent-Type: text/csv\r\nContent-Disposition: attachment; filename=lista.csv\r\n\r\na,b\r\n--b--\r\n";
        let mut calls = 0;
        let parts = forward_parts(
            &[0, 1, 0, 9],
            1024,
            |_| None,
            |missing| {
                calls += 1;
                assert_eq!(missing, &[0, 1, 9]);
                Ok(missing.iter().map(|&i| attachment(raw, i)).collect())
            },
        );
        assert_eq!(calls, 1);
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], (0, Ok(("boleto.pdf".into(), b"%PDF".to_vec()))));
        assert_eq!(parts[1].1.as_ref().unwrap().0, "lista.csv");
        assert_eq!(parts[2], (9, Err(ForwardMissing::NotFound)));
    }

    /// Sem rede: o guardado vai; o que não está guardado fica indisponível
    /// com o erro, sem impedir os demais (spec 42, R28).
    #[test]
    fn forward_offline_keeps_stored_and_marks_missing() {
        let parts = forward_parts(
            &[0, 1, 2],
            1024,
            |i| (i == 1).then(|| ("foto.jpg".to_owned(), vec![1, 2, 3])),
            |missing| {
                assert_eq!(missing, &[0, 2]);
                Err("papeo-offline:Sem conexão".into())
            },
        );
        assert_eq!(parts[1], (1, Ok(("foto.jpg".into(), vec![1, 2, 3]))));
        for i in [0, 2] {
            assert_eq!(
                parts[i].1,
                Err(ForwardMissing::Failed("papeo-offline:Sem conexão".into()))
            );
        }
        // Tudo guardado: o servidor nem é chamado.
        let all = forward_parts(
            &[1],
            1024,
            |_| Some(("a".into(), vec![0])),
            |_| panic!("não devia buscar"),
        );
        assert!(all[0].1.is_ok());
    }

    /// O limite do editor vale na ordem da mensagem (spec 42, R27).
    /// Baixo (c) da revisão: mensagem enorme não é baixada para encaminhar;
    /// re-checagem R1: um anexo grande não pedido (55 MB no servidor) não
    /// impede encaminhar o pequeno.
    #[test]
    fn forward_fetch_is_cut_by_message_size() {
        assert!(forward_fetch_fits(1024));
        assert!(forward_fetch_fits(55 * 1024 * 1024));
        assert!(forward_fetch_fits(FORWARD_FETCH_MAX_BYTES));
        assert!(!forward_fetch_fits(FORWARD_FETCH_MAX_BYTES + 1));
    }

    #[test]
    fn forward_respects_the_editor_limit() {
        let sizes = [6usize, 5, 4];
        let parts = forward_parts(
            &[0, 1, 2],
            10,
            |i| Some((format!("f{i}"), vec![0; sizes[i as usize]])),
            |_| Ok(Vec::new()),
        );
        assert!(parts[0].1.is_ok());
        assert_eq!(parts[1].1, Err(ForwardMissing::TooBig));
        assert!(parts[2].1.is_ok());
        let many: Vec<u32> = (0..100).collect();
        let parts = forward_parts(
            &many,
            u64::MAX,
            |_| Some(("x".into(), vec![])),
            |_| Ok(vec![]),
        );
        assert_eq!(parts.len(), FORWARD_MAX_PARTS);
    }
}
