//! `numbering.xml` e a contagem das listas como o Word faz: contadores por
//! definição abstrata, reinício dos níveis de baixo, `startOverride` no
//! primeiro uso de cada `numId` e `numStyleLink`.

use std::collections::{HashMap, HashSet};

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use super::props::{children, local, num, on_off, skip, PPr, RPr};
use super::styles::Styles;
use crate::error::{corrupt, Error};
use crate::xml::attr;

const LEVELS: usize = 9;

#[derive(Debug, Clone, Default)]
pub(crate) struct Level {
    pub start: i64,
    pub format: String,
    pub text: String,
    /// `lvlRestart`: reinicia depois de um nível acima deste valor (1 a 9);
    /// `Some(0)` nunca reinicia.
    pub restart: Option<u8>,
    pub legal: bool,
    pub ppr: PPr,
    pub rpr: RPr,
}

#[derive(Debug, Default)]
struct Abstract {
    levels: [Option<Level>; LEVELS],
    style_link: Option<String>,
}

#[derive(Debug, Default)]
struct Num {
    abstract_id: u32,
    start_override: [Option<i64>; LEVELS],
    levels: [Option<Level>; LEVELS],
}

#[derive(Debug, Default)]
pub(crate) struct Numbering {
    abs: HashMap<u32, Abstract>,
    nums: HashMap<u32, Num>,
}

/// Estado da contagem ao longo de uma história (corpo, nota, cabeçalho).
#[derive(Debug, Default)]
pub(crate) struct Counter {
    counts: HashMap<u32, [Option<i64>; LEVELS]>,
    seen: HashSet<u32>,
}

fn parse_level(rd: &mut Reader<&[u8]>, open: bool) -> Result<Level, Error> {
    let mut l = Level {
        format: "decimal".into(),
        ..Level::default()
    };
    if !open {
        return Ok(l);
    }
    children(rd, |rd, e, open| {
        match local(e).as_str() {
            "start" => l.start = num(e, "val").unwrap_or(0),
            "numFmt" => l.format = attr(e, "val").unwrap_or_else(|| "decimal".into()),
            "lvlText" => l.text = attr(e, "val").unwrap_or_default(),
            "lvlRestart" => l.restart = num(e, "val"),
            "isLgl" => l.legal = on_off(e),
            "pPr" => {
                l.ppr = PPr::parse(rd, open, None)?;
                return Ok(());
            }
            "rPr" => {
                l.rpr = RPr::parse(rd, open)?;
                return Ok(());
            }
            _ => {}
        }
        if open {
            skip(rd)?;
        }
        Ok(())
    })?;
    Ok(l)
}

fn level_index(e: &BytesStart) -> Option<usize> {
    num::<usize>(e, "ilvl").filter(|&i| i < LEVELS)
}

impl Numbering {
    pub fn parse(xml: &[u8]) -> Result<Numbering, Error> {
        let mut n = Numbering::default();
        let mut rd = Reader::from_reader(xml);
        loop {
            match rd.read_event().map_err(corrupt)? {
                Event::Start(e) => match e.local_name().as_ref() {
                    "numbering" => {}
                    "abstractNum" => {
                        let id = num(&e, "abstractNumId");
                        let mut a = Abstract::default();
                        children(&mut rd, |rd, c, open| {
                            match local(c).as_str() {
                                "lvl" => {
                                    let i = level_index(c);
                                    let l = parse_level(rd, open)?;
                                    if let Some(i) = i {
                                        a.levels[i] = Some(l);
                                    }
                                    return Ok(());
                                }
                                "numStyleLink" => a.style_link = attr(c, "val"),
                                _ => {}
                            }
                            if open {
                                skip(rd)?;
                            }
                            Ok(())
                        })?;
                        if let Some(id) = id {
                            n.abs.insert(id, a);
                        }
                    }
                    "num" => {
                        let id = num(&e, "numId");
                        let mut m = Num::default();
                        children(&mut rd, |rd, c, open| {
                            match local(c).as_str() {
                                "abstractNumId" => m.abstract_id = num(c, "val").unwrap_or(0),
                                "lvlOverride" => {
                                    let i = level_index(c);
                                    if open {
                                        children(rd, |rd, o, open| {
                                            match (local(o).as_str(), i) {
                                                ("startOverride", Some(i)) => {
                                                    m.start_override[i] = num(o, "val")
                                                }
                                                ("lvl", Some(i)) => {
                                                    m.levels[i] = Some(parse_level(rd, open)?);
                                                    return Ok(());
                                                }
                                                _ => {}
                                            }
                                            if open {
                                                skip(rd)?;
                                            }
                                            Ok(())
                                        })?;
                                    }
                                    return Ok(());
                                }
                                _ => {}
                            }
                            if open {
                                skip(rd)?;
                            }
                            Ok(())
                        })?;
                        if let Some(id) = id {
                            n.nums.insert(id, m);
                        }
                    }
                    _ => skip(&mut rd)?,
                },
                Event::Eof => return Ok(n),
                _ => {}
            }
        }
    }

