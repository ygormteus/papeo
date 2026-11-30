//! Helvetica padrão (uma das 14 fontes que todo leitor tem) com
//! `WinAnsiEncoding`: texto adicionado e caixas de texto sem embutir fonte.
//! Larguras das métricas AFM (as mesmas do `hayro-font`), em milésimos do
//! corpo, por código WinAnsi.

#[rustfmt::skip]
const WIDTHS: [u16; 256] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556,
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778,
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556,
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556,
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, 0,
    556, 0, 222, 556, 333, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0,
    0, 222, 222, 333, 333, 350, 556, 1000, 333, 1000, 500, 333, 944, 0, 500, 667,
    278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 333,
    400, 584, 333, 333, 333, 556, 537, 278, 333, 333, 365, 556, 834, 834, 834, 611,
    667, 667, 667, 667, 667, 667, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278,
    722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611,
    556, 556, 556, 556, 556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 584, 611, 556, 556, 556, 556, 500, 556, 500,
];

/// Caracteres de 0x80 a 0x9F do WinAnsi (cp1252); `None` não existe.
const HIGH: [Option<char>; 32] = [
    Some('\u{20AC}'),
    None,
    Some('\u{201A}'),
    Some('\u{0192}'),
    Some('\u{201E}'),
    Some('\u{2026}'),
    Some('\u{2020}'),
    Some('\u{2021}'),
    Some('\u{02C6}'),
    Some('\u{2030}'),
    Some('\u{0160}'),
    Some('\u{2039}'),
    Some('\u{0152}'),
    None,
    Some('\u{017D}'),
    None,
    None,
    Some('\u{2018}'),
    Some('\u{2019}'),
    Some('\u{201C}'),
    Some('\u{201D}'),
    Some('\u{2022}'),
    Some('\u{2013}'),
    Some('\u{2014}'),
    Some('\u{02DC}'),
    Some('\u{2122}'),
    Some('\u{0161}'),
    Some('\u{203A}'),
    Some('\u{0153}'),
    None,
    Some('\u{017E}'),
    Some('\u{0178}'),
];

/// Ascendente da Helvetica (fração do corpo).
pub(crate) const ASCENT: f32 = 0.718;
/// Espaço entre linhas (fração do corpo).
pub(crate) const LEADING: f32 = 1.2;

/// Código WinAnsi do caractere, se houver.
pub(crate) fn encode_char(c: char) -> Option<u8> {
    let u = c as u32;
    match u {
        0x20..=0x7E | 0xA0..=0xFF => Some(u as u8),
        _ => HIGH
            .iter()
            .position(|&h| h == Some(c))
            .map(|i| 0x80 + i as u8),
    }
}

/// Caractere de um código WinAnsi, se houver.
pub(crate) fn decode_byte(b: u8) -> Option<char> {
    match b {
        0x20..=0x7E | 0xA0..=0xFF => Some(char::from(b)),
        0x80..=0x9F => HIGH[usize::from(b - 0x80)],
        _ => None,
    }
}

/// Largura na Helvetica de um código WinAnsi (milésimos do corpo).
pub(crate) fn code_width(b: u8) -> f32 {
    f32::from(WIDTHS[usize::from(b)])
}

/// Texto em WinAnsi (tabulação vira espaço); devolve o primeiro caractere
/// que não cabe.
pub(crate) fn encode(text: &str) -> Result<Vec<u8>, char> {
    text.chars()
        .map(|c| encode_char(if c == '\t' { ' ' } else { c }).ok_or(c))
        .collect()
}

/// Largura de bytes WinAnsi no corpo `size`, em pontos.
pub(crate) fn width(bytes: &[u8], size: f32) -> f32 {
    bytes
        .iter()
        .map(|&b| f32::from(WIDTHS[b as usize]))
        .sum::<f32>()
        * size
        / 1000.0
}

/// Quebra um parágrafo (já em WinAnsi) em linhas de até `max` pontos, nas
/// palavras; palavra maior que a linha é cortada por caractere. Linear no
/// tamanho do texto.
pub(crate) fn wrap(bytes: &[u8], size: f32, max: f32) -> Vec<Vec<u8>> {
    let w = |b: u8| f32::from(WIDTHS[b as usize]) * size / 1000.0;
    let space = w(b' ');
    let mut lines = Vec::new();
    let mut line: Vec<u8> = Vec::new();
    let mut line_w = 0.0f32;
    for word in bytes.split(|&b| b == b' ') {
        let word_w: f32 = word.iter().map(|&b| w(b)).sum();
        let joined = if line.is_empty() {
            word_w
        } else {
            line_w + space + word_w
        };
        if joined <= max {
            if !line.is_empty() {
                line.push(b' ');
            }
            line.extend_from_slice(word);
            line_w = joined;
            continue;
        }
        if !line.is_empty() {
            lines.push(std::mem::take(&mut line));
            line_w = 0.0;
        }
        // Palavra sozinha maior que a linha: corta por caractere.
        for &b in word {
            let bw = w(b);
            if !line.is_empty() && line_w + bw > max {
                lines.push(std::mem::take(&mut line));
                line_w = 0.0;
            }
            line.push(b);
            line_w += bw;
        }
    }
    lines.push(line);
    lines
}

/// String literal do PDF só com ASCII: `(`, `)`, `\` e quebras escapados,
/// bytes acima de 0x7E em octal (`\ddd`).
pub(crate) fn literal(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() + 2);
    out.push('(');
    for &b in bytes {
        match b {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(b as char);
            }
            0x20..=0x7E => out.push(b as char),
            _ => out.push_str(&format!("\\{b:03o}")),
        }
    }
    out.push(')');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_latin_and_cp1252_and_refuses_the_rest() {
        assert_eq!(
            encode("Ação €").unwrap(),
            vec![b'A', 0xE7, 0xE3, b'o', b' ', 0x80]
        );
        assert_eq!(encode("“ok”").unwrap(), vec![0x93, b'o', b'k', 0x94]);
        assert_eq!(encode("日本"), Err('日'));
        assert_eq!(encode("a\u{0081}"), Err('\u{0081}'));
        assert_eq!(encode("a\tb").unwrap(), b"a b".to_vec());
    }

    #[test]
    fn widths_match_helvetica() {
        // "Hello" = 722 + 556 + 222 + 222 + 556 milésimos.
        assert!((width(b"Hello", 10.0) - 22.78).abs() < 0.01);
    }

    #[test]
    fn wraps_on_words_and_cuts_long_words() {
        let lines = wrap(b"um dois tres quatro", 10.0, 40.0);
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|l| width(l, 10.0) <= 40.0));
        assert_eq!(lines.concat().len() + lines.len() - 1, 19);
        let long = wrap(b"aaaaaaaaaaaaaaaaaaaa", 10.0, 30.0);
        assert!(long.len() > 1 && long.iter().all(|l| width(l, 10.0) <= 30.0));
        assert_eq!(long.concat().len(), 20);
        assert_eq!(wrap(b"", 10.0, 30.0), vec![Vec::<u8>::new()]);
    }

    #[test]
    fn literal_escapes() {
        assert_eq!(literal(b"a(b)\\c"), "(a\\(b\\)\\\\c)");
        assert_eq!(literal(&[0xE7, b'\n']), "(\\347\\012)");
    }
}
