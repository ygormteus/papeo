//! O que a interface precisa do crate (spec 35 etapa 5): pasta nova, texto
//! digitado → conteúdo da célula, e o texto mostrado na grade e no editor.

use crate::formula::eval::{general, parse_number};
use crate::formula::functions::date::ymd_to_serial;
use crate::formula::{display_to_file, file_to_display, parse, to_file, Locale, Value};
use crate::grid::{CellValue, FormulaKind};
use crate::numfmt::{self, Color};
use crate::write::Input;
use crate::{Error, Workbook};

/// Fórmula na forma do arquivo copiada `drow` linhas e `dcol` colunas
/// adiante (colar): as referências relativas acompanham e as que saem da
/// planilha viram `#REF!`. `None` se o texto não for uma fórmula válida.
pub fn offset_formula(file: &str, drow: i64, dcol: i64) -> Option<String> {
    let text = file.strip_prefix('=').unwrap_or(file);
    let expr = parse(text, Locale::En).ok()?;
    Some(to_file(&expr.offset(drow, dcol)))
}

/// Pacote mínimo de uma pasta nova com uma aba (R1), com estilos (para
/// formatar) e sem nada mais.
pub fn blank_xlsx(sheet: &str) -> Vec<u8> {
    xlsx_with(sheet, "A1", "", BASE_XF)
}

/// Formato "Geral" (índice 0 de `cellXfs`).
pub(crate) const BASE_XF: &str =
    r#"<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>"#;