    /// Definição abstrata efetiva de um `numId`, seguindo `numStyleLink`.
    fn abstract_of(&self, num_id: u32, styles: &Styles) -> Option<(u32, &Abstract)> {
        let mut id = self.nums.get(&num_id)?.abstract_id;
        for _ in 0..4 {
            let a = self.abs.get(&id)?;
            let Some(link) = &a.style_link else {
                return Some((id, a));
            };
            let target = styles.numbering_num_id(link)?;
            let next = self.nums.get(&target)?.abstract_id;
            if next == id {
                return Some((id, a));
            }
            id = next;
        }
        None
    }

    /// Definição abstrata de `num_id`, como está no `w:num`.
    pub fn abstract_id(&self, num_id: u32) -> Option<u32> {
        self.nums.get(&num_id).map(|n| n.abstract_id)
    }

    /// Próximos ids livres de `w:abstractNum` e `w:num`.
    pub fn next_ids(&self) -> (u32, u32) {
        let a = self.abs.keys().max().map_or(0, |m| m.saturating_add(1));
        let n = self.nums.keys().max().map_or(1, |m| m.saturating_add(1));
        (a, n.max(1))
    }

    /// O nível `level` de `num_id` (sobreposição do `num` antes da abstrata).
    pub fn level(&self, styles: &Styles, num_id: u32, level: u8) -> Option<&Level> {
        let i = usize::from(level).min(LEVELS - 1);
        let n = self.nums.get(&num_id)?;
        if let Some(l) = &n.levels[i] {
            return Some(l);
        }
        let (_, a) = self.abstract_of(num_id, styles)?;
        a.levels[i].as_ref()
    }

    /// Conta um parágrafo da lista e devolve o rótulo e se é marcador.
    pub fn next(
        &self,
        styles: &Styles,
        counter: &mut Counter,
        num_id: u32,
        level: u8,
    ) -> Option<(String, bool)> {
        if num_id == 0 {
            return None;
        }
        let i = usize::from(level).min(LEVELS - 1);
        let (abs_id, _) = self.abstract_of(num_id, styles)?;
        let n = self.nums.get(&num_id)?;
        let lvl = self.level(styles, num_id, i as u8)?;
        let first_use = counter.seen.insert(num_id);
        let counts = counter.counts.entry(abs_id).or_insert([None; LEVELS]);
        if first_use {
            for (k, s) in n.start_override.iter().enumerate() {
                if s.is_some() {
                    counts[k] = None;
                }
            }
        }
        let start_of = |k: usize| -> i64 {
            n.start_override[k]
                .unwrap_or_else(|| self.level(styles, num_id, k as u8).map_or(0, |l| l.start))
        };
        counts[i] = Some(match counts[i] {
            Some(c) => c.saturating_add(1),
            None => start_of(i),
        });
        // Níveis de baixo reiniciam conforme o `lvlRestart` de cada um.
        for (k, count) in counts.iter_mut().enumerate().skip(i + 1) {
            let restart = self
                .level(styles, num_id, k as u8)
                .and_then(|l| l.restart)
                .map_or(k, usize::from);
            if i < restart {
                *count = None;
            }
        }
        if lvl.format == "bullet" {
            return Some((bullet(&lvl.text, lvl.rpr.font.as_deref()), true));
        }
        if lvl.format == "none" {
            return Some((placeholders(&lvl.text, |_| String::new()), false));
        }
        let label = placeholders(&lvl.text, |k| {
            if k > i {
                return String::new();
            }
            let value = counts[k].unwrap_or_else(|| start_of(k));
            let format = if lvl.legal {
                "decimal".to_string()
            } else {
                self.level(styles, num_id, k as u8)
                    .map_or_else(|| "decimal".into(), |l| l.format.clone())
            };
            format_number(value, &format)
        });
        Some((label, false))
    }
}

