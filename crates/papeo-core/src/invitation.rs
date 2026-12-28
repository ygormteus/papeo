//! Prévia somente de leitura de um VEVENT. Não segue URLs, não importa
//! anexos, não expande recorrência, não executa alarmes nem envia RSVP.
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
    if body.len() > 256 * 1024 {
        return None;
    }
    let calendar = std::str::from_utf8(body)
        .ok()?
        .replace("\r\n", "\n")
        .replace("\n ", "")
        .replace("\n\t", "");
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
            Some(item)
        );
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
}
