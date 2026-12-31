//! Prévia de um VEVENT e a resposta a ele (spec 69). Não segue URLs, não
//! importa anexos, não expande recorrência nem executa alarmes. Montar a
//! resposta não envia nada: quem envia é o clique da pessoa.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Invitation {
    pub title: String,
    pub start: String,
    pub zone: String,
    pub end: String,
    pub end_zone: String,
    pub location: String,
    pub recurring: bool,
    pub cancelled: bool,
    /// Com qual endereço da pessoa dá para responder, e a quem (spec 69,
    /// R1). Só na resposta da abertura: a cópia guardada não leva.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<ReplyTo>,
    /// Bytes do convite, para achar `reply`. Nunca sai do processo.
    #[serde(skip)]
    pub source: Vec<u8>,
}

impl Invitation {
    /// Preenche `reply` para os endereços da pessoa e solta os bytes.
    pub fn claim(&mut self, own: &[String]) {
        let source = std::mem::take(&mut self.source);
        self.reply = request(&source, own).map(|r| r.to);
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReplyTo {
    /// Endereço convidado, da própria pessoa.
    pub from: String,
    pub organizer: String,
    /// O que o convite dizia da participação dela (`ACCEPTED`…).
    pub status: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    Accepted,
    Tentative,
    Declined,
}

impl Answer {
    pub fn partstat(self) -> &'static str {
        match self {
            Answer::Accepted => "ACCEPTED",
            Answer::Tentative => "TENTATIVE",
            Answer::Declined => "DECLINED",
        }
    }
}

/// Convite que pede resposta: as linhas que a resposta repete.
#[derive(Debug, Default)]
pub struct Request {
    pub to: ReplyTo,
    pub title: String,
    organizer: String,
    attendee: String,
    /// UID, SEQUENCE, RECURRENCE-ID, DTSTART, DTEND, DURATION e SUMMARY.
    event: Vec<String>,
    /// Blocos `VTIMEZONE`, se alguma data os usa.
    zones: Vec<String>,
}

const LINE_MAX: usize = 2000;
const ZONE_LINES: usize = 400;
const ATTENDEES_MAX: usize = 1000;

fn unfold(body: &[u8]) -> Option<String> {
    if body.len() > 256 * 1024 {
        return None;
    }
    Some(
        std::str::from_utf8(body)
            .ok()?
            .replace("\r\n", "\n")
            .replace("\n ", "")
            .replace("\n\t", ""),
    )
}

/// `nome;PARAM="a:b":valor` → (nome, propriedade inteira, valor): os dois
/// pontos dentro de aspas são do parâmetro.
fn property(line: &str) -> Option<(String, &str, &str)> {
    let mut quoted = false;
    let at = line.char_indices().find_map(|(i, c)| {
        quoted ^= c == '"';
        (c == ':' && !quoted).then_some(i)
    })?;
    let head = &line[..at];
    Some((
        head.split(';').next()?.trim().to_ascii_uppercase(),
        head,
        line[at + 1..].trim(),
    ))
}

fn param(head: &str, name: &str) -> String {
    head.split(';')
        .skip(1)
        .filter_map(|p| p.split_once('='))
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim_matches('"').to_ascii_uppercase())
        .unwrap_or_default()
}

fn mailto(value: &str) -> Option<String> {
    let addr = value
        .get(..7)
        .filter(|p| p.eq_ignore_ascii_case("mailto:"))
        .map(|_| &value[7..])?;
    crate::mailbox::receipt_address(addr).filter(|a| a.contains('@'))
}

/// O que a leitura do `VEVENT` achou, antes de decidir o que fazer com ele.
#[derive(Default)]
struct Scan {
    out: Request,
    asked: bool,
    done: bool,
    cancelled: bool,
    bad_organizer: bool,
    /// Local e repetição: só para a agenda (spec 74).
    extra: Vec<String>,
}

/// O convite em `body`, se pede resposta e um de `own` está entre os
/// convidados (spec 69, R1, R6).
pub fn request(body: &[u8], own: &[String]) -> Option<Request> {
    let scan = scan(body, own)?;
    let out = scan.out;
    let own_event = own
        .iter()
        .any(|o| o.trim().eq_ignore_ascii_case(&out.to.organizer));
    let ok = scan.asked
        && scan.done
        && !scan.cancelled
        && !scan.bad_organizer
        && has(&out.event, "UID")
        && has(&out.event, "DTSTART")
        && !own_event
        && !out.organizer.is_empty()
        && !out.attendee.is_empty();
    ok.then_some(out)
}

