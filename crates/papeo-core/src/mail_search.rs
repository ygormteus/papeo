//! Filtros da pesquisa de e-mail (spec 66): viram critérios do `UID SEARCH`.
//! Os valores vão sempre como texto (aspas ou literal), nunca como comando.
use crate::mail::{push_string, Part};
use serde::Deserialize;

const TERM_MAX: usize = 200;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchTerms {
    pub from: String,
    /// Para ou Cc.
    pub to: String,
    pub subject: String,
    /// Dias inteiros, `AAAA-MM-DD`; `until` entra na busca.
    pub since: String,
    pub until: String,
}

type Day = (u32, u32, u32);

fn leap(y: u32) -> bool {
    (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400)
}

fn month_days(y: u32, m: u32) -> u32 {
    match m {
        2 => 28 + u32::from(leap(y)),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn day(text: &str) -> Option<Day> {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let number = |s: &str| {
        s.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| s.parse::<u32>().ok())
            .flatten()
    };
    let (y, m, d) = (
        number(text.get(..4)?)?,
        number(text.get(5..7)?)?,
        number(text.get(8..)?)?,
    );
    ((1970..=9998).contains(&y) && (1..=12).contains(&m) && (1..=month_days(y, m)).contains(&d))
        .then_some((y, m, d))
}

fn next((y, m, d): Day) -> Day {
    if d < month_days(y, m) {
        (y, m, d + 1)
    } else if m < 12 {
        (y, m + 1, 1)
    } else {
        (y + 1, 1, 1)
    }
}

fn imap_day((y, m, d): Day) -> String {
    format!("{d}-{}-{y:04}", MONTHS[m as usize - 1])
}

fn clean(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    crate::clip(text.trim(), TERM_MAX)
}

impl SearchTerms {
    /// Limpa os textos. `None`: uma data que não existe.
    pub fn checked(self) -> Option<Self> {
        let out = Self {
            from: clean(&self.from),
            to: clean(&self.to),
            subject: clean(&self.subject),
            since: self.since.trim().to_owned(),
            until: self.until.trim().to_owned(),
        };
        [&out.since, &out.until]
            .iter()
            .all(|d| d.is_empty() || day(d).is_some())
            .then_some(out)
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn is_ascii(&self) -> bool {
        self.from.is_ascii() && self.to.is_ascii() && self.subject.is_ascii()
    }

    /// Sem as condições com acento.
    pub(crate) fn ascii_only(&self) -> Self {
        let keep = |v: &String| {
            Some(v)
                .filter(|v| v.is_ascii())
                .cloned()
                .unwrap_or_default()
        };
        Self {
            from: keep(&self.from),
            to: keep(&self.to),
            subject: keep(&self.subject),
            ..self.clone()
        }
    }

    pub(crate) fn push(&self, parts: &mut Vec<Part>) {
        let mut text = |key: &str, value: &str| {
            if !value.is_empty() {
                parts.push(Part::Text(key.into()));
                push_string(parts, value);
            }
        };
        text("FROM", &self.from);
        text("OR TO", &self.to);
        text("CC", &self.to);
        text("SUBJECT", &self.subject);
        if let Some(d) = day(&self.since) {
            parts.push(Part::Text(format!("SINCE {}", imap_day(d))));
        }
        if let Some(d) = day(&self.until) {
            parts.push(Part::Text(format!("BEFORE {}", imap_day(next(d)))));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_cover_whole_days_and_reject_what_does_not_exist() {
        assert_eq!(imap_day(next(day("2024-02-28").unwrap())), "29-Feb-2024");
        assert_eq!(imap_day(next(day("2026-02-28").unwrap())), "1-Mar-2026");
        assert_eq!(imap_day(next(day("2026-12-31").unwrap())), "1-Jan-2027");
        for bad in [
            "2026-02-30",
            "2026-13-01",
            "26-01-01",
            "2026-1-011",
            "+026-01-01",
            "2026-01-0é",
        ] {
            assert_eq!(day(bad), None, "{bad}");
            let terms = SearchTerms {
                since: bad.into(),
                ..Default::default()
            };
            assert_eq!(terms.checked(), None);
        }
    }

    #[test]
    fn control_characters_never_reach_the_command() {
        let terms = SearchTerms {
            from: " ana\r\nA1 LOGOUT ".into(),
            ..Default::default()
        }
        .checked()
        .unwrap();
        assert_eq!(terms.from, "ana  A1 LOGOUT");
        assert!(SearchTerms::default().checked().unwrap().is_empty());
    }
}