/// Pacote de uma aba com `sheet_data` (as linhas de `<sheetData>`),
/// `dimension` e os formatos de célula `xfs` (o primeiro é o "Geral").
pub(crate) fn xlsx_with(sheet: &str, dimension: &str, sheet_data: &str, xfs: &str) -> Vec<u8> {
    use std::io::Write;
    let xf_count = xfs.matches("<xf ").count();
    let ns = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let decl = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
    let name = crate::xml::escape(sheet);
    let parts: [(&str, String); 6] = [
        (
            "[Content_Types].xml",
            format!(
                r#"{decl}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#
            ),
        ),
        (
            "_rels/.rels",
            format!(
                r#"{decl}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                r#"{decl}<workbook {ns}><bookViews><workbookView/></bookViews><sheets><sheet name="{name}" sheetId="1" r:id="rId1"/></sheets><calcPr calcId="191029"/></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                r#"{decl}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{rel}/styles" Target="styles.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/worksheets/sheet1.xml",
            format!(
                r#"{decl}<worksheet {ns}><dimension ref="{dimension}"/><sheetViews><sheetView workbookViewId="0"/></sheetViews><sheetFormatPr defaultRowHeight="15"/><sheetData>{sheet_data}</sheetData><pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/></worksheet>"#
            ),
        ),
        (
            "xl/styles.xml",
            format!(
                r#"{decl}<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/><color theme="1"/><name val="Calibri"/><family val="2"/><scheme val="minor"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="{xf_count}">{xfs}</cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles><dxfs count="0"/><tableStyles count="0" defaultTableStyle="TableStyleMedium2" defaultPivotStyle="PivotStyleLight16"/></styleSheet>"#
            ),
        ),
    ];
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (n, d) in &parts {
        // Gravação em memória: não falha.
        let _ = z.start_file(*n, opts);
        let _ = z.write_all(d.as_bytes());
    }
    z.finish().map(|c| c.into_inner()).unwrap_or_default()
}

/// Texto digitado na célula ou na barra de fórmula → conteúdo, mais o
/// formato de número a aplicar quando a célula está em "Geral" (data,
/// porcentagem), como o Excel.
#[derive(Clone, Debug, PartialEq)]
pub struct Typed {
    pub input: Input,
    pub format: Option<&'static str>,
}

pub fn parse_input(text: &str, loc: Locale, date1904: bool) -> Result<Typed, Error> {
    let plain = |input| {
        Ok(Typed {
            input,
            format: None,
        })
    };
    if text.is_empty() {
        return plain(Input::Clear);
    }
    // Apóstrofo no começo: texto literal (como o Excel).
    if let Some(rest) = text.strip_prefix('\'') {
        return plain(Input::Text(rest.to_string()));
    }
    if let Some(body) = text.strip_prefix('=').filter(|b| !b.trim().is_empty()) {
        let file = display_to_file(body, loc).map_err(|e| Error::BadFormula { pos: e.pos + 1 })?;
        return plain(Input::Formula(file));
    }
    let t = text.trim();
    if let Some(p) = t.strip_suffix('%') {
        if let Some(n) = parse_number(p.trim(), loc) {
            return Ok(Typed {
                input: Input::Number(n / 100.0),
                format: Some("0%"),
            });
        }
    }
    if let Some(n) = parse_number(t, loc) {
        return plain(Input::Number(n));
    }
    if let Some(serial) = parse_date(t, loc, date1904) {
        return Ok(Typed {
            input: Input::Number(serial),
            format: Some(match loc {
                Locale::PtBr => "dd/mm/yyyy",
                Locale::En => "m/d/yyyy",
            }),
        });
    }
    plain(Input::Text(text.to_string()))
}

/// `dd/mm/aaaa` (pt) ou `m/d/aaaa` (en), também com `-` e ano de 2 dígitos.
fn parse_date(t: &str, loc: Locale, date1904: bool) -> Option<f64> {
    let parts: Vec<&str> = t.split(['/', '-']).collect();
    if parts.len() != 3
        || !parts
            .iter()
            .all(|p| (1..=4).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let n: Vec<i64> = parts
        .iter()
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    // aaaa-mm-dd em qualquer idioma.
    let (y, m, d) = if parts[0].len() == 4 {
        (n[0], n[1], n[2])
    } else {
        let y = if parts[2].len() <= 2 {
            // Como o Excel: 00–29 → 2000–2029; 30–99 → 1930–1999.
            if n[2] < 30 {
                2000 + n[2]
            } else {
                1900 + n[2]
            }
        } else {
            n[2]
        };
        match loc {
            Locale::PtBr => (y, n[1], n[0]),
            Locale::En => (y, n[0], n[1]),
        }
    };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(1900..=9999).contains(&y) {
        return None;
    }
    let s = ymd_to_serial(y, m, d, date1904)?;
    // Data inexistente (31/02) vira outra no cálculo: recusa.
    let (yy, mm, dd) = crate::formula::functions::date::serial_to_ymd(s, date1904)?;
    ((i64::from(yy), i64::from(mm), i64::from(dd)) == (y, m, d)).then_some(s)
}

/// Como a célula aparece na grade.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub text: String,
    /// Cor pedida pelo formato de número (`[Red]`), em `0xRRGGBB`.
    pub color: Option<u32>,
    /// Número (alinha à direita no alinhamento "geral").
    pub number: bool,
    /// Erro ou lógico (centraliza no alinhamento "geral").
    pub centered: bool,
}

impl Workbook {
    /// Texto da célula na grade, com o formato de número e o idioma.
    pub fn shown(&self, sheet: usize, row: u32, col: u32, loc: Locale) -> Option<Shown> {
        let v = self.cell(sheet, row, col)?;
        let style = self.style(v.style);
        let code = match style.num_fmt_id {
            14 | 22 => numfmt::builtin(style.num_fmt_id, loc).map(str::to_string),
            _ => style.num_fmt.clone(),
        };
        let (value, number, centered) = match v.value {
            CellValue::Empty => {
                return Some(Shown {
                    text: String::new(),
                    color: None,
                    number: false,
                    centered: false,
                })
            }
            CellValue::Number(n) => (Value::Number(n), true, false),
            CellValue::Text(t) => (Value::text(t), false, false),
            CellValue::Bool(b) => (Value::Bool(b), false, true),
            CellValue::Error(e) => {
                return Some(Shown {
                    text: error_text(e, loc),
                    color: None,
                    number: false,
                    centered: true,
                })
            }
        };
        if let Value::Bool(b) = value {
            let text = match (b, loc) {
                (true, Locale::PtBr) => "VERDADEIRO",
                (false, Locale::PtBr) => "FALSO",
                (true, Locale::En) => "TRUE",
                (false, Locale::En) => "FALSE",
            };
            return Some(Shown {
                text: text.into(),
                color: None,
                number,
                centered,
            });
        }
        let f = numfmt::format(
            &value,
            code.as_deref().unwrap_or("General"),
            loc,
            self.date1904(),
        );
        let color = f.color.map(|c| match c {
            Color::Rgb(rgb) => rgb,
            Color::Indexed(n) => indexed_color(n),
        });
        Some(Shown {
            text: f.text,
            color,
            number,
            centered,
        })
    }

    /// Conteúdo da célula como dá para gravar de volta com [`Workbook::set`]
    /// (desfazer, copiar). `None`: não cabe numa entrada (lógico ou erro
    /// escritos como valor, fórmula de matriz).
    pub fn input_of(&self, sheet: usize, row: u32, col: u32) -> Option<Input> {
        let Some(v) = self.cell(sheet, row, col) else {
            return Some(Input::Clear);
        };
        if let Some(f) = v.formula {
            if v.formula_kind == Some(FormulaKind::Array) {
                return None;
            }
            let text = if f.is_empty() {
                self.formula_text(sheet, row, col)?
            } else {
                f.to_string()
            };
            return Some(Input::Formula(text));
        }
        match v.value {
            CellValue::Empty => Some(Input::Clear),
            CellValue::Number(n) => Some(Input::Number(n)),
            CellValue::Text(t) => Some(Input::Text(t.to_string())),
            CellValue::Bool(_) | CellValue::Error(_) => None,
        }
    }

    /// O que o editor da célula mostra: a fórmula na forma da tela, ou o
    /// valor como dá para digitar de volta.
    pub fn editor_text(&self, sheet: usize, row: u32, col: u32, loc: Locale) -> String {
        // Célula derramada: a fórmula da origem, só para ler (spec 45, R13).
        if let Some((r, c)) = self.spill_origin(sheet, row, col) {
            return self.editor_text(sheet, r, c, loc);
        }
        let Some(v) = self.cell(sheet, row, col) else {
            return String::new();
        };
        if let Some(f) = v.formula {
            let file = if f.is_empty() {
                self.formula_text(sheet, row, col).unwrap_or_default()
            } else {
                f.to_string()
            };
            return match file_to_display(&file, loc) {
                Some(d) => format!("={d}"),
                None => format!("={file}"),
            };
        }
        match v.value {
            CellValue::Empty => String::new(),
            CellValue::Number(n) => {
                let style = self.style(v.style);
                let code = match style.num_fmt_id {
                    14 | 22 => numfmt::builtin(style.num_fmt_id, loc).map(str::to_string),
                    _ => style.num_fmt.clone(),
                };
                match code.as_deref() {
                    Some(c) if numfmt::is_date_format(c) => {
                        let short = match loc {
                            Locale::PtBr => "dd/mm/yyyy",
                            Locale::En => "m/d/yyyy",
                        };
                        let with_time = n.fract() != 0.0;
                        let code = if with_time {
                            format!("{short} hh:mm:ss")
                        } else {
                            short.to_string()
                        };
                        numfmt::format(&Value::Number(n), &code, loc, self.date1904()).text
                    }
                    Some(c) if c.contains('%') => format!("{}%", general(n * 100.0, loc)),
                    _ => general(n, loc),
                }
            }
            CellValue::Text(t) => {
                // Texto que pareceria número ou fórmula volta com apóstrofo.
                let typed = parse_input(t, loc, self.date1904());
                if t.starts_with('=')
                    || !matches!(
                        typed,
                        Ok(Typed {
                            input: Input::Text(_),
                            ..
                        })
                    )
                {
                    format!("'{t}")
                } else {
                    t.to_string()
                }
            }
            CellValue::Bool(b) => self
                .shown(sheet, row, col, loc)
                .map(|s| s.text)
                .unwrap_or_else(|| b.to_string()),
            CellValue::Error(e) => error_text(e, loc),
        }
    }
}

fn error_text(e: &str, loc: Locale) -> String {
    if loc == Locale::En {
        return e.to_string();
    }
    match e {
        "#DIV/0!" => "#DIV/0!",
        "#N/A" => "#N/D",
        "#NAME?" => "#NOME?",
        "#NULL!" => "#NULO!",
        "#NUM!" => "#NÚM!",
        "#REF!" => "#REF!",
        "#VALUE!" => "#VALOR!",
        other => other,
    }
    .to_string()
}

/// `[ColorN]` (1–56) da paleta padrão.
fn indexed_color(n: u32) -> u32 {
    const P: [u32; 56] = [
        0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x800000,
        0x008000, 0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080, 0x9999FF, 0x993366,
        0xFFFFCC, 0xCCFFFF, 0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF, 0x000080, 0xFF00FF, 0xFFFF00,
        0x00FFFF, 0x800080, 0x800000, 0x008080, 0x0000FF, 0x00CCFF, 0xCCFFFF, 0xCCFFCC, 0xFFFF99,
        0x99CCFF, 0xFF99CC, 0xCC99FF, 0xFFCC99, 0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900,
        0xFF6600, 0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366,
        0x333399, 0x333333,
    ];
    P.get(n.saturating_sub(1) as usize).copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_input() {
        let pt = |t| parse_input(t, Locale::PtBr, false).unwrap();
        assert_eq!(pt("1.234,5").input, Input::Number(1234.5));
        assert_eq!(
            pt("12%"),
            Typed {
                input: Input::Number(0.12),
                format: Some("0%")
            }
        );
        assert_eq!(pt("=SOMA(A1;2)").input, Input::Formula("SUM(A1,2)".into()));
        assert_eq!(pt("'123").input, Input::Text("123".into()));
        assert_eq!(pt("15/03/2024").input, Input::Number(45366.0));
        assert_eq!(pt("31/02/2024").input, Input::Text("31/02/2024".into()));
        assert_eq!(pt("").input, Input::Clear);
        assert_eq!(pt("abc").input, Input::Text("abc".into()));
        let en = parse_input("3/15/2024", Locale::En, false).unwrap();
        assert_eq!(en.input, Input::Number(45366.0));
        assert!(matches!(
            parse_input("=SOMA((", Locale::PtBr, false),
            Err(Error::BadFormula { .. })
        ));
    }

    #[test]
    fn blank_book_opens_edits_and_shows() {
        let mut wb = Workbook::open(blank_xlsx("Planilha1")).unwrap();
        assert_eq!(wb.sheet_name(0), Some("Planilha1"));
        let t = parse_input("15/03/2024", Locale::PtBr, false).unwrap();
        wb.set(0, 1, 1, t.input).unwrap();
        wb.set_format(
            0,
            1..=1,
            1..=1,
            &crate::FormatChange {
                num_fmt: t.format.map(str::to_string),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(wb.shown(0, 1, 1, Locale::PtBr).unwrap().text, "15/03/2024");
        assert_eq!(wb.editor_text(0, 1, 1, Locale::PtBr), "15/03/2024");
        wb.set(0, 2, 1, Input::Formula("A1+1".into())).unwrap();
        assert_eq!(wb.editor_text(0, 2, 1, Locale::PtBr), "=A1+1");
        wb.set(0, 3, 1, Input::Formula("1/0".into())).unwrap();
        assert_eq!(wb.shown(0, 3, 1, Locale::PtBr).unwrap().text, "#DIV/0!");
        wb.set(0, 4, 1, Input::Text("12".into())).unwrap();
        assert_eq!(wb.editor_text(0, 4, 1, Locale::PtBr), "'12");
        let out = wb.save().unwrap();
        assert!(Workbook::open(out).is_ok());
    }

    #[test]
    fn inputs_round_trip_and_formulas_shift() {
        let mut wb = Workbook::open(blank_xlsx("Planilha1")).unwrap();
        wb.set(0, 1, 1, Input::Number(2.5)).unwrap();
        wb.set(0, 1, 2, Input::Text("x".into())).unwrap();
        wb.set(0, 2, 1, Input::Formula("A1*2".into())).unwrap();
        assert_eq!(wb.input_of(0, 1, 1), Some(Input::Number(2.5)));
        assert_eq!(wb.input_of(0, 1, 2), Some(Input::Text("x".into())));
        assert_eq!(wb.input_of(0, 2, 1), Some(Input::Formula("A1*2".into())));
        assert_eq!(wb.input_of(0, 9, 9), Some(Input::Clear));
        assert_eq!(wb.extent(0), (2, 2));
        assert_eq!(
            offset_formula("=A1*$B$2+B1", 2, 1).as_deref(),
            Some("B3*$B$2+C3")
        );
        assert_eq!(offset_formula("A2", -1, 0).as_deref(), Some("A1"));
        assert_eq!(offset_formula("A1", -1, 0).as_deref(), Some("#REF!"));
        assert_eq!(offset_formula("SUM((", 0, 0), None);
    }
}