fn has(event: &[String], name: &str) -> bool {
    event
        .iter()
        .any(|l| property(l).is_some_and(|(k, _, v)| k == name && !v.is_empty()))
}

/// Parâmetros de `head`, sem cortar dentro de aspas.
fn params(head: &str) -> Vec<&str> {
    let mut quoted = false;
    head.split(|c: char| {
        quoted ^= c == '"';
        c == ';' && !quoted
    })
    .skip(1)
    .collect()
}

/// `TZID` ou `VALUE` sem link nem aspas soltas.
fn plain_param(param: &str) -> bool {
    let Some((key, value)) = param.split_once('=') else {
        return false;
    };
    let inner = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value);
    if key.eq_ignore_ascii_case("VALUE") {
        return !inner.is_empty()
            && inner
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    }
    key.eq_ignore_ascii_case("TZID") && !inner.contains('"') && !inner.contains("://")
}

/// O evento como arquivo para o programa de calendário do computador (spec
/// 74, R2): título, local, datas, fuso, repetição e identificador. Alarmes,
/// anexos, links, convidados e descrição não passam. `stamp` como em
/// `Request::reply`; `fallback` identifica o evento sem `UID`.
pub fn event(body: &[u8], stamp: &str, fallback: &str) -> Option<String> {
    let scan = scan(body, &[])?;
    let event = &scan.out.event;
    if !scan.done || scan.cancelled || !has(event, "DTSTART") {
        return None;
    }
    let mut out = String::new();
    for line in [
        "BEGIN:VCALENDAR",
        "PRODID:-//Papeo//Convites//PT",
        "VERSION:2.0",
        "METHOD:PUBLISH",
    ] {
        fold(&mut out, line);
    }
    for line in &scan.out.zones {
        fold(&mut out, line);
    }
    fold(&mut out, "BEGIN:VEVENT");
    let mut seen = Vec::new();
    for line in event.iter().chain(&scan.extra) {
        let Some((key, head, value)) = property(line) else {
            continue;
        };
        // Repetida, a primeira vale; datas extras podem vir em várias linhas.
        if value.is_empty() || (seen.contains(&key) && !matches!(&*key, "RDATE" | "EXDATE")) {
            continue;
        }
        // Só estes parâmetros: os outros (`ALTREP`) podem levar links.
        let params: String = params(head)
            .into_iter()
            .filter(|p| plain_param(p))
            .map(|p| format!(";{p}"))
            .collect();
        fold(&mut out, &format!("{key}{params}:{value}"));
        seen.push(key);
    }
    if !seen.iter().any(|k| k == "UID") {
        fold(&mut out, &format!("UID:{fallback}"));
    }
    fold(&mut out, &format!("DTSTAMP:{stamp}"));
    fold(&mut out, "END:VEVENT");
    fold(&mut out, "END:VCALENDAR");
    Some(out)
}

