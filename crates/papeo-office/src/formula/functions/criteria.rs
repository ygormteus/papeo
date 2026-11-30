//! Critérios de SOMASE, CONT.SE, MÉDIASE, MÁXIMOSES… (`">5"`, `"<>x"`,
//! `"a*"`, `5`, `VERDADEIRO`).

use std::cmp::Ordering;

use crate::formula::eval::{parse_number, text_cmp};
use crate::formula::locale::Locale;
use crate::formula::value::{ErrorKind, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Debug)]
enum Target {
    Number(f64),
    Bool(bool),
    Error(ErrorKind),
    /// Texto, em minúsculas; com curingas `*` `?` (`~` escapa).
    Text(String),
    /// `""`, `"="`: célula vazia (ou texto vazio).
    Blank,
}

#[derive(Clone, Debug)]
pub struct Criteria {
    op: Op,
    target: Target,
}

impl Criteria {
    /// `None` quando o critério é uma célula vazia (comportamento do Excel
    /// ainda não conferido: a fórmula fica não calculada).
    pub fn parse(v: &Value, loc: Locale) -> Option<Criteria> {
        let target = match v {
            Value::Number(n) => Target::Number(*n),
            Value::Bool(b) => Target::Bool(*b),
            Value::Error(k) => Target::Error(*k),
            Value::Empty | Value::Array(_) => return None,
            Value::Text(s) => return Some(Criteria::from_text(s, loc)),
        };
        Some(Criteria { op: Op::Eq, target })
    }

    fn from_text(s: &str, loc: Locale) -> Criteria {
        let (op, rest) = if let Some(r) = s.strip_prefix("<>") {
            (Op::Ne, r)
        } else if let Some(r) = s.strip_prefix("<=") {
            (Op::Le, r)
        } else if let Some(r) = s.strip_prefix(">=") {
            (Op::Ge, r)
        } else if let Some(r) = s.strip_prefix('=') {
            (Op::Eq, r)
        } else if let Some(r) = s.strip_prefix('<') {
            (Op::Lt, r)
        } else if let Some(r) = s.strip_prefix('>') {
            (Op::Gt, r)
        } else {
            (Op::Eq, s)
        };
        let target = if rest.is_empty() {
            Target::Blank
        } else if let Some(n) = parse_number(rest, loc) {
            Target::Number(n)
        } else if let Some(b) = loc.parse_bool(rest).or_else(|| Locale::En.parse_bool(rest)) {
            Target::Bool(b)
        } else if let Some(k) = ErrorKind::parse(rest) {
            Target::Error(k)
        } else {
            Target::Text(rest.to_lowercase())
        };
        Criteria { op, target }
    }

    /// A célula vazia satisfaz o critério? (Para contar as vazias de uma
    /// faixa sem visitá-las uma a uma.)
    pub fn matches_empty(&self) -> bool {
        matches!(
            (&self.op, &self.target),
            (Op::Eq, Target::Blank)
                | (
                    Op::Ne,
                    Target::Number(_) | Target::Bool(_) | Target::Error(_) | Target::Text(_)
                )
        )
    }

    pub fn matches(&self, v: &Value, loc: Locale) -> bool {
        if matches!(v, Value::Empty) {
            return self.matches_empty();
        }
        let ord = match (&self.target, v) {
            (Target::Blank, Value::Text(s)) => {
                return match self.op {
                    Op::Eq => s.is_empty(),
                    Op::Ne => true,
                    _ => false,
                }
            }
            (Target::Blank, _) => return self.op == Op::Ne,
            (Target::Number(n), Value::Number(x)) => x.partial_cmp(n),
            (Target::Number(n), Value::Text(s)) if matches!(self.op, Op::Eq | Op::Ne) => {
                // `=5` também pega o texto "5".
                let hit = parse_number(s, loc).is_some_and(|x| x == *n);
                return (self.op == Op::Eq) == hit;
            }
            (Target::Bool(b), Value::Bool(x)) => Some(x.cmp(b)),
            (Target::Error(k), Value::Error(x)) => {
                let hit = k == x;
                return match self.op {
                    Op::Eq => hit,
                    Op::Ne => !hit,
                    _ => false,
                };
            }
            (Target::Text(t), Value::Text(s)) => {
                if matches!(self.op, Op::Eq | Op::Ne) {
                    let hit = wildcard(t, &s.to_lowercase());
                    return (self.op == Op::Eq) == hit;
                }
                Some(text_cmp(s, t))
            }
            _ => None,
        };
        match ord {
            Some(o) => match self.op {
                Op::Eq => o == Ordering::Equal,
                Op::Ne => o != Ordering::Equal,
                Op::Lt => o == Ordering::Less,
                Op::Le => o != Ordering::Greater,
                Op::Gt => o == Ordering::Greater,
                Op::Ge => o != Ordering::Less,
            },
            // Tipos diferentes: só `<>` aceita.
            None => self.op == Op::Ne,
        }
    }
}

