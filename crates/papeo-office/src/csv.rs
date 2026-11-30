//! Arquivos `.csv` (spec 35 R25, R26). Ler vira um pacote `.xlsx` de uma aba
//! (o editor só conhece pastas de trabalho); gravar escreve os valores
//! mostrados de uma aba.

use std::fmt::Write as _;

use crate::formula::Locale;
use crate::ui::{parse_input, xlsx_with, BASE_XF};
use crate::workbook::{MAX_CELLS, MAX_TEXT_CHARS};
use crate::write::Input;
use crate::xml::{col_name, escape, MAX_COL, MAX_ROW};
use crate::{Error, Workbook};

/// Formatos de célula do pacote lido: Geral, data curta do idioma (14) e
/// porcentagem (9).
const XF_DATE: u32 = 1;
const XF_PERCENT: u32 = 2;

/// Maior `.csv` aceito: a conversão passa por texto, XML e modelo, cerca de
/// dez vezes o arquivo na memória no pico.
pub const MAX_CSV_BYTES: u64 = 100 * 1024 * 1024;

/// Maior grade (linhas × colunas) gravada num `.csv`.
const MAX_CSV_GRID: u64 = 50_000_000;

/// Separador de campo de um arquivo gravado.
pub fn csv_separator(loc: Locale) -> char {
    match loc {
        Locale::PtBr => ';',
        Locale::En => ',',
    }
}

/// `.csv` → pacote `.xlsx` com uma aba chamada `sheet`. Números, porcentagens
/// e datas na forma do idioma viram números (como o Excel); o resto fica
/// texto, inclusive o que começa com `=` (nada de fórmula vinda de fora,
/// R21), números com zero à esquerda (CEP, CPF) e os de mais de 15 dígitos
/// (o Excel perderia os últimos).
pub fn csv_to_xlsx(bytes: &[u8], loc: Locale, sheet: &str) -> Result<Vec<u8>, Error> {
    if bytes.len() as u64 > MAX_CSV_BYTES {
        return Err(Error::TooLarge);
    }
    let text = decode(bytes);
    let (sep, body) = separator(&text, loc);
    let mut out = Rows {
        data: String::with_capacity(body.len() * 2),
        rows: 0,
        cells: 0,
        last_col: 0,
    };
    let mut failed = None;
    each_record(body, sep, |fields| match out.push(fields, loc) {
        Ok(()) => true,
        Err(e) => {
            failed = Some(e);
            false
        }
    });
    if let Some(e) = failed {
        return Err(e);
    }
    let Rows {
        data,
        rows,
        cells,
        last_col,
    } = out;
    let dimension = if cells == 0 {
        "A1".to_string()
    } else {
        format!("A1:{}{rows}", col_name(last_col))
    };
    let xfs = format!(
        r#"{BASE_XF}<xf numFmtId="14" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/><xf numFmtId="9" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/>"#
    );
    Ok(xlsx_with(sheet, &dimension, &data, &xfs))
}

/// `<sheetData>` em construção.
struct Rows {
    data: String,
    rows: u32,
    cells: usize,
    last_col: u32,
}

