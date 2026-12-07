//! Arquivos do Nextcloud (spec 51), parte pura: caminhos conferidos, os
//! pedidos e as respostas da WebDAV (`PROPFIND`, `SEARCH`, `REPORT`), os
//! compartilhados comigo (OCS) e a configuração do cliente oficial do
//! Nextcloud (só leitura) com a escolha entre o arquivo local e o servidor.
//! A rede fica no app (`src-tauri/src/cloud.rs`).

use quick_xml::escape::{escape, resolve_predefined_entity};
use quick_xml::events::{BytesRef, Event};
use quick_xml::NsReader;
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Itens lidos de uma resposta, no máximo (pasta enorme não trava a tela).
pub const MAX_ENTRIES: usize = 5000;
/// Resultados da busca no servidor.
pub const SEARCH_LIMIT: usize = 200;
/// Espaço livre que precisa sobrar depois de um download (spec 51, P3).
pub const FREE_MARGIN: u64 = 1024 * 1024 * 1024;

const DAV: &str = "DAV:";
const OC: &str = "http://owncloud.org/ns";
const NC: &str = "http://nextcloud.org/ns";

/// Um arquivo ou pasta do Nextcloud. `path` é relativo à pasta da pessoa,
/// sem barra no começo nem no fim (`""` é a raiz).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub path: String,
    pub name: String,
    pub dir: bool,
    /// Bytes (nas pastas, o total do conteúdo quando o servidor informa).
    pub size: u64,
    /// Modificação, segundos Unix (0 = desconhecida).
    pub modified: i64,
    pub etag: String,
    /// Id numérico do arquivo no servidor (miniatura, link).
    pub file_id: String,
    pub mime: String,
    pub favorite: bool,
    /// Compartilhado pela pessoa ou com ela.
    pub shared: bool,
    pub has_preview: bool,
    /// Pasta com criptografia de ponta a ponta (conteúdo não abre, R30).
    pub encrypted: bool,
}

// ---------------------------------------------------------------------------
// Caminhos

/// Caminho conferido e normalizado (R27): sem barras no começo e no fim,
/// sem pedaços vazios, `.`, `..`, barra invertida ou caracteres de
/// controle. `""` é a raiz. `None` = recusado.
pub fn clean_path(path: &str) -> Option<String> {
    if path.len() > 4096 || path.contains('\\') || path.chars().any(char::is_control) {
        return None;
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" => continue,
            "." | ".." => return None,
            p if p.len() > 255 => return None,
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

/// Nome de um item (o último pedaço do caminho).
pub fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Pasta de cima (`""` na raiz).
pub fn parent_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(p, _)| p)
}

/// Nome de arquivo ou pasta novo (enviar, criar, renomear): sem barra,
/// barra invertida, controle, `.`/`..` e até 255 bytes. `None` = recusado.
pub fn clean_name(name: &str) -> Option<String> {
    let name = name.trim();
    let ok = !name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|c| c == '/' || c == '\\' || c.is_control());
    ok.then(|| name.to_owned())
}

/// `pasta` + `nome` (`""` é a raiz).
pub fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// Nome com sufixo antes da extensão: `relatório.pdf` → `relatório (2).pdf`
/// (spec 51, R13 "manter os dois").
pub fn numbered(name: &str, n: u32) -> String {
    with_suffix(name, &format!(" ({n})"))
}

/// Nome da cópia salva quando o arquivo mudou no servidor (spec 51, R20):
/// `plano.xlsx` → `plano (cópia do Papeo 2026-12-07 10-30).xlsx`.
pub fn conflict_name(name: &str, stamp: &str) -> String {
    with_suffix(name, &format!(" (cópia do Papeo {stamp})"))
}

fn with_suffix(name: &str, suffix: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && !ext.contains(' ') => {
            format!("{stem}{suffix}.{ext}")
        }
        _ => format!("{name}{suffix}"),
    }
}

/// Mover ou copiar `from` para dentro de `folder` faria a pasta entrar
/// nela mesma (ou num item dela).
pub fn into_itself(from: &str, folder: &str) -> bool {
    folder == from || folder.starts_with(&format!("{from}/"))
}

/// Envio em um pedido só até aqui; acima, em partes (spec 51, R14).
pub const SINGLE_PUT_MAX: u64 = 100 * 1024 * 1024;
/// Tamanho de cada parte no envio em partes.
pub const PART_SIZE: u64 = 10 * 1024 * 1024;
/// Maior arquivo enviado (spec 51, P3).
pub const UPLOAD_MAX: u64 = 10 * 1024 * 1024 * 1024;