/// Curingas do Excel: `*` qualquer sequência, `?` um caractere, `~` escapa.
/// Os dois textos já em minúsculas.
pub fn wildcard(pattern: &str, text: &str) -> bool {
    #[derive(Clone, Copy, PartialEq)]
    enum T {
        Any,
        One,
        Ch(char),
    }
    let mut toks = Vec::new();
    let mut it = pattern.chars();
    while let Some(c) = it.next() {
        toks.push(match c {
            '~' => match it.next() {
                Some(n) => T::Ch(n),
                None => T::Ch('~'),
            },
            '*' => T::Any,
            '?' => T::One,
            c => T::Ch(c),
        });
    }
    let text: Vec<char> = text.chars().collect();
    // Casamento guloso com retrocesso no último `*` (linear na prática).
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        match toks.get(p) {
            Some(T::Any) => {
                star = Some((p, t));
                p += 1;
            }
            Some(T::One) => {
                p += 1;
                t += 1;
            }
            Some(T::Ch(c)) if *c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => match star {
                Some((sp, st)) => {
                    p = sp + 1;
                    t = st + 1;
                    star = Some((sp, st + 1));
                }
                None => return false,
            },
        }
    }
    toks[p..].iter().all(|x| *x == T::Any)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> Criteria {
        Criteria::parse(&Value::text(s), Locale::En).unwrap()
    }

    #[test]
    fn operators_and_types() {
        let five = Value::Number(5.0);
        assert!(c(">4").matches(&five, Locale::En));
        assert!(!c(">5").matches(&five, Locale::En));
        assert!(c(">=5").matches(&five, Locale::En));
        assert!(c("<>4").matches(&five, Locale::En));
        assert!(c("5").matches(&Value::text("5"), Locale::En));
        assert!(!c(">4").matches(&Value::text("9"), Locale::En));
        assert!(c("<>4").matches(&Value::text("x"), Locale::En));
        assert!(c("TRUE").matches(&Value::Bool(true), Locale::En));
        assert!(c("#N/A").matches(&Value::Error(ErrorKind::NA), Locale::En));
        assert!(c("").matches(&Value::Empty, Locale::En));
        assert!(c("").matches(&Value::text(""), Locale::En));
        assert!(!c("").matches(&five, Locale::En));
        assert!(c("<>").matches(&five, Locale::En));
        assert!(!c("<>").matches(&Value::Empty, Locale::En));
        assert!(c("<>x").matches(&Value::Empty, Locale::En));
        assert!(c(">b").matches(&Value::text("C"), Locale::En));
    }

    #[test]
    fn wildcards() {
        assert!(c("a*").matches(&Value::text("Abacaxi"), Locale::En));
        assert!(c("*x?").matches(&Value::text("caixa"), Locale::En));
        assert!(!c("a?").matches(&Value::text("abc"), Locale::En));
        assert!(c("~*").matches(&Value::text("*"), Locale::En));
        assert!(!c("~*").matches(&Value::text("x"), Locale::En));
        assert!(c("*").matches(&Value::text(""), Locale::En));
        assert!(wildcard("a*b*c", "axxbyyc"));
        assert!(!wildcard("a*b*c", "axxbyy"));
    }

    #[test]
    fn portuguese_decimal() {
        let k = Criteria::parse(&Value::text(">1,5"), Locale::PtBr).unwrap();
        assert!(k.matches(&Value::Number(2.0), Locale::PtBr));
        assert!(!k.matches(&Value::Number(1.0), Locale::PtBr));
    }
}