/// Troca `%1`…`%9` em `lvlText`.
fn placeholders(text: &str, mut value: impl FnMut(usize) -> String) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            if let Some(d) = chars.peek().and_then(|d| d.to_digit(10)) {
                chars.next();
                if (1..=9).contains(&d) {
                    out.push_str(&value(d as usize - 1));
                }
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// Marcador: caracteres das fontes de símbolo (área privada `F0xx`)
/// trocados pelo equivalente Unicode.
fn bullet(text: &str, font: Option<&str>) -> String {
    text.chars().map(|c| symbol_char(c as u32, font)).collect()
}

/// Caractere de `w:sym` ou de marcador. As fontes Symbol e Wingdings usam a
/// área privada `F0xx` (ou o código baixo); viram o equivalente Unicode.
pub(crate) fn symbol_char(code: u32, font: Option<&str>) -> char {
    let font = font.unwrap_or("").to_ascii_lowercase();
    let symbolic = font.contains("symbol") || font.contains("wingdings");
    let low = if (0xF000..=0xF0FF).contains(&code) {
        code - 0xF000
    } else if symbolic && code < 0x100 {
        code
    } else {
        return char::from_u32(code).unwrap_or('\u{FFFD}');
    };
    if font.contains("wingdings") {
        match low {
            0xA7 => '▪',
            0xD8 => '➢',
            0x76 => '❖',
            0xFC => '✓',
            0x6E => '■',
            0x71 => '❑',
            0xA8 => '◻',
            _ => '•',
        }
    } else {
        match low {
            0xB7 => '•',
            0x2D => '−',
            0xDE => '⇒',
            0xAE => '→',
            _ => '•',
        }
    }
}

pub(crate) fn format_number(n: i64, format: &str) -> String {
    match format {
        "decimalZero" if (0..10).contains(&n) => format!("0{n}"),
        "upperRoman" => roman(n).unwrap_or_else(|| n.to_string()),
        "lowerRoman" => roman(n).map_or_else(|| n.to_string(), |r| r.to_lowercase()),
        "upperLetter" => letter(n).unwrap_or_else(|| n.to_string()),
        "lowerLetter" => letter(n).map_or_else(|| n.to_string(), |r| r.to_lowercase()),
        "ordinal" => format!("{n}º"),
        _ => n.to_string(),
    }
}

fn roman(mut n: i64) -> Option<String> {
    if !(1..=3999).contains(&n) {
        return None;
    }
    const T: [(i64, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut s = String::new();
    for (v, r) in T {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    Some(s)
}

/// Letras do Word: A…Z, AA, BB… (a letra repete).
fn letter(n: i64) -> Option<String> {
    if !(1..=780).contains(&n) {
        return None;
    }
    let c = (b'A' + ((n - 1) % 26) as u8) as char;
    Some(std::iter::repeat_n(c, ((n - 1) / 26 + 1) as usize).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(format_number(4, "upperRoman"), "IV");
        assert_eq!(format_number(14, "lowerRoman"), "xiv");
        assert_eq!(format_number(1, "lowerLetter"), "a");
        assert_eq!(format_number(27, "lowerLetter"), "aa");
        assert_eq!(format_number(28, "upperLetter"), "BB");
        assert_eq!(format_number(3, "decimalZero"), "03");
        assert_eq!(format_number(0, "upperRoman"), "0");
        assert_eq!(placeholders("%1.%2.", |k| (k + 1).to_string()), "1.2.");
        assert_eq!(bullet("\u{F0B7}", Some("Symbol")), "•");
        assert_eq!(bullet("\u{F0A7}", Some("Wingdings")), "▪");
        assert_eq!(bullet("o", Some("Courier New")), "o");
    }
}