impl Rows {
    fn push(&mut self, fields: &[String], loc: Locale) -> Result<(), Error> {
        if self.rows == MAX_ROW || fields.len() > MAX_COL as usize {
            return Err(Error::TooLarge);
        }
        self.rows += 1;
        let r = self.rows;
        let mut row = String::new();
        for (j, field) in fields.iter().enumerate() {
            if field.is_empty() {
                continue;
            }
            let c = j as u32 + 1;
            let at = format!("{}{r}", col_name(c));
            match cell(field, loc) {
                Cell::Number(n, xf) => {
                    let _ = match xf {
                        0 => write!(row, r#"<c r="{at}"><v>{n}</v></c>"#),
                        _ => write!(row, r#"<c r="{at}" s="{xf}"><v>{n}</v></c>"#),
                    };
                }
                Cell::Text => {
                    if field.chars().count() > MAX_TEXT_CHARS {
                        return Err(Error::TooLong);
                    }
                    let clean: String = field
                        .chars()
                        .map(|ch| match ch {
                            '\t' | '\n' | '\r' => ch,
                            // XML não aceita os demais controles.
                            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {
                                '\u{FFFD}'
                            }
                            c => c,
                        })
                        .collect();
                    let _ = write!(
                        row,
                        r#"<c r="{at}" t="inlineStr"><is><t xml:space="preserve">{}</t></is></c>"#,
                        escape(&clean)
                    );
                }
            }
            self.cells += 1;
            self.last_col = self.last_col.max(c);
        }
        if self.cells > MAX_CELLS {
            return Err(Error::TooLarge);
        }
        if !row.is_empty() {
            let _ = write!(self.data, r#"<row r="{r}">{row}</row>"#);
        }
        Ok(())
    }
}

enum Cell {
    /// Valor e formato (`XF_*` ou 0).
    Number(f64, u32),
    Text,
}

fn cell(field: &str, loc: Locale) -> Cell {
    let t = field.trim();
    let digits = t.strip_prefix(['-', '+']).unwrap_or(t);
    let only_digits = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    // Mais de 15 dígitos também com milhar ou decimal (`1.234.567…`).
    let numeric = t
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b',' | b' '));
    let long = numeric && t.bytes().filter(u8::is_ascii_digit).count() > 15;
    let keep_text = field.starts_with(['=', '\''])
        || long
        || (only_digits && digits.len() > 1 && digits.starts_with('0'));
    if keep_text {
        return Cell::Text;
    }
    match parse_input(field, loc, false) {
        Ok(typed) => match typed.input {
            Input::Number(n) => {
                let xf = match typed.format {
                    Some("0%") => XF_PERCENT,
                    Some(_) => XF_DATE,
                    None => 0,
                };
                Cell::Number(n, xf)
            }
            _ => Cell::Text,
        },
        Err(_) => Cell::Text,
    }
}

/// UTF-8 (com ou sem BOM), UTF-16 com BOM ou, se não for UTF-8 válido,
/// Windows-1252 (o "ANSI" do Excel em português e inglês).
fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    let utf16 = |rest: &[u8], be: bool| {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&p| {
                if be {
                    u16::from_be_bytes(p)
                } else {
                    u16::from_le_bytes(p)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, false);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, true);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| cp1252(b)).collect(),
    }
}

/// Windows-1252: 0x80–0x9F têm caracteres próprios; o resto é Latin-1.
fn cp1252(b: u8) -> char {
    const HIGH: [u16; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160,
        0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013,
        0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
    ];
    match b {
        0x80..=0x9F => char::from_u32(u32::from(HIGH[usize::from(b - 0x80)])).unwrap_or('\u{FFFD}'),
        _ => char::from(b),
    }
}

/// Separador e o texto a ler. A linha `sep=X` do Excel manda; senão, o
/// candidato que divide as primeiras linhas no mesmo número de campos (o
/// maior número vence; empate: tabulação, `;`, `,`). Uma coluna só: o do
/// idioma (tanto faz).
fn separator(text: &str, loc: Locale) -> (char, &str) {
    let first_end = text.find(['\r', '\n']).unwrap_or(text.len());
    let first = &text[..first_end];
    if let Some(sep) = first
        .get(..4)
        .filter(|p| p.eq_ignore_ascii_case("sep="))
        .and_then(|_| {
            let mut ch = first[4..].chars();
            ch.next().filter(|_| ch.next().is_none())
        })
    {
        let rest = &text[first_end..];
        let rest = rest
            .strip_prefix("\r\n")
            .or_else(|| rest.strip_prefix(['\r', '\n']))
            .unwrap_or(rest);
        return (sep, rest);
    }
    // Amostra: até 64 KB, cortada no fim de uma linha.
    let mut end = text.len().min(64 * 1024);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    if end < text.len() {
        end = text[..end].rfind('\n').map_or(end, |i| i + 1);
    }
    let sample = &text[..end];
    let mut best = (csv_separator(loc), (0usize, 0usize));
    for sep in ['\t', ';', ','] {
        let mut recs: Vec<usize> = Vec::new();
        each_record(sample, sep, |f| {
            recs.push(f.len());
            recs.len() < 50
        });
        let Some(n) = recs.first().copied().filter(|&n| n > 1) else {
            continue;
        };
        let same = recs.iter().filter(|&&r| r == n).count();
        if (same, n) > best.1 {
            best = (sep, (same, n));
        }
    }
    (best.0, text)
}

