//! Pequenos utilitários de XML e de referências de célula.

use std::borrow::Cow;

use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesRef, BytesStart};

/// Maior linha e coluna do Excel.
pub const MAX_ROW: u32 = 1_048_576;
pub const MAX_COL: u32 = 16_384;

/// `"AB12"` → `(12, 28)` (linha, coluna), ambas a partir de 1.
pub fn parse_ref(r: &str) -> Option<(u32, u32)> {
    let b = r.as_bytes();
    let mut i = 0;
    let mut col: u32 = 0;
    while i < b.len() && b[i].is_ascii_alphabetic() {
        col = col.checked_mul(26)? + u32::from(b[i].to_ascii_uppercase() - b'A' + 1);
        i += 1;
        if i > 3 {
            return None;
        }
    }
    let digits = r.get(i..)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let row: u32 = digits.parse().ok()?;
    ((1..=MAX_COL).contains(&col) && (1..=MAX_ROW).contains(&row)).then_some((row, col))
}

/// `28` → `"AB"`.
pub fn col_name(mut c: u32) -> String {
    let mut s = Vec::with_capacity(3);
    while c > 0 {
        c -= 1;
        s.push(b'A' + (c % 26) as u8);
        c /= 26;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

/// Valor de um atributo pelo nome local (ignora o prefixo: `r:id`, `x:r`).
pub fn attr(e: &BytesStart, local: &str) -> Option<String> {
    for a in e.attributes().with_checks(false).flatten() {
        let key = a.key.as_ref();
        let name = key.rsplit(':').next().unwrap_or(key);
        if name == local {
            return a
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(Cow::into_owned);
        }
    }
    None
}

/// Prefixo de namespace de um elemento (`"x:"` em `<x:c>`, `""` em `<c>`).
pub fn prefix_of(e: &BytesStart) -> String {
    let name = e.name();
    let full: &str = name.as_ref();
    match full.rsplit_once(':') {
        Some((p, _)) => format!("{p}:"),
        None => String::new(),
    }
}

/// Acrescenta o texto de uma referência (`&amp;`, `&#10;`). Entidades
/// desconhecidas são ignoradas: o XML do Office não usa DTD.
pub fn push_ref(out: &mut String, r: &BytesRef) {
    if let Ok(Some(ch)) = r.resolve_char_ref() {
        out.push(ch);
    } else if let Some(s) = resolve_predefined_entity(&r.xml10_content()) {
        out.push_str(s);
    }
}

pub fn escape(s: &str) -> Cow<'_, str> {
    quick_xml::escape::escape(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refs() {
        assert_eq!(parse_ref("A1"), Some((1, 1)));
        assert_eq!(parse_ref("ab12"), Some((12, 28)));
        assert_eq!(parse_ref("XFD1048576"), Some((1_048_576, 16_384)));
        assert_eq!(parse_ref("XFE1"), None);
        assert_eq!(parse_ref("A0"), None);
        assert_eq!(parse_ref("A1048577"), None);
        assert_eq!(parse_ref("1"), None);
        assert_eq!(parse_ref("AAAA1"), None);
        assert_eq!(col_name(1), "A");
        assert_eq!(col_name(26), "Z");
        assert_eq!(col_name(27), "AA");
        assert_eq!(col_name(16_384), "XFD");
    }
}