/// Número de partes de um envio de `size` bytes (ao menos uma).
pub fn parts(size: u64) -> u64 {
    size.div_ceil(PART_SIZE).max(1)
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Caminho relativo à pasta da pessoa a partir do `href` da resposta
/// (`/[base/]remote.php/dav/files/<uid>/a/b`). `None` se o `href` não for
/// da pasta de `uid` ou o caminho não passar na conferência.
pub fn path_from_href(href: &str, uid: &str) -> Option<String> {
    let path = match href.find("://") {
        // URL completa: só o caminho.
        Some(at) => &href[at + 3..][href[at + 3..].find('/')?..],
        None => href,
    };
    let decoded = percent_decode(path)?;
    let marker = format!("/remote.php/dav/files/{uid}");
    let at = decoded.find(&marker)?;
    let rest = &decoded[at + marker.len()..];
    if !(rest.is_empty() || rest.starts_with('/')) {
        return None;
    }
    clean_path(rest)
}

// ---------------------------------------------------------------------------
// Pedidos

/// Propriedades pedidas no `PROPFIND` e no `REPORT`.
const PROPS: &str = "<d:prop>\
<d:getlastmodified/><d:getcontentlength/><d:getcontenttype/><d:resourcetype/><d:getetag/>\
<oc:fileid/><oc:size/><oc:favorite/><oc:share-types/>\
<nc:has-preview/><nc:is-encrypted/>\
</d:prop>";

const NAMESPACES: &str =
    r#"xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns" xmlns:nc="http://nextcloud.org/ns""#;

/// Corpo do `PROPFIND` (com `Depth: 1`).
pub fn propfind_body() -> String {
    format!(r#"<?xml version="1.0"?><d:propfind {NAMESPACES}>{PROPS}</d:propfind>"#)
}

/// Corpo do `REPORT` dos favoritos (em `/remote.php/dav/files/<uid>`).
pub fn favorites_body() -> String {
    format!(
        r#"<?xml version="1.0"?><oc:filter-files {NAMESPACES}>{PROPS}<oc:filter-rules><oc:favorite>1</oc:favorite></oc:filter-rules></oc:filter-files>"#
    )
}

/// Corpo do `SEARCH` pelo nome em todos os arquivos de `uid` (em
/// `/remote.php/dav/`). `None` se a busca ficar vazia.
pub fn search_body(uid: &str, query: &str) -> Option<String> {
    // `%` é o curinga do servidor: o da pessoa vira espaço (nunca "tudo").
    let q: String = query
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if c == '%' { ' ' } else { c })
        .collect();
    let q = q.trim();
    if q.is_empty() || q.chars().count() > 200 {
        return None;
    }
    Some(format!(
        r#"<?xml version="1.0"?><d:searchrequest {NAMESPACES}><d:basicsearch><d:select>{PROPS}</d:select><d:from><d:scope><d:href>/files/{uid}</d:href><d:depth>infinity</d:depth></d:scope></d:from><d:where><d:like><d:prop><d:displayname/></d:prop><d:literal>%{q}%</d:literal></d:like></d:where><d:orderby/><d:limit><d:nresults>{SEARCH_LIMIT}</d:nresults></d:limit></d:basicsearch></d:searchrequest>"#,
        uid = escape(uid),
        q = escape(q),
    ))
}

// ---------------------------------------------------------------------------
// Respostas

#[derive(Default)]
struct Pending {
    href: String,
    entry: Entry,
    /// Propriedades do `propstat` atual (só valem com status 200).
    props: Entry,
    ok: bool,
    /// Status direto no `response` (fora de `propstat`) que não é 2xx: o
    /// item não existe para o servidor.
    gone: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Field {
    None,
    Href,
    Status,
    Modified,
    Length,
    Size,
    Type,
    Etag,
    FileId,
    Favorite,
    Preview,
    Encrypted,
}

fn push_ref(out: &mut String, r: &BytesRef) {
    if let Ok(Some(ch)) = r.resolve_char_ref() {
        out.push(ch);
    } else if let Some(s) = resolve_predefined_entity(&r.xml10_content()) {
        out.push_str(s);
    }
}

/// Lê uma resposta `multistatus`. A primeira entrada de um `PROPFIND` é a
/// própria pasta: quem chama tira pelo caminho (`path == pasta`).
pub fn parse_multistatus(xml: &str, uid: &str) -> Vec<Entry> {
    let mut reader = NsReader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut out = Vec::new();
    let mut cur: Option<Pending> = None;
    let mut in_propstat = false;
    let mut in_resourcetype = false;
    let mut field = Field::None;
    let mut text = String::new();
    while let Ok((ns, event)) = reader.read_resolved_event() {
        let ns: &str = match ns {
            quick_xml::name::ResolveResult::Bound(n) => n.into_inner(),
            _ => "",
        };
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let local = e.local_name();
                let local = local.as_ref();
                match (ns, local) {
                    (DAV, "response") => cur = Some(Pending::default()),
                    (DAV, "propstat") => {
                        in_propstat = true;
                        if let Some(c) = cur.as_mut() {
                            c.props = Entry::default();
                            c.ok = false;
                        }
                    }
                    (DAV, "resourcetype") => in_resourcetype = true,
                    (DAV, "collection") if in_resourcetype => {
                        if let Some(c) = cur.as_mut() {
                            c.props.dir = true;
                        }
                    }
                    (DAV, "href") if !in_propstat => field = Field::Href,
                    (DAV, "status") => field = Field::Status,
                    (DAV, "getlastmodified") => field = Field::Modified,
                    (DAV, "getcontentlength") => field = Field::Length,
                    (DAV, "getcontenttype") => field = Field::Type,
                    (DAV, "getetag") => field = Field::Etag,
                    (OC, "size") => field = Field::Size,
                    (OC, "fileid") => field = Field::FileId,
                    (OC, "favorite") => field = Field::Favorite,
                    (OC, "share-type") => {
                        if let Some(c) = cur.as_mut() {
                            c.props.shared = true;
                        }
                    }
                    (NC, "has-preview") => field = Field::Preview,
                    (NC, "is-encrypted") => field = Field::Encrypted,
                    _ => {}
                }
                text.clear();
            }
            Event::Text(t) => text.push_str(&t.xml10_content()),
            Event::CData(t) => text.push_str(&t.xml10_content()),
            Event::GeneralRef(r) => push_ref(&mut text, &r),
            Event::End(e) => {
                let local = e.local_name();
                let local = local.as_ref();
                if let Some(c) = cur.as_mut() {
                    let value = text.trim();
                    match field {
                        Field::Href => c.href = value.to_owned(),
                        Field::Status if in_propstat => {
                            c.ok = value.split(' ').nth(1) == Some("200")
                        }
                        Field::Status => {
                            c.gone = !value
                                .split(' ')
                                .nth(1)
                                .is_some_and(|code| code.starts_with('2'))
                        }
                        Field::Modified => c.props.modified = http_date(value).unwrap_or(0),
                        Field::Length => {
                            if c.props.size == 0 {
                                c.props.size = value.parse().unwrap_or(0);
                            }
                        }
                        Field::Size => c.props.size = value.parse().unwrap_or(c.props.size),
                        Field::Type => c.props.mime = clip(value, 200),
                        Field::Etag => c.props.etag = clip(value, 200),
                        Field::FileId => {
                            if value.len() <= 20 && value.bytes().all(|b| b.is_ascii_digit()) {
                                c.props.file_id = value.to_owned();
                            }
                        }
                        Field::Favorite => c.props.favorite = value == "1",
                        Field::Preview => c.props.has_preview = value == "true",
                        Field::Encrypted => c.props.encrypted = value == "1",
                        Field::None => {}
                    }
                }
                field = Field::None;
                text.clear();
                match local {
                    "resourcetype" => in_resourcetype = false,
                    "propstat" => {
                        in_propstat = false;
                        if let Some(c) = cur.as_mut() {
                            if c.ok {
                                merge(&mut c.entry, std::mem::take(&mut c.props));
                            }
                        }
                    }
                    "response" => {
                        if let Some(c) = cur.take().filter(|c| !c.gone) {
                            if let Some(path) = path_from_href(&c.href, uid) {
                                let mut entry = c.entry;
                                entry.name = name_of(&path).to_owned();
                                entry.path = path;
                                out.push(entry);
                                // Dois a mais: a própria pasta (PROPFIND) e
                                // um para saber que passou do teto.
                                if out.len() >= MAX_ENTRIES + 2 {
                                    break;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

fn merge(into: &mut Entry, from: Entry) {
    into.dir |= from.dir;
    into.shared |= from.shared;
    into.favorite |= from.favorite;
    into.has_preview |= from.has_preview;
    into.encrypted |= from.encrypted;
    if from.size != 0 {
        into.size = from.size;
    }
    if from.modified != 0 {
        into.modified = from.modified;
    }
    for (a, b) in [
        (&mut into.etag, from.etag),
        (&mut into.file_id, from.file_id),
        (&mut into.mime, from.mime),
    ] {
        if !b.is_empty() {
            *a = b;
        }
    }
}

fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// `Mon, 07 Dec 2026 10:00:00 GMT` (RFC 1123) → segundos Unix.
pub fn http_date(text: &str) -> Option<i64> {
    let mut parts = text.split_whitespace();
    let _weekday = parts.next()?;
    let day: i64 = parts.next()?.parse().ok()?;
    let month = match parts.next()? {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts
        .next()?
        .parse()
        .ok()
        .filter(|y| (1970..=9999).contains(y))?;
    let mut hms = parts.next()?.split(':').map(|p| p.parse::<i64>().ok());
    let (h, m, s) = (hms.next()??, hms.next()??, hms.next()??);
    if !(1..=31).contains(&day) || h > 23 || m > 59 || s > 60 {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400 + h * 3600 + m * 60 + s)
}

/// Dias desde 1970-01-01 (algoritmo de Howard Hinnant).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Compartilhados comigo (`data` da OCS `shares?shared_with_me=true`): o
/// caminho é onde o item aparece para quem recebeu (`file_target`).
pub fn parse_shared(data: &Value) -> Vec<Entry> {
    let Some(list) = data.as_array() else {
        return Vec::new();
    };
    let mut out: Vec<Entry> = Vec::new();
    for item in list.iter().take(MAX_ENTRIES) {
        let target = item["file_target"].as_str().unwrap_or_default();
        let Some(path) = clean_path(target).filter(|p| !p.is_empty()) else {
            continue;
        };
        // O mesmo item compartilhado por mais de um caminho aparece uma vez.
        if out.iter().any(|e| e.path == path) {
            continue;
        }
        let num = |k: &str| match &item[k] {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.parse().ok(),
            _ => None,
        };
        out.push(Entry {
            name: name_of(&path).to_owned(),
            dir: item["item_type"].as_str() == Some("folder"),
            size: num("item_size").unwrap_or(0).max(0) as u64,
            modified: num("item_mtime").or_else(|| num("stime")).unwrap_or(0),
            file_id: num("file_source")
                .map(|n| n.to_string())
                .unwrap_or_default(),
            mime: clip(item["mimetype"].as_str().unwrap_or_default(), 200),
            shared: true,
            has_preview: item["has_preview"].as_bool().unwrap_or(false),
            path,
            ..Entry::default()
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Links públicos e compartilhar na conversa (R24–R26)

/// Link público de um arquivo ou pasta (`share_type` 3).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    /// Id do compartilhamento (só dígitos).
    pub id: String,
    pub url: String,
    /// `AAAA-MM-DD`, se tiver validade.
    pub expiration: Option<String>,
    pub password: bool,
    /// Também envia e edita (não só vê).
    pub edit: bool,
}

/// Regras do servidor para links públicos (capacidades `files_sharing`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharePolicy {
    /// Links públicos liberados no servidor.
    pub enabled: bool,
    pub password_required: bool,
    pub expire_required: bool,
    /// Validade máxima (dias), quando o servidor a impõe.
    pub expire_days: Option<u32>,
}

fn num_of(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64().is_some_and(|n| n != 0),
        Value::String(s) => matches!(s.as_str(), "1" | "true" | "yes"),
        _ => false,
    }
}

/// `AAAA-MM-DD` válida (o servidor manda `AAAA-MM-DD HH:MM:SS`).
pub fn share_date(text: &str) -> Option<String> {
    let day = text.get(..10)?;
    let b = day.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    let ok = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && digits(0..4)
        && digits(5..7)
        && digits(8..10)
        && (1..=12).contains(&day[5..7].parse::<u32>().ok()?)
        && (1..=31).contains(&day[8..10].parse::<u32>().ok()?);
    ok.then(|| day.to_owned())
}

/// Os links públicos de uma resposta de `shares` (lista ou um só).
pub fn parse_shares(data: &Value) -> Vec<Share> {
    let list: Vec<&Value> = match data {
        Value::Array(a) => a.iter().collect(),
        Value::Object(_) => vec![data],
        _ => Vec::new(),
    };
    list.into_iter()
        .take(MAX_ENTRIES)
        .filter(|item| num_of(&item["share_type"]) == Some(3))
        .filter_map(|item| {
            let id = num_of(&item["id"])?.to_string();
            let url = item["url"].as_str()?;
            if !url.starts_with("https://") || url.len() > 2000 {
                return None;
            }
            let permissions = num_of(&item["permissions"]).unwrap_or(1);
            Some(Share {
                id,
                url: url.to_owned(),
                expiration: item["expiration"].as_str().and_then(share_date),
                password: item["password"].as_str().is_some_and(|p| !p.is_empty())
                    || item["share_with"].as_str().is_some_and(|p| !p.is_empty()),
                edit: permissions & !1 & !16 != 0,
            })
        })
        .collect()
}

/// Regras de `cloud/capabilities` (o `data` da OCS).
pub fn parse_share_policy(data: &Value) -> SharePolicy {
    let public = &data["capabilities"]["files_sharing"]["public"];
    let expire = &public["expire_date"];
    let expire_required = truthy(&expire["enforced"]);
    SharePolicy {
        enabled: truthy(&public["enabled"]),
        password_required: truthy(&public["password"]["enforced"]),
        expire_required,
        expire_days: expire_required
            .then(|| num_of(&expire["days"]))
            .flatten()
            .and_then(|d| u32::try_from(d).ok())
            .filter(|d| *d > 0),
    }
}

/// Permissões do link: só ver (1); editar um arquivo (1 + 2); numa pasta,
/// também criar e apagar (1 + 2 + 4 + 8).
pub fn share_permissions(dir: bool, edit: bool) -> u32 {
    match (edit, dir) {
        (false, _) => 1,
        (true, false) => 3,
        (true, true) => 15,
    }
}

// ---------------------------------------------------------------------------
// Cliente oficial do Nextcloud (R9, R10)

/// Uma pasta sincronizada pelo cliente oficial: `local` no computador e
/// `remote` no servidor (relativo à pasta da pessoa; `""` = tudo).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncFolder {
    pub local: PathBuf,
    pub remote: String,
}

/// Conta configurada no cliente oficial.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientAccount {
    /// Endereço base, já normalizado (`talk_base`).
    pub server: String,
    /// Usuário da WebDAV (`dav_user`).
    pub user: String,
    pub folders: Vec<SyncFolder>,
}

/// Valor de uma chave do arquivo INI do Qt: aspas tiradas e `\\` → `\`.
fn ini_value(raw: &str) -> String {
    let raw = raw.trim();
    let inner = raw
        .strip_prefix('"')
        .and_then(|r| r.strip_suffix('"'))
        .unwrap_or(raw);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Lê o `nextcloud.cfg` (seção `[Accounts]`): contas com endereço,
/// usuário e as pastas sincronizadas (`Folders`, `FoldersWithPlaceholders`
/// e `Multifolders`). Pasta local que não é absoluta é ignorada.
pub fn parse_client_cfg(text: &str) -> Vec<ClientAccount> {
    use std::collections::BTreeMap;
    let mut in_accounts = false;
    // conta -> (url, usuário, pasta -> (local, remoto))
    type Folders = BTreeMap<String, (Option<String>, Option<String>)>;
    let mut accounts: BTreeMap<String, (Option<String>, Option<String>, Folders)> = BTreeMap::new();
    for line in text.lines().take(20_000) {
        let line = line.trim();
        if line.starts_with('[') {
            in_accounts = line.eq_ignore_ascii_case("[Accounts]");
            continue;
        }
        if !in_accounts || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let parts: Vec<&str> = key.trim().split('\\').collect();
        fn entry<'a>(
            accounts: &'a mut BTreeMap<String, (Option<String>, Option<String>, Folders)>,
            id: &str,
        ) -> &'a mut (Option<String>, Option<String>, Folders) {
            accounts
                .entry(id.to_owned())
                .or_insert_with(|| (None, None, Folders::new()))
        }
        match parts.as_slice() {
            [id, "url"] if id.bytes().all(|b| b.is_ascii_digit()) => {
                entry(&mut accounts, id).0 = Some(ini_value(value));
            }
            [id, "dav_user"] if id.bytes().all(|b| b.is_ascii_digit()) => {
                entry(&mut accounts, id).1 = Some(ini_value(value));
            }
            [id, group, folder, field]
                if id.bytes().all(|b| b.is_ascii_digit())
                    && matches!(
                        *group,
                        "Folders" | "FoldersWithPlaceholders" | "Multifolders"
                    ) =>
            {
                let key = format!("{group}\\{folder}");
                let slot = entry(&mut accounts, id).2.entry(key).or_default();
                match *field {
                    "localPath" => slot.0 = Some(ini_value(value)),
                    "targetPath" => slot.1 = Some(ini_value(value)),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    accounts
        .into_values()
        .filter_map(|(url, user, folders)| {
            let server = crate::talk::talk_base(&url?)?;
            let user = user.filter(|u| !u.trim().is_empty())?.trim().to_owned();
            let folders = folders
                .into_values()
                .filter_map(|(local, remote)| {
                    let local = PathBuf::from(local?);
                    let remote = clean_path(&remote.unwrap_or_default())?;
                    local.is_absolute().then_some(SyncFolder { local, remote })
                })
                .collect();
            Some(ClientAccount {
                server,
                user,
                folders,
            })
        })
        .collect()
}

/// Pastas do cliente oficial para a conta (`server` normalizado e `uid`).
pub fn folders_for(accounts: &[ClientAccount], server: &str, uid: &str) -> Vec<SyncFolder> {
    accounts
        .iter()
        .filter(|a| a.server == server && a.user == uid)
        .flat_map(|a| a.folders.iter().cloned())
        .collect()
}

/// Caractere que o Windows não aceita em nome de arquivo (o cliente
/// oficial não sincroniza esses nomes: o arquivo local não existe).
fn windows_bad(part: &str) -> bool {
    part.chars()
        .any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
        || part.ends_with('.')
        || part.ends_with(' ')
}

/// Caminho local do arquivo `remote` numa pasta sincronizada (a mais
/// específica ganha). `None` se nenhuma pasta cobre o caminho.
pub fn local_path(folders: &[SyncFolder], remote: &str) -> Option<PathBuf> {
    let remote = clean_path(remote)?;
    let mut best: Option<(&SyncFolder, &str)> = None;
    for f in folders {
        let rest = if f.remote.is_empty() {
            Some(remote.as_str())
        } else if remote == f.remote {
            Some("")
        } else {
            remote
                .strip_prefix(&f.remote)
                .and_then(|r| r.strip_prefix('/'))
        };
        if let Some(rest) = rest {
            if best.is_none_or(|(b, _)| f.remote.len() > b.remote.len()) {
                best = Some((f, rest));
            }
        }
    }
    let (folder, rest) = best?;
    let mut out = folder.local.clone();
    for part in rest.split('/').filter(|p| !p.is_empty()) {
        if cfg!(windows) && windows_bad(part) {
            return None;
        }
        out.push(part);
    }
    Some(out)
}

/// O arquivo local é a mesma versão do servidor (R10): mesmo tamanho e
/// data de modificação com até 2 s de diferença.
pub fn same_version(local_size: u64, local_mtime: i64, entry: &Entry) -> bool {
    !entry.dir
        && entry.modified != 0
        && local_size == entry.size
        && (local_mtime - entry.modified).abs() <= 2
}

/// Confere `local` contra a pasta sincronizada: devolve o caminho
/// resolvido se ele continua dentro dela (um atalho no meio não leva para
/// fora). Quem abre usa este, não o original.
pub fn inside(folder: &Path, local: &Path) -> Option<PathBuf> {
    let f = folder.canonicalize().ok()?;
    let l = local.canonicalize().ok()?;
    l.starts_with(&f).then_some(l)
}

/// O download cabe no disco deixando a margem (spec 51, P3). Sem tamanho
/// anunciado, `size` é o que já foi gravado.
pub fn fits(free: u64, size: u64) -> bool {
    free >= size.saturating_add(FREE_MARGIN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_clean_path_refuses_escapes() {
        assert_eq!(clean_path("").as_deref(), Some(""));
        assert_eq!(clean_path("/").as_deref(), Some(""));
        assert_eq!(clean_path("/a//b/").as_deref(), Some("a/b"));
        assert_eq!(
            clean_path("Fotos/Férias 2026").as_deref(),
            Some("Fotos/Férias 2026")
        );
        for bad in ["..", "a/../b", "./a", "a/.", "a\\b", "a\u{0}b", "a\nb"] {
            assert_eq!(clean_path(bad), None, "{bad:?}");
        }
        assert_eq!(clean_path(&"x".repeat(256)), None);
        assert_eq!(name_of("a/b/c.txt"), "c.txt");
        assert_eq!(parent_of("a/b/c.txt"), "a/b");
        assert_eq!(parent_of("c.txt"), "");
    }

    #[test]
    fn cloud_names_and_suffixes() {
        assert_eq!(
            clean_name("  Relatório.pdf ").as_deref(),
            Some("Relatório.pdf")
        );
        for bad in ["", "  ", ".", "..", "a/b", "a\\b", "a\nb"] {
            assert_eq!(clean_name(bad), None, "{bad:?}");
        }
        assert_eq!(clean_name(&"é".repeat(128)), None, "mais de 255 bytes");
        assert_eq!(join("", "a.txt"), "a.txt");
        assert_eq!(join("Docs", "a.txt"), "Docs/a.txt");
        assert_eq!(numbered("plano.xlsx", 2), "plano (2).xlsx");
        assert_eq!(numbered("LEIA-ME", 3), "LEIA-ME (3)");
        assert_eq!(numbered(".bashrc", 2), ".bashrc (2)");
        assert_eq!(numbered("versão 1.0 final", 2), "versão 1.0 final (2)");
        assert_eq!(
            conflict_name("plano.xlsx", "2026-12-07 10-30"),
            "plano (cópia do Papeo 2026-12-07 10-30).xlsx"
        );
        assert!(into_itself("Docs", "Docs"));
        assert!(into_itself("Docs", "Docs/Sub"));
        assert!(!into_itself("Docs", "Docs2"));
        assert!(!into_itself("Docs", ""));
        assert_eq!(parts(0), 1);
        assert_eq!(parts(PART_SIZE), 1);
        assert_eq!(parts(PART_SIZE + 1), 2);
    }

    #[test]
    fn cloud_href_is_relative_to_the_user_folder() {
        let uid = "ana";
        assert_eq!(
            path_from_href(
                "/remote.php/dav/files/ana/Docs/Rela%C3%A7%C3%A3o%20final.pdf",
                uid
            )
            .as_deref(),
            Some("Docs/Relação final.pdf")
        );
        assert_eq!(
            path_from_href("/nuvem/remote.php/dav/files/ana/", uid).as_deref(),
            Some("")
        );
        assert_eq!(
            path_from_href("https://x.example/remote.php/dav/files/ana/a", uid).as_deref(),
            Some("a")
        );
        // Outra pessoa, prefixo parecido ou fuga: recusados.
        assert_eq!(path_from_href("/remote.php/dav/files/bia/a", uid), None);
        assert_eq!(path_from_href("/remote.php/dav/files/anabela/a", uid), None);
        assert_eq!(
            path_from_href("/remote.php/dav/files/ana/%2E%2E/x", uid),
            None
        );
        assert_eq!(path_from_href("/remote.php/dav/files/ana/a%5Cb", uid), None);
        assert_eq!(path_from_href("/remote.php/dav/files/ana/%ZZ", uid), None);
    }

    const LISTING: &str = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:s="http://sabredav.org/ns" xmlns:oc="http://owncloud.org/ns" xmlns:nc="http://nextcloud.org/ns">
 <d:response>
  <d:href>/remote.php/dav/files/ana/Docs/</d:href>
  <d:propstat><d:prop><d:getlastmodified>Mon, 07 Dec 2026 10:00:00 GMT</d:getlastmodified><d:resourcetype><d:collection/></d:resourcetype><d:getetag>"p1"</d:getetag><oc:size>300</oc:size></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
 <d:response>
  <d:href>/remote.php/dav/files/ana/Docs/Plano%20%26%20metas.xlsx</d:href>
  <d:propstat>
   <d:prop>
    <d:getlastmodified>Sun, 06 Dec 2026 09:30:15 GMT</d:getlastmodified>
    <d:getcontentlength>120</d:getcontentlength>
    <d:getcontenttype>application/vnd.openxmlformats-officedocument.spreadsheetml.sheet</d:getcontenttype>
    <d:resourcetype/>
    <d:getetag>&quot;e1&quot;</d:getetag>
    <oc:fileid>42</oc:fileid>
    <oc:favorite>1</oc:favorite>
    <oc:share-types><oc:share-type>3</oc:share-type></oc:share-types>
    <nc:has-preview>true</nc:has-preview>
   </d:prop>
   <d:status>HTTP/1.1 200 OK</d:status>
  </d:propstat>
  <d:propstat>
   <d:prop><nc:is-encrypted/><oc:size/></d:prop>
   <d:status>HTTP/1.1 404 Not Found</d:status>
  </d:propstat>
 </d:response>
 <d:response>
  <d:href>/remote.php/dav/files/ana/Docs/Cofre/</d:href>
  <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype><nc:is-encrypted>1</nc:is-encrypted><oc:fileid>7</oc:fileid></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
 <d:response>
  <d:href>/remote.php/dav/files/ana/Docs/sumiu.txt</d:href>
  <d:status>HTTP/1.1 404 Not Found</d:status>
 </d:response>
 <d:response>
  <d:href>/remote.php/dav/files/ana/Docs/..%2F..%2Fetc</d:href>
  <d:propstat><d:prop><d:resourcetype/></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
 </d:response>
</d:multistatus>"#;

    #[test]
    fn cloud_propfind_listing_is_read() {
        let list = parse_multistatus(LISTING, "ana");
        assert_eq!(list.len(), 3, "a fuga com ../ e o item 404 saem");
        let folder = &list[0];
        assert_eq!(folder.path, "Docs");
        assert!(folder.dir);
        assert_eq!(folder.size, 300);
        let sheet = &list[1];
        assert_eq!(sheet.path, "Docs/Plano & metas.xlsx");
        assert_eq!(sheet.name, "Plano & metas.xlsx");
        assert!(!sheet.dir);
        assert_eq!(sheet.size, 120);
        assert_eq!(sheet.etag, "\"e1\"");
        assert_eq!(sheet.file_id, "42");
        assert!(sheet.favorite && sheet.shared && sheet.has_preview);
        assert!(!sheet.encrypted, "propstat 404 não conta");
        assert_eq!(
            sheet.modified,
            http_date("Sun, 06 Dec 2026 09:30:15 GMT").unwrap()
        );
        let vault = &list[2];
        assert!(vault.dir && vault.encrypted);
    }

    #[test]
    fn cloud_listing_stops_just_past_the_limit() {
        let mut xml = String::from(r#"<d:multistatus xmlns:d="DAV:">"#);
        for i in 0..MAX_ENTRIES + 10 {
            xml.push_str(&format!(
                "<d:response><d:href>/remote.php/dav/files/ana/f{i}</d:href><d:propstat><d:prop><d:resourcetype/></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
            ));
        }
        xml.push_str("</d:multistatus>");
        // A própria pasta mais um: quem chama sabe que passou do teto.
        assert_eq!(parse_multistatus(&xml, "ana").len(), MAX_ENTRIES + 2);
    }

    #[test]
    fn cloud_http_date_is_unix_seconds() {
        assert_eq!(http_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(
            http_date("Mon, 07 Dec 2026 10:00:00 GMT"),
            Some(1_796_637_600)
        );
        assert_eq!(http_date("ontem"), None);
        assert_eq!(http_date("Mon, 32 Dec 2026 10:00:00 GMT"), None);
        assert_eq!(http_date("Mon, 07 Dec 99999999999999 10:00:00 GMT"), None);
    }

    #[test]
    fn cloud_search_body_escapes_and_drops_wildcards() {
        let body = search_body("ana", " 50% <b>&co ").unwrap();
        assert!(
            body.contains("<d:literal>%50  &lt;b&gt;&amp;co%</d:literal>"),
            "{body}"
        );
        assert!(body.contains("<d:href>/files/ana</d:href>"));
        assert_eq!(search_body("ana", " % "), None);
        assert_eq!(search_body("ana", ""), None);
        assert!(favorites_body().contains("<oc:favorite>1</oc:favorite>"));
        assert!(propfind_body().contains("<oc:fileid/>"));
    }

    #[test]
    fn cloud_shared_with_me_is_read() {
        let data: Value = serde_json::json!([
            {"file_target": "/Relatório.pdf", "item_type": "file", "item_size": 10,
             "item_mtime": 1700000000, "file_source": 9, "mimetype": "application/pdf", "has_preview": true},
            {"file_target": "/Relatório.pdf", "item_type": "file", "file_source": 9},
            {"file_target": "/Equipe", "item_type": "folder", "file_source": "11"},
            {"file_target": "/../fora", "item_type": "file"},
        ]);
        let list = parse_shared(&data);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].path, "Relatório.pdf");
        assert_eq!(list[0].file_id, "9");
        assert_eq!(list[0].modified, 1_700_000_000);
        assert!(list[0].shared && list[0].has_preview && !list[0].dir);
        assert!(list[1].dir);
        assert_eq!(list[1].file_id, "11");
    }

    fn abs(p: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:{p}"))
        } else {
            PathBuf::from(p)
        }
    }

    #[test]
    fn cloud_client_cfg_is_read() {
        let drive = if cfg!(windows) { "C:" } else { "" };
        let cfg = format!(
            "[General]\nclientVersion=3.14.0\n\n[Accounts]\n0\\Folders\\1\\localPath={drive}/Users/ana/Nextcloud/\n0\\Folders\\1\\targetPath=/\n0\\FoldersWithPlaceholders\\2\\localPath=\"{drive}/Users/ana/Trabalho\"\n0\\FoldersWithPlaceholders\\2\\targetPath=/Equipe/Projetos\n0\\Folders\\3\\localPath=relativa\n0\\Folders\\3\\targetPath=/x\n0\\url=https://nuvem.example/\n0\\dav_user=ana\n1\\url=http://inseguro.example\n1\\dav_user=bia\n2\\url=https://outra.example/index.php\n2\\dav_user=\n"
        );
        let accounts = parse_client_cfg(&cfg);
        assert_eq!(accounts.len(), 1, "http: e sem usuário ficam de fora");
        let a = &accounts[0];
        assert_eq!(a.server, "https://nuvem.example");
        assert_eq!(a.user, "ana");
        assert_eq!(a.folders.len(), 2, "pasta relativa fica de fora");
        let folders = folders_for(&accounts, "https://nuvem.example", "ana");
        assert_eq!(folders.len(), 2);
        assert!(folders_for(&accounts, "https://nuvem.example", "bia").is_empty());
        assert_eq!(
            local_path(&folders, "Equipe/Projetos/Plano.xlsx"),
            Some(abs("/Users/ana/Trabalho").join("Plano.xlsx")),
            "a pasta mais específica ganha"
        );
        assert_eq!(
            local_path(&folders, "Fotos/a.jpg"),
            Some(abs("/Users/ana/Nextcloud/").join("Fotos").join("a.jpg"))
        );
        assert_eq!(local_path(&folders, "a/../b"), None);
    }

    #[test]
    fn cloud_local_path_needs_a_covering_folder() {
        let folders = vec![SyncFolder {
            local: abs("/sync/equipe"),
            remote: "Equipe".into(),
        }];
        assert_eq!(local_path(&folders, "Equipe"), Some(abs("/sync/equipe")));
        assert_eq!(local_path(&folders, "Equipe2/a"), None);
        assert_eq!(local_path(&folders, "Outra/a"), None);
        if cfg!(windows) {
            assert_eq!(local_path(&folders, "Equipe/a:b.txt"), None);
        }
    }

    #[test]
    fn cloud_same_version_by_size_and_date() {
        let entry = Entry {
            size: 100,
            modified: 1000,
            ..Entry::default()
        };
        assert!(same_version(100, 1002, &entry));
        assert!(same_version(100, 998, &entry));
        assert!(!same_version(100, 1003, &entry));
        assert!(!same_version(99, 1000, &entry));
        let unknown = Entry {
            size: 100,
            ..Entry::default()
        };
        assert!(!same_version(100, 0, &unknown));
        let dir = Entry {
            dir: true,
            size: 100,
            modified: 1000,
            ..Entry::default()
        };
        assert!(!same_version(100, 1000, &dir));
    }

    #[test]
    fn cloud_download_keeps_a_free_margin() {
        assert!(fits(FREE_MARGIN + 10, 10));
        assert!(!fits(FREE_MARGIN + 9, 10));
        assert!(!fits(0, 0));
        assert!(!fits(u64::MAX - 1, u64::MAX));
    }

    #[test]
    fn cloud_public_links_are_read() {
        let data: Value = serde_json::from_str(
            r#"[
            {"id":"12","share_type":3,"url":"https://nuvem.exemplo/s/abc","expiration":"2027-01-31 00:00:00","share_with":"***","permissions":1},
            {"id":13,"share_type":"3","url":"https://nuvem.exemplo/s/def","expiration":null,"permissions":15},
            {"id":"14","share_type":0,"share_with":"ana","permissions":1},
            {"id":"15","share_type":3,"url":"javascript:alert(1)","permissions":1},
            {"id":"x","share_type":3,"url":"https://nuvem.exemplo/s/ghi"}
        ]"#,
        )
        .unwrap();
        let list = parse_shares(&data);
        assert_eq!(list.len(), 2, "só links públicos com id e https");
        assert_eq!(list[0].id, "12");
        assert_eq!(list[0].expiration.as_deref(), Some("2027-01-31"));
        assert!(list[0].password && !list[0].edit);
        assert_eq!(list[1].id, "13");
        assert!(!list[1].password && list[1].edit);
        // Um só (resposta do criar).
        let one: Value = serde_json::from_str(
            r#"{"id":"20","share_type":3,"url":"https://n/s/x","permissions":3}"#,
        )
        .unwrap();
        assert!(parse_shares(&one)[0].edit);
    }

    #[test]
    fn cloud_share_policy_and_permissions() {
        let data: Value = serde_json::from_str(
            r#"{"capabilities":{"files_sharing":{"public":{"enabled":true,"password":{"enforced":true},"expire_date":{"enabled":true,"enforced":"1","days":"7"}}}}}"#,
        )
        .unwrap();
        let p = parse_share_policy(&data);
        assert!(p.enabled && p.password_required && p.expire_required);
        assert_eq!(p.expire_days, Some(7));
        let none = parse_share_policy(&serde_json::json!({}));
        assert!(!none.enabled && !none.password_required && none.expire_days.is_none());
        assert_eq!(share_permissions(false, false), 1);
        assert_eq!(share_permissions(false, true), 3);
        assert_eq!(share_permissions(true, true), 15);
        assert_eq!(
            share_date("2027-02-03 10:00:00").as_deref(),
            Some("2027-02-03")
        );
        assert_eq!(share_date("2027-13-03"), None);
        assert_eq!(share_date("27-1-3"), None);
    }
}