/// Registros e campos (RFC 4180, tolerante): aspas só no começo do campo,
/// `""` dentro delas é uma aspa, quebras de linha `\r\n`, `\n` ou `\r`. Um
/// registro por vez (o arquivo não vira uma lista inteira na memória); `f`
/// devolve `false` para parar.
fn each_record(text: &str, sep: char, mut f: impl FnMut(&[String]) -> bool) {
    let mut rec: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    let mut at_start = true;
    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }
        match ch {
            '"' if at_start => {
                quoted = true;
                at_start = false;
            }
            c if c == sep => {
                rec.push(std::mem::take(&mut field));
                at_start = true;
                // Linha só de separadores: para antes de a lista crescer sem
                // limite (`f` recusa mais de `MAX_COL` campos).
                if rec.len() > MAX_COL as usize {
                    f(&rec);
                    return;
                }
            }
            '\r' | '\n' => {
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                rec.push(std::mem::take(&mut field));
                if !f(&rec) {
                    return;
                }
                rec.clear();
                at_start = true;
            }
            c => {
                field.push(c);
                at_start = false;
            }
        }
    }
    if !at_start || !field.is_empty() || !rec.is_empty() {
        rec.push(field);
        f(&rec);
    }
}

impl Workbook {
    /// Valores da aba como aparecem na grade (formato de número e idioma),
    /// em UTF-8 com BOM, separados por `;` (pt) ou `,` (en), linhas com
    /// CRLF (R26). Fórmulas, formatos e as outras abas ficam de fora.
    pub fn to_csv(&self, sheet: usize, loc: Locale) -> Result<Vec<u8>, Error> {
        if sheet >= self.sheet_count() {
            return Err(Error::NoSheet);
        }
        let sep = csv_separator(loc);
        let (rows, cols) = self.extent(sheet);
        // A grade é densa no arquivo: célula longe de A1 incharia a saída.
        if u64::from(rows) * u64::from(cols) > MAX_CSV_GRID {
            return Err(Error::TooLarge);
        }
        let mut out = String::from("\u{FEFF}");
        let mut line: Vec<String> = Vec::new();
        for r in 1..=rows {
            line.clear();
            line.resize(cols as usize, String::new());
            for (_, c, _) in self.cells_in(sheet, r..=r, 1..=cols) {
                if let Some(shown) = self.shown(sheet, r, c, loc) {
                    line[c as usize - 1] = shown.text;
                }
            }
            for (i, f) in line.iter().enumerate() {
                if i > 0 {
                    out.push(sep);
                }
                if f.contains([sep, '"', '\r', '\n']) {
                    out.push('"');
                    out.push_str(&f.replace('"', "\"\""));
                    out.push('"');
                } else {
                    out.push_str(f);
                }
            }
            out.push_str("\r\n");
        }
        Ok(out.into_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CellValue;

    fn open(bytes: &[u8], loc: Locale) -> Workbook {
        let x = csv_to_xlsx(bytes, loc, "Plan1").expect("csv");
        let mut wb = Workbook::open(x).expect("xlsx");
        wb.set_locale(loc);
        wb
    }

    fn text(wb: &Workbook, r: u32, c: u32) -> String {
        match wb.cell(0, r, c).map(|v| v.value) {
            Some(CellValue::Text(t)) => t.to_string(),
            other => panic!("{r},{c}: {other:?}"),
        }
    }

    fn num(wb: &Workbook, r: u32, c: u32) -> f64 {
        match wb.cell(0, r, c).map(|v| v.value) {
            Some(CellValue::Number(n)) => n,
            other => panic!("{r},{c}: {other:?}"),
        }
    }

    fn shown(wb: &Workbook, r: u32, c: u32, loc: Locale) -> String {
        wb.shown(0, r, c, loc).map(|s| s.text).unwrap_or_default()
    }

    #[test]
    fn separators() {
        // `;` com vírgula decimal (pt), `,` (en), tabulação e `sep=`.
        let wb = open(b"nome;valor\nAna;1,5\nBia;2,25\n", Locale::PtBr);
        assert_eq!(
            (text(&wb, 1, 2), num(&wb, 2, 2), num(&wb, 3, 2)),
            ("valor".into(), 1.5, 2.25)
        );
        let wb = open(b"name,value\nAna,1.5\nBia,\"1,234.5\"\n", Locale::En);
        assert_eq!((num(&wb, 2, 2), num(&wb, 3, 2)), (1.5, 1234.5));
        let wb = open(b"a\tb;c\n1\t2,5\n", Locale::PtBr);
        assert_eq!((text(&wb, 1, 2), num(&wb, 2, 2)), ("b;c".into(), 2.5));
        let wb = open(b"sep=,\r\na;b,c\r\n", Locale::PtBr);
        assert_eq!(
            (text(&wb, 1, 1), text(&wb, 1, 2)),
            ("a;b".into(), "c".into())
        );
        // Uma coluna: nada a dividir.
        let wb = open(b"um\ndois\n", Locale::En);
        assert_eq!(
            (text(&wb, 1, 1), text(&wb, 2, 1)),
            ("um".into(), "dois".into())
        );
        // Empate entre `;` e `,`: fica o `;` (a vírgula é o decimal em pt).
        let wb = open(b"a;1,5\nb;2,5\n", Locale::En);
        assert_eq!(text(&wb, 1, 2), "1,5");
    }

    #[test]
    fn encodings() {
        let wb = open("\u{FEFF}ação;é\n".as_bytes(), Locale::PtBr);
        assert_eq!(
            (text(&wb, 1, 1), text(&wb, 1, 2)),
            ("ação".into(), "é".into())
        );
        let wb = open("ação;€\n".as_bytes(), Locale::PtBr);
        assert_eq!(text(&wb, 1, 2), "€");
        // Windows-1252: "ação;€" e aspas curvas.
        let wb = open(b"a\xe7\xe3o;\x80;\x93x\x94\n", Locale::PtBr);
        assert_eq!(
            (text(&wb, 1, 1), text(&wb, 1, 2), text(&wb, 1, 3)),
            ("ação".into(), "€".into(), "\u{201C}x\u{201D}".into())
        );
        let mut le = vec![0xFF, 0xFE];
        le.extend("x\té\n".encode_utf16().flat_map(u16::to_le_bytes));
        let wb = open(&le, Locale::En);
        assert_eq!((text(&wb, 1, 1), text(&wb, 1, 2)), ("x".into(), "é".into()));
    }

    #[test]
    fn quotes_and_lines() {
        let wb = open(
            b"\"a;b\";\"diz \"\"oi\"\"\";\"linha1\r\nlinha2\"\r\n\r\nfim;;x",
            Locale::PtBr,
        );
        assert_eq!(text(&wb, 1, 1), "a;b");
        assert_eq!(text(&wb, 1, 2), "diz \"oi\"");
        assert_eq!(text(&wb, 1, 3), "linha1\r\nlinha2");
        assert!(wb.cell(0, 2, 1).is_none(), "linha vazia continua vazia");
        assert_eq!(
            (text(&wb, 3, 1), text(&wb, 3, 3)),
            ("fim".into(), "x".into())
        );
        assert!(wb.cell(0, 3, 2).is_none());
        assert_eq!(wb.extent(0), (3, 3));
    }

    #[test]
    fn numbers_dates_and_texts_by_locale() {
        let pt = open(
            b"1.234,5;10%;29/11/2026;=1+1;0123;12345678901234567;-7;R$ 3,50;texto\n",
            Locale::PtBr,
        );
        assert_eq!(num(&pt, 1, 1), 1234.5);
        assert!((num(&pt, 1, 2) - 0.1).abs() < 1e-12);
        assert_eq!(shown(&pt, 1, 2, Locale::PtBr), "10%");
        assert_eq!(shown(&pt, 1, 3, Locale::PtBr), "29/11/2026");
        assert_eq!(text(&pt, 1, 4), "=1+1");
        assert!(pt.cell(0, 1, 4).unwrap().formula.is_none());
        assert_eq!(text(&pt, 1, 5), "0123");
        assert_eq!(text(&pt, 1, 6), "12345678901234567");
        let pt2 = open(b"1.234.567.890.123.456;123.456.789.012.345\n", Locale::PtBr);
        assert_eq!(text(&pt2, 1, 1), "1.234.567.890.123.456");
        assert_eq!(num(&pt2, 1, 2), 123_456_789_012_345.0);
        assert_eq!(num(&pt, 1, 7), -7.0);
        assert_eq!(num(&pt, 1, 8), 3.5);
        assert_eq!(text(&pt, 1, 9), "texto");
        // Em inglês, `1.234,5` não é número e a data é m/d/aaaa.
        let en = open(b"\"1.234,5\",11/29/2026,1.5,0\n", Locale::En);
        assert_eq!(text(&en, 1, 1), "1.234,5");
        assert_eq!(shown(&en, 1, 2, Locale::En), "11/29/2026");
        assert_eq!(shown(&en, 1, 2, Locale::PtBr), "29/11/2026");
        assert_eq!((num(&en, 1, 3), num(&en, 1, 4)), (1.5, 0.0));
    }

    #[test]
    fn controls_and_empty_files() {
        let wb = open(b"a\x01b\n", Locale::En);
        assert_eq!(text(&wb, 1, 1), "a\u{FFFD}b");
        let mut wide = vec![b';'; 20_000];
        wide.push(b'x');
        assert_eq!(csv_to_xlsx(&wide, Locale::PtBr, "P"), Err(Error::TooLarge));
        let wb = open(b"", Locale::PtBr);
        assert_eq!(wb.extent(0), (0, 0));
        assert_eq!(wb.sheet_name(0), Some("Plan1"));
    }

    #[test]
    fn writes_shown_values_of_one_sheet() {
        let mut wb = open(
            b"nome;valor;data\nAna;1,5;29/11/2026\n\"a;b\";10%;\"x\"\"y\"\n",
            Locale::PtBr,
        );
        wb.set(0, 4, 2, Input::Formula("B2*2".into())).unwrap();
        wb.add_sheet("Outra").unwrap();
        wb.set(1, 1, 1, Input::Text("fora".into())).unwrap();
        let pt = String::from_utf8(wb.to_csv(0, Locale::PtBr).unwrap()).unwrap();
        assert_eq!(
            pt,
            "\u{FEFF}nome;valor;data\r\nAna;1,5;29/11/2026\r\n\"a;b\";10%;\"x\"\"y\"\r\n;3;\r\n"
        );
        let en = String::from_utf8(wb.to_csv(0, Locale::En).unwrap()).unwrap();
        assert_eq!(
            en,
            "\u{FEFF}nome,valor,data\r\nAna,1.5,11/29/2026\r\na;b,10%,\"x\"\"y\"\r\n,3,\r\n"
        );
        assert_eq!(wb.to_csv(2, Locale::En), Err(Error::NoSheet));
        let mut far = open(b"a\n", Locale::En);
        far.set(0, 1_048_576, 16_384, Input::Number(1.0)).unwrap();
        assert_eq!(far.to_csv(0, Locale::En), Err(Error::TooLarge));
        // Reabrir dá os mesmos valores.
        let back = open(pt.as_bytes(), Locale::PtBr);
        assert_eq!((num(&back, 2, 2), num(&back, 4, 2)), (1.5, 3.0));
        assert_eq!(shown(&back, 2, 3, Locale::PtBr), "29/11/2026");
        assert_eq!(text(&back, 3, 3), "x\"y");
    }
}

#[cfg(test)]
mod perf {
    use super::*;

    /// `cargo test -p papeo-office --release --lib csv::perf -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn hundred_thousand_rows() {
        let mut s = String::new();
        for i in 0..100_000 {
            s.push_str(&format!(
                "{i};nome {i};{},5;01/02/2024;x;y;z;{i};a;b\n",
                i * 3
            ));
        }
        let t = std::time::Instant::now();
        let x = csv_to_xlsx(s.as_bytes(), Locale::PtBr, "P").unwrap();
        let conv = t.elapsed();
        let wb = Workbook::open(x).unwrap();
        let open = t.elapsed();
        let out = wb.to_csv(0, Locale::PtBr).unwrap();
        eprintln!(
            "csv {} MB: converter {conv:?}, abrir {open:?}, gravar {:?} ({} MB)",
            s.len() >> 20,
            t.elapsed() - open,
            out.len() >> 20
        );
    }
}