fn scan(body: &[u8], own: &[String]) -> Option<Scan> {
    let calendar = unfold(body)?;
    let mut out = Request::default();
    let (mut asked, mut in_event, mut done) = (false, false, false);
    let (mut cancelled, mut bad_organizer) = (false, false);
    let mut extra = Vec::new();
    let (mut skip, mut guests) = (0u16, 0usize);
    // Dentro de um `VTIMEZONE`: a parte aberta (`STANDARD`, `DAYLIGHT`).
    let (mut zone, mut part, mut bad_zone) = (false, None::<String>, false);
    for line in calendar.lines() {
        if line.len() > LINE_MAX || line.chars().any(|c| c.is_control() && c != '\t') {
            continue;
        }
        let Some((key, head, value)) = property(line) else {
            continue;
        };
        let is = |v: &str| value.eq_ignore_ascii_case(v);
        if zone || (key == "BEGIN" && is("VTIMEZONE") && !in_event) {
            // Só o que descreve um fuso é copiado: o bloco vai na resposta
            // que sai em nome da pessoa.
            let name = value.to_ascii_uppercase();
            let copy = match (key.as_str(), name.as_str()) {
                ("BEGIN", "VTIMEZONE") if !zone => {
                    zone = true;
                    true
                }
                ("END", "VTIMEZONE") if part.is_none() => {
                    zone = false;
                    true
                }
                ("BEGIN", "STANDARD" | "DAYLIGHT") if part.is_none() => {
                    part = Some(name);
                    true
                }
                ("END", _) if part.as_deref() == Some(name.as_str()) => {
                    part = None;
                    true
                }
                ("BEGIN" | "END", _) => {
                    bad_zone = true;
                    false
                }
                ("TZID", _) => part.is_none(),
                ("DTSTART" | "TZOFFSETFROM" | "TZOFFSETTO" | "TZNAME" | "RRULE" | "RDATE", _) => {
                    part.is_some()
                }
                _ => false,
            };
            if copy && out.zones.len() < ZONE_LINES {
                out.zones.push(line.to_owned());
            }
        } else if !in_event {
            match key.as_str() {
                "METHOD" if is("REQUEST") => asked = true,
                "METHOD" if is("CANCEL") => cancelled = true,
                "BEGIN" if is("VEVENT") && !done => in_event = true,
                _ => {}
            }
        } else if key == "BEGIN" {
            skip += 1;
        } else if key == "END" {
            if skip > 0 {
                skip -= 1;
            } else if !is("VEVENT") {
                return None;
            } else {
                in_event = false;
                done = true;
            }
        } else if skip == 0 {
            match key.as_str() {
                "STATUS" if is("CANCELLED") => cancelled = true,
                "ORGANIZER" => match mailto(value) {
                    Some(addr) => {
                        out.to.organizer = addr;
                        out.organizer = line.to_owned();
                    }
                    None => bad_organizer = true,
                },
                "LOCATION" | "RRULE" | "RDATE" | "EXDATE" if extra.len() < 50 => {
                    extra.push(line.to_owned())
                }
                "ATTENDEE" if guests < ATTENDEES_MAX => {
                    guests += 1;
                    let Some(addr) = mailto(value) else { continue };
                    // O principal vale mais que os outros endereços.
                    let rank = |a: &str| own.iter().position(|o| o.trim().eq_ignore_ascii_case(a));
                    let Some(new) = rank(&addr) else { continue };
                    if rank(&out.to.from).is_none_or(|old| new < old) {
                        out.to.from = addr.clone();
                        out.to.status = param(head, "PARTSTAT");
                        out.attendee = addr;
                    }
                }
                "SUMMARY" => {
                    out.title = text(value);
                    out.event.push(line.to_owned());
                }
                "UID" | "SEQUENCE" | "RECURRENCE-ID" | "DTSTART" | "DTEND" | "DURATION" => {
                    out.event.push(line.to_owned())
                }
                _ => {}
            }
        }
    }
    // Bloco cortado no teto não é um fuso válido.
    if bad_zone
        || zone
        || out.zones.len() >= ZONE_LINES
        || !out
            .event
            .iter()
            .chain(&extra)
            .any(|l| property(l).is_some_and(|(_, h, _)| !param(h, "TZID").is_empty()))
    {
        out.zones.clear();
    }
    Some(Scan {
        out,
        asked,
        done,
        cancelled,
        bad_organizer,
        extra,
    })
}

/// Linhas de até 75 bytes (RFC 5545), sem partir um caractere.
fn fold(out: &mut String, line: &str) {
    let mut width = 0;
    for c in line.chars() {
        if width + c.len_utf8() > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += c.len_utf8();
    }
    out.push_str("\r\n");
}

