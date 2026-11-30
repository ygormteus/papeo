//! Forma da aba (spec 35 R5): larguras de coluna, alturas de linha, painéis
//! congelados e mesclas — lidos junto com a grade e gravados reescrevendo
//! só os elementos correspondentes.

use std::collections::BTreeMap;

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use crate::error::{corrupt, Error};
use crate::formula::adjust::{adjust_area, adjust_index, Axis, Op};
use crate::xml::{attr, col_name, escape, parse_ref, prefix_of};

/// Faixa de colunas de `<cols>`, com os atributos como vieram.
#[derive(Clone, Debug, PartialEq)]
pub struct ColRange {
    pub min: u32,
    pub max: u32,
    /// Atributos além de `min`/`max`, na ordem do arquivo.
    pub attrs: Vec<(String, String)>,
}

impl ColRange {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(a, _)| a == k)
            .map(|(_, v)| v.as_str())
    }

    pub fn width(&self) -> Option<f64> {
        self.get("width").and_then(|w| w.trim().parse().ok())
    }

    pub fn hidden(&self) -> bool {
        matches!(self.get("hidden"), Some("1" | "true"))
    }

    fn set(&mut self, k: &str, v: Option<String>) {
        let at = self.attrs.iter().position(|(a, _)| a == k);
        match (at, v) {
            (Some(i), Some(v)) => self.attrs[i].1 = v,
            (Some(i), None) => {
                self.attrs.remove(i);
            }
            (None, Some(v)) => self.attrs.push((k.to_string(), v)),
            (None, None) => {}
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RowInfo {
    /// Altura em pontos quando personalizada.
    pub height: Option<f64>,
    pub hidden: bool,
}

/// Retângulo `(r1, c1, r2, c2)`.
pub type Area = (u32, u32, u32, u32);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SheetLayout {
    pub default_col_width: Option<f64>,
    pub default_row_height: Option<f64>,
    pub cols: Vec<ColRange>,
    /// Só linhas com altura própria ou ocultas.
    pub rows: BTreeMap<u32, RowInfo>,
    /// Linhas e colunas congeladas (`None`: sem painel congelado).
    pub freeze: Option<(u32, u32)>,
    pub merges: Vec<Area>,
}

pub(crate) fn area_text(a: &Area) -> String {
    if (a.0, a.1) == (a.2, a.3) {
        format!("{}{}", col_name(a.1), a.0)
    } else {
        format!("{}{}:{}{}", col_name(a.1), a.0, col_name(a.3), a.2)
    }
}

pub(crate) fn parse_area(r: &str) -> Option<Area> {
    let (a, b) = r.split_once(':').unwrap_or((r, r));
    let (r1, c1) = parse_ref(a.trim())?;
    let (r2, c2) = parse_ref(b.trim())?;
    Some((r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2)))
}

impl SheetLayout {
    /// Lê o que a leitura da grade não lê (tudo fora de `sheetData`, mais
    /// a altura das linhas, passada por `row`).
    pub(crate) fn element(&mut self, e: &BytesStart) {
        match e.local_name().as_ref() {
            "sheetFormatPr" => {
                self.default_col_width = attr(e, "defaultColWidth").and_then(|v| v.parse().ok());
                self.default_row_height = attr(e, "defaultRowHeight").and_then(|v| v.parse().ok());
            }
            "col" => {
                let num = |k| attr(e, k).and_then(|v| v.trim().parse::<u32>().ok());
                if let (Some(min), Some(max)) = (num("min"), num("max")) {
                    let attrs = e
                        .attributes()
                        .with_checks(false)
                        .flatten()
                        .filter(|a| !matches!(a.key.as_ref(), "min" | "max"))
                        .map(|a| {
                            (
                                a.key.as_ref().to_string(),
                                a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                    .map(|v| v.into_owned())
                                    .unwrap_or_default(),
                            )
                        })
                        .collect();
                    self.cols.push(ColRange { min, max, attrs });
                }
            }
            "pane" if attr(e, "state").is_some_and(|s| s.starts_with("frozen")) => {
                let n = |k| {
                    attr(e, k)
                        .and_then(|v| v.trim().parse::<f64>().ok())
                        .map_or(0, |v| v.max(0.0) as u32)
                };
                let (cols, rows) = (n("xSplit"), n("ySplit"));
                if rows > 0 || cols > 0 {
                    self.freeze = Some((rows, cols));
                }
            }
            "mergeCell" => {
                if let Some(a) = attr(e, "ref").and_then(|r| parse_area(&r)) {
                    self.merges.push(a);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn row(&mut self, r: u32, e: &BytesStart) {
        let custom = matches!(attr(e, "customHeight").as_deref(), Some("1" | "true"));
        let hidden = matches!(attr(e, "hidden").as_deref(), Some("1" | "true"));
        let height = attr(e, "ht")
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|_| custom);
        if height.is_some() || hidden {
            self.rows.insert(r, RowInfo { height, hidden });
        }
    }

    /// Largura da coluna (`None`: padrão).
    pub fn col_width(&self, col: u32) -> Option<f64> {
        self.cols
            .iter()
            .find(|c| c.min <= col && col <= c.max)
            .and_then(ColRange::width)
    }

    /// Muda a largura das colunas `min..=max` (`None`: volta ao padrão),
    /// dividindo as faixas existentes e mantendo os outros atributos.
    pub(crate) fn set_width(&mut self, min: u32, max: u32, width: Option<f64>) {
        let mut out: Vec<ColRange> = Vec::new();
        for c in self.cols.drain(..) {
            if c.max < min || c.min > max {
                out.push(c);
                continue;
            }
            if c.min < min {
                out.push(ColRange {
                    max: min - 1,
                    ..c.clone()
                });
            }
            let mut mid = ColRange {
                min: c.min.max(min),
                max: c.max.min(max),
                attrs: c.attrs.clone(),
            };
            mid.set("width", width.map(|w| format!("{w}")));
            mid.set("customWidth", width.map(|_| "1".into()));
            out.push(mid);
            if c.max > max {
                out.push(ColRange { min: max + 1, ..c });
            }
        }
        // Colunas sem faixa ainda.
        if let Some(w) = width {
            let mut c = min;
            while c <= max {
                let covered = out.iter().any(|r| r.min <= c && c <= r.max);
                if covered {
                    c += 1;
                    continue;
                }
                let mut end = c;
                while end < max && !out.iter().any(|r| r.min <= end + 1 && end < r.max) {
                    end += 1;
                }
                out.push(ColRange {
                    min: c,
                    max: end,
                    attrs: vec![
                        ("width".into(), format!("{w}")),
                        ("customWidth".into(), "1".into()),
                    ],
                });
                c = end + 1;
            }
        }
        // Faixas que ficaram sem nada (só largura tirada) saem.
        out.retain(|r| !r.attrs.is_empty());
        out.sort_by_key(|r| r.min);
        self.cols = out;
    }

    /// Acompanha uma inserção/exclusão nesta aba.
    pub(crate) fn shift(&mut self, op: &Op, axis: Axis) {
        match axis {
            Axis::Rows => {
                let rows = std::mem::take(&mut self.rows);
                self.rows = rows
                    .into_iter()
                    .filter_map(|(r, i)| Some((adjust_index(r, axis, op)?, i)))
                    .collect();
            }
            Axis::Cols => {
                self.cols = self
                    .cols
                    .drain(..)
                    .filter_map(|c| {
                        let a =
                            adjust_area(&format!("{}:{}", col_name(c.min), col_name(c.max)), op)?;
                        let (x, y) = a.split_once(':').unwrap_or((&a, &a));
                        let col = |s: &str| {
                            let l: String = s.chars().filter(char::is_ascii_alphabetic).collect();
                            parse_ref(&format!("{l}1")).map(|p| p.1)
                        };
                        Some(ColRange {
                            min: col(x)?,
                            max: col(y)?,
                            attrs: c.attrs,
                        })
                    })
                    .collect();
            }
        }
        self.merges = self
            .merges
            .iter()
            .filter_map(|m| parse_area(&adjust_area(&area_text(m), op)?))
            .filter(|m| (m.0, m.1) != (m.2, m.3))
            .collect();
    }
}

// ---- Gravação ----

/// Elementos que o esquema põe depois de `<cols>` (antes vem `sheetFormatPr`).
const AFTER_COLS: [&str; 1] = ["sheetData"];
/// Elementos que o esquema põe depois de `<mergeCells>`.
const AFTER_MERGES: [&str; 22] = [
    "phoneticPr",
    "conditionalFormatting",
    "dataValidations",
    "hyperlinks",
    "printOptions",
    "pageMargins",
    "pageSetup",
    "headerFooter",
    "rowBreaks",
    "colBreaks",
    "customProperties",
    "cellWatches",
    "ignoredErrors",
    "smartTags",
    "drawing",
    "legacyDrawing",
    "legacyDrawingHF",
    "picture",
    "oleObjects",
    "controls",
    "webPublishItems",
    "tableParts",
];

/// Troca (ou cria, ou tira se `new` for vazio) o elemento de nível 1 `name`,
/// criando-o antes do primeiro de `before` (ou antes de `extLst`/fim).
fn replace_top(xml: &[u8], name: &str, new: &str, before: &[&str]) -> Result<Vec<u8>, Error> {
    let mut rd = Reader::from_reader(xml);
    let mut depth = 0u32;
    let mut insert_at: Option<usize> = None;
    loop {
        let start = rd.buffer_position() as usize;
        let ev = rd.read_event().map_err(corrupt)?;
        let end = rd.buffer_position() as usize;
        match ev {
            Event::Start(e) | Event::Empty(e) if depth == 1 => {
                let empty = xml[start..end].ends_with(b"/>");
                let n = e.local_name();
                let n = n.as_ref();
                if n == name {
                    let close = if empty { end } else { skip(&mut rd)? };
                    let mut out = xml[..start].to_vec();
                    out.extend_from_slice(new.as_bytes());
                    out.extend_from_slice(&xml[close..]);
                    return Ok(out);
                }
                if insert_at.is_none() && (before.contains(&n) || n == "extLst") {
                    insert_at = Some(start);
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::Start(_) => depth += 1,
            Event::End(_) => {
                if depth == 1 && insert_at.is_none() {
                    insert_at = Some(start);
                }
                depth = depth.saturating_sub(1);
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let at = insert_at.ok_or_else(|| corrupt("worksheet not closed"))?;
    let mut out = xml[..at].to_vec();
    out.extend_from_slice(new.as_bytes());
    out.extend_from_slice(&xml[at..]);
    Ok(out)
}

fn skip(rd: &mut Reader<&[u8]>) -> Result<usize, Error> {
    let mut depth = 1u32;
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Start(_) => depth += 1,
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    return Ok(rd.buffer_position() as usize);
                }
            }
            Event::Eof => return Err(corrupt("element not closed")),
            _ => {}
        }
    }
}

fn worksheet_prefix(xml: &[u8]) -> String {
    let mut rd = Reader::from_reader(xml);
    loop {
        match rd.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => return prefix_of(&e),
            Ok(Event::Eof) | Err(_) => return String::new(),
            _ => {}
        }
    }
}

pub(crate) fn write_cols(xml: &[u8], cols: &[ColRange]) -> Result<Vec<u8>, Error> {
    let p = worksheet_prefix(xml);
    let new = if cols.is_empty() {
        String::new()
    } else {
        let mut s = format!("<{p}cols>");
        for c in cols {
            s.push_str(&format!("<{p}col min=\"{}\" max=\"{}\"", c.min, c.max));
            for (k, v) in &c.attrs {
                s.push_str(&format!(" {k}=\"{}\"", escape(v)));
            }
            s.push_str("/>");
        }
        s.push_str(&format!("</{p}cols>"));
        s
    };
    replace_top(xml, "cols", &new, &AFTER_COLS)
}

pub(crate) fn write_merges(xml: &[u8], merges: &[Area]) -> Result<Vec<u8>, Error> {
    let p = worksheet_prefix(xml);
    let new = if merges.is_empty() {
        String::new()
    } else {
        let mut s = format!("<{p}mergeCells count=\"{}\">", merges.len());
        for m in merges {
            s.push_str(&format!("<{p}mergeCell ref=\"{}\"/>", area_text(m)));
        }
        s.push_str(&format!("</{p}mergeCells>"));
        s
    };
    replace_top(xml, "mergeCells", &new, &AFTER_MERGES)
}

/// Painel congelado no primeiro `sheetView` (troca o `pane` e as seleções).
pub(crate) fn write_freeze(xml: &[u8], freeze: Option<(u32, u32)>) -> Result<Vec<u8>, Error> {
    let p = worksheet_prefix(xml);
    let body = match freeze {
        Some((rows, cols)) if rows > 0 || cols > 0 => {
            let pane = match (rows > 0, cols > 0) {
                (true, true) => "bottomRight",
                (true, false) => "bottomLeft",
                _ => "topRight",
            };
            let mut a = String::new();
            if cols > 0 {
                a.push_str(&format!(" xSplit=\"{cols}\""));
            }
            if rows > 0 {
                a.push_str(&format!(" ySplit=\"{rows}\""));
            }
            format!(
                "<{p}pane{a} topLeftCell=\"{}{}\" activePane=\"{pane}\" state=\"frozen\"/><{p}selection pane=\"{pane}\"/>",
                col_name(cols + 1),
                rows + 1
            )
        }
        _ => String::new(),
    };
    let mut rd = Reader::from_reader(xml);
    loop {
        let start = rd.buffer_position() as usize;
        let ev = rd.read_event().map_err(corrupt)?;
        let end = rd.buffer_position() as usize;
        match ev {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "sheetView" => {
                let empty = xml[start..end].ends_with(b"/>");
                let open = String::from_utf8_lossy(&xml[start..end]).into_owned();
                let open = if empty {
                    format!("{}>", open.trim_end_matches("/>").trim_end())
                } else {
                    open
                };
                let qn = e.name().as_ref().to_string();
                let (inner, close) = if empty {
                    (String::new(), end)
                } else {
                    let c = skip(&mut rd)?;
                    let inner_end = c - format!("</{qn}>").len();
                    (
                        String::from_utf8_lossy(&xml[end..inner_end]).into_owned(),
                        c,
                    )
                };
                // Tira `pane` e `selection` antigos; mantém o resto.
                let kept = strip(&inner, &["pane", "selection"]);
                let mut out = xml[..start].to_vec();
                out.extend_from_slice(open.as_bytes());
                out.extend_from_slice(body.as_bytes());
                out.extend_from_slice(kept.as_bytes());
                out.extend_from_slice(format!("</{qn}>").as_bytes());
                out.extend_from_slice(&xml[close..]);
                return Ok(out);
            }
            Event::Start(e) if e.local_name().as_ref() == "sheetData" => {
                // Sem `sheetViews`: cria antes de `sheetFormatPr`/`cols`/`sheetData`.
                if body.is_empty() {
                    return Ok(xml.to_vec());
                }
                let view = format!(
                    "<{p}sheetViews><{p}sheetView workbookViewId=\"0\">{body}</{p}sheetView></{p}sheetViews>"
                );
                return replace_top(
                    xml,
                    "sheetViews",
                    &view,
                    &["sheetFormatPr", "cols", "sheetData"],
                );
            }
            Event::Empty(e) if e.local_name().as_ref() == "sheetData" => {
                if body.is_empty() {
                    return Ok(xml.to_vec());
                }
                let view = format!(
                    "<{p}sheetViews><{p}sheetView workbookViewId=\"0\">{body}</{p}sheetView></{p}sheetViews>"
                );
                return replace_top(
                    xml,
                    "sheetViews",
                    &view,
                    &["sheetFormatPr", "cols", "sheetData"],
                );
            }
            Event::Eof => return Ok(xml.to_vec()),
            _ => {}
        }
    }
}

/// Tira os filhos diretos `names` de um trecho de XML.
fn strip(inner: &str, names: &[&str]) -> String {
    let b = inner.as_bytes();
    let mut rd = Reader::from_reader(b);
    let mut out = String::new();
    let mut copied = 0usize;
    let mut depth = 0u32;
    loop {
        let start = rd.buffer_position() as usize;
        let Ok(ev) = rd.read_event() else {
            return inner.to_string();
        };
        let end = rd.buffer_position() as usize;
        match ev {
            Event::Start(e) | Event::Empty(e) if depth == 0 => {
                let empty = b[start..end].ends_with(b"/>");
                if names.contains(&e.local_name().as_ref()) {
                    out.push_str(&inner[copied..start]);
                    copied = if empty {
                        end
                    } else {
                        match skip(&mut rd) {
                            Ok(c) => c,
                            Err(_) => return inner.to_string(),
                        }
                    };
                } else if !empty {
                    depth += 1;
                }
            }
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::Eof => break,
            _ => {}
        }
    }
    out.push_str(&inner[copied..]);
    out
}

/// Altura de uma linha: troca `ht`/`customHeight` na linha, ou cria a linha
/// vazia na ordem.
pub(crate) fn write_row_height(
    xml: &[u8],
    row: u32,
    height: Option<f64>,
) -> Result<Vec<u8>, Error> {
    let mut rd = Reader::from_reader(xml);
    let mut implicit = 0u32;
    let mut p = String::new();
    loop {
        let start = rd.buffer_position() as usize;
        let ev = rd.read_event().map_err(corrupt)?;
        let end = rd.buffer_position() as usize;
        match ev {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "sheetData" => {
                p = prefix_of(&e);
                if xml[start..end].ends_with(b"/>") {
                    let Some(h) = height else {
                        return Ok(xml.to_vec());
                    };
                    let mut out = xml[..start].to_vec();
                    out.extend_from_slice(
                        format!("<{p}sheetData><{p}row r=\"{row}\" ht=\"{h}\" customHeight=\"1\"/></{p}sheetData>")
                            .as_bytes(),
                    );
                    out.extend_from_slice(&xml[end..]);
                    return Ok(out);
                }
            }
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "row" => {
                let r = attr(&e, "r")
                    .and_then(|r| r.trim().parse().ok())
                    .unwrap_or(implicit + 1);
                implicit = r;
                if r == row {
                    let empty = xml[start..end].ends_with(b"/>");
                    let tag = crate::structure::tag_with(
                        &e,
                        &[
                            ("r", Some(r.to_string())),
                            ("ht", height.map(|h| format!("{h}"))),
                            ("customHeight", height.map(|_| "1".into())),
                        ],
                        empty,
                    );
                    let mut out = xml[..start].to_vec();
                    out.extend_from_slice(tag.as_bytes());
                    out.extend_from_slice(&xml[end..]);
                    return Ok(out);
                }
                if r > row {
                    let Some(h) = height else {
                        return Ok(xml.to_vec());
                    };
                    let mut out = xml[..start].to_vec();
                    out.extend_from_slice(
                        format!("<{p}row r=\"{row}\" ht=\"{h}\" customHeight=\"1\"/>").as_bytes(),
                    );
                    out.extend_from_slice(&xml[start..]);
                    return Ok(out);
                }
            }
            Event::End(e) if e.local_name().as_ref() == "sheetData" => {
                let Some(h) = height else {
                    return Ok(xml.to_vec());
                };
                let mut out = xml[..start].to_vec();
                out.extend_from_slice(
                    format!("<{p}row r=\"{row}\" ht=\"{h}\" customHeight=\"1\"/>").as_bytes(),
                );
                out.extend_from_slice(&xml[start..]);
                return Ok(out);
            }
            Event::Eof => return Ok(xml.to_vec()),
            _ => {}
        }
    }
}