impl Request {
    /// O `VCALENDAR` da resposta (iTIP `REPLY`, RFC 5546). `stamp`: a hora
    /// de agora em UTC, `AAAAMMDDTHHMMSSZ`.
    pub fn reply(&self, answer: Answer, stamp: &str) -> String {
        let mut out = String::new();
        for line in [
            "BEGIN:VCALENDAR",
            "PRODID:-//Papeo//Convites//PT",
            "VERSION:2.0",
            "METHOD:REPLY",
        ] {
            fold(&mut out, line);
        }
        for line in &self.zones {
            fold(&mut out, line);
        }
        fold(&mut out, "BEGIN:VEVENT");
        for line in &self.event {
            fold(&mut out, line);
        }
        fold(&mut out, &format!("DTSTAMP:{stamp}"));
        fold(&mut out, &self.organizer);
        fold(
            &mut out,
            &format!(
                "ATTENDEE;PARTSTAT={}:mailto:{}",
                answer.partstat(),
                self.attendee
            ),
        );
        fold(&mut out, "END:VEVENT");
        fold(&mut out, "END:VCALENDAR");
        out
    }
}
fn stamp(s: &str) -> bool {
    let v = s.strip_suffix('Z').unwrap_or(s);
    (v.len() == 8 && v.len() == s.len() || v.len() == 15 && v.as_bytes()[8] == b'T')
        && v.bytes()
            .enumerate()
            .all(|(i, c)| i == 8 || c.is_ascii_digit())
}
fn text(s: &str) -> String {
    let mut quoted = false;
    let mut out = String::new();
    for c in s.chars().take(400) {
        if quoted {
            out.push(if matches!(c, 'n' | 'N') { ' ' } else { c });
            quoted = false;
        } else if c == '\\' {
            quoted = true;
        } else if !c.is_control() {
            out.push(c);
        }
    }
    out.trim().to_owned()
}
fn timezone(params: &str) -> String {
    params
        .split(';')
        .skip(1)
        .filter_map(|p| p.split_once('='))
        .find(|(k, _)| k.eq_ignore_ascii_case("TZID"))
        .map(|(_, v)| crate::clip(v.trim_matches('"'), 120))
        .unwrap_or_default()
}
pub fn parse(body: &[u8]) -> Option<Invitation> {
    let calendar = unfold(body)?;
    let mut item = Invitation::default();
    let mut started = false;
    let mut calendar_open = false;
    let mut skip = 0u16;
    for line in calendar.lines().take(4096) {
        let Some((property, value)) = line.split_once(':') else {
            continue;
        };
        let key = property.split(';').next()?.to_ascii_uppercase();
        let value = value.trim();
        if !started {
            match key.as_str() {
                "BEGIN" if value.eq_ignore_ascii_case("VCALENDAR") => calendar_open = true,
                "BEGIN" if calendar_open && value.eq_ignore_ascii_case("VEVENT") => started = true,
                "METHOD" if value.eq_ignore_ascii_case("CANCEL") => item.cancelled = true,
                "END" if value.eq_ignore_ascii_case("VCALENDAR") => return None,
                _ => {}
            }
        } else if key == "BEGIN" {
            skip += 1;
        } else if key == "END" && skip > 0 {
            skip -= 1;
        } else if skip == 0 {
            match key.as_str() {
                "DTSTART" if stamp(value) => {
                    item.start = value.into();
                    item.zone = timezone(property);
                }
                "DTEND" if stamp(value) => {
                    item.end = value.into();
                    item.end_zone = timezone(property);
                }
                "STATUS" if value.eq_ignore_ascii_case("CANCELLED") => item.cancelled = true,
                "SUMMARY" => item.title = text(value),
                "LOCATION" => item.location = text(value),
                "RRULE" | "RDATE" => item.recurring = true,
                "END" if value.eq_ignore_ascii_case("VEVENT") => {
                    return (!item.start.is_empty()).then_some(item)
                }
                _ => {}
            }
        }
    }
    None
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unfolds_and_ignores_alarms() {
        let ics="BEGIN:VCALENDAR\r\nMETHOD:CANCEL\r\nBEGIN:VEVENT\r\nSUMMARY:Reu\r\n nião\r\nDTSTART;TZID=America/Fortaleza:20271201T093000\r\nLOCATION:Sala\\, 3\r\nRRULE:FREQ=WEEKLY\r\nBEGIN:VALARM\r\nSUMMARY:falso\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR";
        let item = parse(ics.as_bytes()).unwrap();
        assert_eq!(item.title, "Reunião");
        assert_eq!(item.location, "Sala, 3");
        assert_eq!(item.zone, "America/Fortaleza");
        assert!(item.recurring && item.cancelled);
        let raw = format!(
            "From: a@example.org\r\nContent-Type: text/calendar; charset=utf-8\r\n\r\n{ics}"
        );
        assert_eq!(
            crate::mailbox::message_view(1, raw.as_bytes()).invitation,
            Some(Invitation {
                source: ics.as_bytes().to_vec(),
                ..item
            })
        );
    }
    const REQUEST: &str = "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VTIMEZONE\r\nTZID:America/Fortaleza\r\nBEGIN:STANDARD\r\nDTSTART:16010101T000000\r\nTZOFFSETFROM:-0300\r\nTZOFFSETTO:-0300\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID:evento-1@agenda.test\r\nSEQUENCE:2\r\nSUMMARY:Reunião de planejamento do trimestre com o pessoal da área comercial\r\nDTSTART;TZID=America/Fortaleza:20271201T093000\r\nDTEND;TZID=America/Fortaleza:20271201T103000\r\nORGANIZER;CN=\"Ana: Souza\":mailto:ana@agenda.test\r\nATTENDEE;RSVP=TRUE;PARTSTAT=NEEDS-ACTION;CN=Eu:MAILTO:Vendas@casa.test\r\nATTENDEE;PARTSTAT=ACCEPTED:mailto:outro@casa.test\r\nBEGIN:VALARM\r\nUID:falso\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    fn own() -> Vec<String> {
        vec!["eu@casa.test".into(), "vendas@casa.test".into()]
    }

    #[test]
    fn a_time_zone_never_smuggles_another_event() {
        let evil = REQUEST.replace(
            "END:STANDARD\r\nEND:VTIMEZONE",
            "END:STANDARD\r\nEND:VCALENDAR\r\nBEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nSUMMARY:golpe\r\nEND:VEVENT\r\nEND:VTIMEZONE",
        );
        let reply = request(evil.as_bytes(), &own())
            .unwrap()
            .reply(Answer::Accepted, "20261230T120000Z");
        assert!(
            !reply.contains("golpe") && !reply.contains("VTIMEZONE"),
            "{reply}"
        );
        assert_eq!(reply.matches("BEGIN:VCALENDAR").count(), 1);
        // Propriedade fora do que um fuso tem não é copiada.
        let extra = REQUEST.replace(
            "BEGIN:STANDARD",
            "TZURL:https://golpe.test\r\nBEGIN:STANDARD",
        );
        let reply = request(extra.as_bytes(), &own())
            .unwrap()
            .reply(Answer::Accepted, "20261230T120000Z");
        assert!(
            !reply.contains("golpe") && reply.contains("TZOFFSETTO:-0300"),
            "{reply}"
        );
    }

    #[test]
    fn answers_as_the_invited_address() {
        let req = request(REQUEST.as_bytes(), &own()).unwrap();
        assert_eq!(req.to.from, "Vendas@casa.test");
        assert_eq!(req.to.organizer, "ana@agenda.test");
        assert_eq!(req.to.status, "NEEDS-ACTION");
        let raw = format!("From: a@example.org\r\nContent-Type: text/calendar\r\n\r\n{REQUEST}");
        let mut item = crate::mailbox::message_view(1, raw.as_bytes())
            .invitation
            .unwrap();
        item.claim(&own());
        assert!(item.source.is_empty());
        assert_eq!(item.reply.as_ref(), Some(&req.to));
        let reply = req.reply(Answer::Tentative, "20261231T120000Z");
        assert!(reply.split("\r\n").all(|l| l.len() <= 75));
        let flat = reply.replace("\r\n ", "");
        for line in [
            "METHOD:REPLY",
            "UID:evento-1@agenda.test",
            "SEQUENCE:2",
            "DTSTAMP:20261231T120000Z",
            "ORGANIZER;CN=\"Ana: Souza\":mailto:ana@agenda.test",
            "ATTENDEE;PARTSTAT=TENTATIVE:mailto:Vendas@casa.test",
            "TZID:America/Fortaleza",
        ] {
            assert!(flat.lines().any(|l| l == line), "{line}\n{flat}");
        }
        assert!(!flat.contains("outro@casa.test") && !flat.contains("falso"));
        // O que sai é um evento que se lê de volta.
        assert_eq!(parse(reply.as_bytes()).unwrap().zone, "America/Fortaleza");
    }

    #[test]
    fn no_answer_when_it_does_not_apply() {
        let no = |ics: String| request(ics.as_bytes(), &own()).is_none();
        assert!(no(REQUEST.replace("METHOD:REQUEST", "METHOD:CANCEL")));
        assert!(no(REQUEST.replace("METHOD:REQUEST", "METHOD:PUBLISH")));
        assert!(no(REQUEST.replace("SEQUENCE:2", "STATUS:CANCELLED")));
        assert!(no(REQUEST.replace("UID:evento-1@agenda.test\r\n", "")));
        assert!(no(
            REQUEST.replace("mailto:ana@agenda.test", "https://x.test")
        ));
        assert!(no(
            REQUEST.replace("mailto:ana@agenda.test", "mailto:eu@casa.test")
        ));
        assert!(no(REQUEST.replace("Vendas@casa.test", "vendas2@casa.test")));
        assert!(no(REQUEST.replace("END:VEVENT", "X:1")));
        // Endereço com outro escondido depois da vírgula.
        assert!(no(REQUEST.replace(
            "mailto:ana@agenda.test",
            "mailto:ana@agenda.test,x@y.test"
        )));
    }

    #[test]
    fn incomplete_or_oversized_is_not_an_invitation() {
        for invalid in [
            "BEGIN:VCALENDAR\nDTSTART:20261225\nEND:VCALENDAR",
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:agora\nEND:VEVENT",
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:20261225",
        ] {
            assert!(parse(invalid.as_bytes()).is_none());
        }
        assert!(parse(&vec![0; 256 * 1024 + 1]).is_none());
    }

    /// Só o que descreve o evento chega ao calendário (spec 74, R2).
    #[test]
    fn the_calendar_file_carries_only_the_event() {
        let body = b"BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VTIMEZONE\r\nTZID:Casa\r\n\
BEGIN:STANDARD\r\nDTSTART:19700101T000000\r\nTZOFFSETFROM:-0300\r\nTZOFFSETTO:-0300\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n\
BEGIN:VEVENT\r\nUID:abc@x\r\nSUMMARY;ALTREP=\"http://mau.test\":Reuni\xc3\xa3o\r\nLOCATION:Sala 2\r\n\
DTSTART;TZID=Casa;X-A=1:20270105T100000\r\nDTEND;TZID=Casa:20270105T110000\r\nRRULE:FREQ=WEEKLY\r\n\
ORGANIZER:http://sem-email\r\nATTENDEE:mailto:eu@x.com\r\nDESCRIPTION:clique http://mau.test\r\nURL:http://mau.test\r\n\
ATTACH:http://mau.test/a\r\nBEGIN:VALARM\r\nACTION:PROCEDURE\r\nATTACH:calc.exe\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let ics = event(body, "20260101T000000Z", "papeo-1").unwrap();
        for want in [
            "METHOD:PUBLISH",
            "SUMMARY:Reuni\u{e3}o",
            "LOCATION:Sala 2",
            "DTSTART;TZID=Casa:20270105T100000",
            "DTEND;TZID=Casa:20270105T110000",
            "RRULE:FREQ=WEEKLY",
            "UID:abc@x",
            "TZOFFSETTO:-0300",
        ] {
            assert!(ics.contains(want), "{want}\n{ics}");
        }
        for bad in [
            "http",
            "calc",
            "ALARM",
            "ATTENDEE",
            "ORGANIZER",
            "DESCRIPTION",
            "X-A",
        ] {
            assert!(!ics.contains(bad), "{bad}\n{ics}");
        }
        assert_eq!(ics.matches("BEGIN:VEVENT").count(), 1);
        assert_eq!(parse(ics.as_bytes()).unwrap().title, "Reuni\u{e3}o");
    }

    #[test]
    fn a_cancelled_or_undated_event_has_no_calendar_file() {
        let make = |method: &str, inside: &str| {
            format!("BEGIN:VCALENDAR\r\nMETHOD:{method}\r\nBEGIN:VEVENT\r\n{inside}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n")
        };
        let get = |m: &str, i: &str| event(make(m, i).as_bytes(), "20260101T000000Z", "papeo-1");
        assert!(get("CANCEL", "DTSTART:20270105").is_none());
        assert!(get("PUBLISH", "DTSTART:20270105\r\nSTATUS:CANCELLED").is_none());
        assert!(get("PUBLISH", "SUMMARY:a").is_none());
        assert!(get("PUBLISH", "DTSTART:20270105")
            .unwrap()
            .contains("UID:papeo-1"));
    }

    /// Aspas não escondem um link dentro de um parâmetro.
    #[test]
    fn quoted_parameters_do_not_smuggle_links() {
        let body = concat!(
            "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:1\r\n",
            "SUMMARY;X=\"a;VALUE=http://mau\":Oi\r\n",
            "DTSTART;TZID=\"(UTC-03:00) Fortaleza; CE\":20270105T100000\r\n",
            "DTEND;TZID=\"http://mau\":20270105T110000\r\n",
            "END:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let out = event(body.as_bytes(), "20270101T000000Z", "x").unwrap();
        assert!(
            out.contains("SUMMARY:Oi\r\n") && !out.contains("mau"),
            "{out}"
        );
        assert!(
            out.contains("DTSTART;TZID=\"(UTC-03:00) Fortaleza; CE\":2027"),
            "{out}"
        );
    }
}
