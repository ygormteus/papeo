//! Gravação por recorte: copia o XML original e troca só o que mudou.

use std::collections::BTreeMap;

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use crate::error::{corrupt, Error};
use crate::xml::{attr, col_name, escape, parse_ref, prefix_of};

/// Conteúdo novo de uma célula editada.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Number(f64),
    Text(String),
    /// Com ou sem `=` no começo, nomes de função em inglês (como no arquivo).
    Formula(String),
    /// Apaga o valor e a fórmula; mantém o formato.
    Clear,
}

#[derive(Clone, Debug)]
pub(crate) struct Edit {
    pub input: Input,
    pub style: u32,
    /// Valor calculado pelo Papeo para gravar junto da fórmula.
    pub value: Option<OutValue>,
    /// Célula não editada cuja fórmula o Papeo recalculou: só o valor
    /// guardado (`<v>` e `t`) muda; a fórmula e o resto saem iguais.
    pub revalue: bool,
    /// Só o formato muda (`s`); o conteúdo da célula sai como está (ou com
    /// o valor novo, se `revalue`).
    pub restyle: bool,
    /// Célula derramada lógica ou erro (spec 45): só o valor, sem fórmula.
    pub plain: Option<OutValue>,
    /// Fórmula gravada como matriz dinâmica: (`cm`, `ref`). Sem `cm`, sai
    /// como matriz antiga (spec 45, R15).
    pub array: Option<(Option<u32>, String)>,
}

impl Edit {
    pub fn new(input: Input, style: u32) -> Edit {
        Edit {
            input,
            style,
            value: None,
            revalue: false,
            restyle: false,
            plain: None,
            array: None,
        }
    }

    pub fn restyle(style: u32) -> Edit {
        Edit {
            restyle: true,
            ..Edit::new(Input::Clear, style)
        }
    }

    pub fn revalue(value: OutValue) -> Edit {
        Edit {
            value: Some(value),
            revalue: true,
            ..Edit::new(Input::Clear, 0)
        }
    }

    /// Valor lógico ou erro sem fórmula (célula derramada).
    pub fn plain(value: OutValue, style: u32) -> Edit {
        Edit {
            plain: Some(value),
            ..Edit::new(Input::Clear, style)
        }
    }
}

/// Valor de fórmula como o arquivo guarda.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum OutValue {
    Number(f64),
    Text(String),
    Bool(bool),
    /// `#DIV/0!`, `#N/A`…
    Error(&'static str),
}

impl OutValue {
    /// Atributo `t` e conteúdo de `<v>`.
    fn parts(&self) -> (&'static str, String) {
        match self {
            OutValue::Number(n) => ("", number_xml(*n)),
            OutValue::Text(t) => (" t=\"str\"", escape(&encode_office_text(t)).into_owned()),
            OutValue::Bool(b) => (" t=\"b\"", if *b { "1" } else { "0" }.into()),
            OutValue::Error(e) => (" t=\"e\"", escape(e).into_owned()),
        }
    }
}

/// Escape `_xHHHH_` do Office: controles viram código, e um `_xHHHH_`
/// literal ganha `_x005F_` para não ser lido como código.
pub(crate) fn encode_office_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let b = s.as_bytes();
    for (i, ch) in s.char_indices() {
        let looks_like_code = ch == '_'
            && b.get(i + 1) == Some(&b'x')
            && b.get(i + 6) == Some(&b'_')
            && b.get(i + 2..i + 6)
                .is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit));
        // `\r` seria normalizado para `\n` por quem lê o XML; U+FFFE/FFFF
        // são proibidos em XML. O Excel grava todos como `_xHHHH_`.
        let control = ((ch as u32) < 0x20 && !matches!(ch, '\t' | '\n'))
            || matches!(ch, '\u{FFFE}' | '\u{FFFF}');
        if looks_like_code {
            out.push_str("_x005F_");
        } else if control {
            out.push_str(&format!("_x{:04X}_", ch as u32));
        } else {
            out.push(ch);
        }
    }
    out
}

/// Número como o Excel grava: sem expoente na faixa comum, `1E+300` fora dela.
pub(crate) fn number_xml(n: f64) -> String {
    let a = n.abs();
    if a == 0.0 || (1e-9..1e15).contains(&a) {
        format!("{n}")
    } else {
        let s = format!("{n:E}");
        match s.split_once('E') {
            Some((m, e)) if !e.starts_with('-') => format!("{m}E+{e}"),
            _ => s,
        }
    }
}

/// A edição escreve algo no arquivo? (Limpar célula sem formato não escreve.)
pub(crate) fn writes_cell(edit: &Edit) -> bool {
    !edit.revalue && (!matches!(edit.input, Input::Clear) || edit.style > 0 || edit.plain.is_some())
}

fn cell_xml(p: &str, row: u32, col: u32, edit: &Edit) -> String {
    if edit.revalue || (edit.restyle && edit.style == 0) {
        // Só existe para células que estão no arquivo; ver `revalue_cell`.
        return String::new();
    }
    let r = format!("{}{row}", col_name(col));
    let s = if edit.style > 0 {
        format!(" s=\"{}\"", edit.style)
    } else {
        String::new()
    };
    if let Some(v) = &edit.plain {
        let (t, v) = v.parts();
        return format!("<{p}c r=\"{r}\"{s}{t}><{p}v>{v}</{p}v></{p}c>");
    }
    match &edit.input {
        Input::Number(n) => format!("<{p}c r=\"{r}\"{s}><{p}v>{}</{p}v></{p}c>", number_xml(*n)),
        Input::Text(t) => format!(
            "<{p}c r=\"{r}\"{s} t=\"inlineStr\"><{p}is><{p}t xml:space=\"preserve\">{}</{p}t></{p}is></{p}c>",
            escape(&encode_office_text(t))
        ),
        Input::Formula(f) => {
            let f = f.strip_prefix('=').unwrap_or(f);
            if let Some((cm, area)) = &edit.array {
                let cm = cm.map(|n| format!(" cm=\"{n}\"")).unwrap_or_default();
                let fx = format!("<{p}f t=\"array\" ref=\"{area}\">{}</{p}f>", escape(f));
                return match &edit.value {
                    Some(v) => {
                        let (t, v) = v.parts();
                        format!("<{p}c r=\"{r}\"{s}{t}{cm}>{fx}<{p}v>{v}</{p}v></{p}c>")
                    }
                    None => format!("<{p}c r=\"{r}\"{s}{cm}>{fx}</{p}c>"),
                };
            }
            match &edit.value {
                Some(v) => {
                    let (t, v) = v.parts();
                    format!(
                        "<{p}c r=\"{r}\"{s}{t}><{p}f>{}</{p}f><{p}v>{v}</{p}v></{p}c>",
                        escape(f)
                    )
                }
                None => format!("<{p}c r=\"{r}\"{s}><{p}f>{}</{p}f></{p}c>", escape(f)),
            }
        }
        Input::Clear if edit.style > 0 => format!("<{p}c r=\"{r}\"{s}/>"),
        Input::Clear => String::new(),
    }
}

fn row_open_without_spans(e: &BytesStart) -> Vec<u8> {
    open_tag_without(e, "spans")
}

fn widen_dimension(p: &str, cur: &str, min: (u32, u32), max: (u32, u32)) -> String {
    let (a, b) = cur.split_once(':').unwrap_or((cur, cur));
    let (r1, c1) = parse_ref(a).unwrap_or(min);
    let (r2, c2) = parse_ref(b).unwrap_or(max);
    let (r1, c1, r2, c2) = (r1.min(min.0), c1.min(min.1), r2.max(max.0), c2.max(max.1));
    if (r1, c1) == (r2, c2) {
        format!("<{p}dimension ref=\"{}{r1}\"/>", col_name(c1))
    } else {
        format!(
            "<{p}dimension ref=\"{}{r1}:{}{r2}\"/>",
            col_name(c1),
            col_name(c2)
        )
    }
}

type Pending<'a> = std::iter::Peekable<std::collections::btree_map::Iter<'a, (u32, u32), Edit>>;

fn emit_row_cells(out: &mut String, p: &str, pending: &mut Pending, row: u32, before_col: u32) {
    while let Some((&(r, c), e)) = pending.next_if(|((r, c), _)| *r == row && *c < before_col) {
        out.push_str(&cell_xml(p, r, c, e));
    }
}

/// Linhas que não existem no arquivo, até antes de `before`.
fn emit_new_rows(out: &mut String, p: &str, pending: &mut Pending, before: u32) {
    while let Some(&(&(r, _), _)) = pending.peek() {
        if r >= before {
            break;
        }
        let mut cells = String::new();
        emit_row_cells(&mut cells, p, pending, r, u32::MAX);
        if !cells.is_empty() {
            out.push_str(&format!("<{p}row r=\"{r}\">{cells}</{p}row>"));
        }
    }
}

/// Copia o XML da aba trocando só as células editadas e inserindo as novas
/// na ordem. Fora delas os bytes saem iguais, exceto `dimension` e o
/// `spans` das linhas que recebem célula.
/// `refs`: `ref` atual das matrizes dinâmicas (spec 45, R15); só o atributo
/// muda, e só onde difere.
pub(crate) fn splice_sheet(
    xml: &[u8],
    edits: &BTreeMap<(u32, u32), Edit>,
    refs: &BTreeMap<(u32, u32), String>,
) -> Result<Vec<u8>, Error> {
    let mut out: Vec<u8> = Vec::with_capacity(xml.len() + edits.len() * 64);
    let mut rd = Reader::from_reader(xml);
    let mut copied = 0usize;
    let mut pending: Pending = edits.iter().peekable();
    let mut p = String::new();
    let mut in_data = false;
    let mut row = 0u32;
    let mut prev_col = 0u32;
    let mut skipping = false;
    let mut seen_data = false;
    // Linha e coluna anteriores: o recorte só é seguro em ordem crescente.
    let mut last_row = 0u32;
    let written = || {
        edits
            .iter()
            .filter(|(_, e)| writes_cell(e))
            .map(|(k, _)| *k)
    };
    let min = written().fold((u32::MAX, u32::MAX), |m, (r, c)| (m.0.min(r), m.1.min(c)));
    let max = written().fold((0, 0), |m, (r, c)| (m.0.max(r), m.1.max(c)));
    let has_written = min.0 != u32::MAX;
    let mut text = String::new();
    loop {
        let start = rd.buffer_position() as usize;
        let ev = rd.read_event().map_err(corrupt)?;
        let end = rd.buffer_position() as usize;
        if skipping {
            if let Event::End(e) = &ev {
                if e.local_name().as_ref() == "c" {
                    skipping = false;
                }
            }
            copied = end;
            continue;
        }
        let empty = matches!(ev, Event::Empty(_));
        match ev {
            Event::Empty(e)
                if !in_data && e.local_name().as_ref() == "dimension" && has_written =>
            {
                out.extend_from_slice(&xml[copied..start]);
                let cur = attr(&e, "ref").unwrap_or_default();
                out.extend_from_slice(widen_dimension(&prefix_of(&e), &cur, min, max).as_bytes());
                copied = end;
            }
            Event::Start(e) if e.local_name().as_ref() == "sheetData" => {
                in_data = true;
                seen_data = true;
                p = prefix_of(&e);
            }
            Event::Empty(e) if e.local_name().as_ref() == "sheetData" => {
                seen_data = true;
                p = prefix_of(&e);
                out.extend_from_slice(&xml[copied..start]);
                text.clear();
                emit_new_rows(&mut text, &p, &mut pending, u32::MAX);
                out.extend_from_slice(format!("<{p}sheetData>{text}</{p}sheetData>").as_bytes());
                copied = end;
            }
            Event::Start(e) | Event::Empty(e) if in_data && e.local_name().as_ref() == "row" => {
                row = match attr(&e, "r") {
                    Some(r) => r.trim().parse().map_err(|_| corrupt(format!("row {r}")))?,
                    None => row + 1,
                };
                if row <= last_row {
                    return Err(corrupt(format!("row {row} out of order")));
                }
                last_row = row;
                prev_col = 0;
                out.extend_from_slice(&xml[copied..start]);
                text.clear();
                emit_new_rows(&mut text, &p, &mut pending, row);
                out.extend_from_slice(text.as_bytes());
                let touches = pending.peek().is_some_and(|((r, _), _)| *r == row);
                if touches {
                    out.extend_from_slice(&row_open_without_spans(&e));
                    if empty {
                        text.clear();
                        emit_row_cells(&mut text, &p, &mut pending, row, u32::MAX);
                        out.extend_from_slice(text.as_bytes());
                        out.extend_from_slice(format!("</{p}row>").as_bytes());
                    }
                    copied = end;
                } else {
                    copied = start;
                }
            }
            Event::Start(e) | Event::Empty(e) if in_data && e.local_name().as_ref() == "c" => {
                let col = match attr(&e, "r").and_then(|r| parse_ref(&r)) {
                    Some((_, c)) => c,
                    None => prev_col + 1,
                };
                if col <= prev_col {
                    return Err(corrupt(format!("cell {}{row} out of order", col_name(col))));
                }
                prev_col = col;
                out.extend_from_slice(&xml[copied..start]);
                text.clear();
                emit_row_cells(&mut text, &p, &mut pending, row, col);
                if let Some((&(r, c), edit)) = pending.next_if(|((r, c), _)| *r == row && *c == col)
                {
                    if edit.revalue || edit.restyle {
                        let cell_end = if empty {
                            end
                        } else {
                            skip_to_cell_end(&mut rd)?
                        };
                        let mut cell = if edit.revalue {
                            let value = edit.value.as_ref().ok_or_else(|| corrupt("revalue"))?;
                            revalue_cell(&xml[start..cell_end], &p, value)?
                        } else {
                            String::from_utf8_lossy(&xml[start..cell_end]).into_owned()
                        };
                        if edit.restyle {
                            cell = restyle_cell(&cell, edit.style)?;
                        }
                        if let Some(area) = refs.get(&(r, c)) {
                            cell = set_array_ref(&cell, area)?;
                        }
                        text.push_str(&cell);
                        copied = cell_end;
                    } else {
                        text.push_str(&cell_xml(&p, r, c, edit));
                        skipping = !empty;
                        copied = end;
                    }
                } else if let Some(area) = refs.get(&(row, col)).filter(|_| !empty) {
                    let cell_end = skip_to_cell_end(&mut rd)?;
                    let cell = String::from_utf8_lossy(&xml[start..cell_end]);
                    text.push_str(&set_array_ref(&cell, area)?);
                    copied = cell_end;
                } else {
                    copied = start;
                }
                out.extend_from_slice(text.as_bytes());
            }
            Event::End(e) if in_data && e.local_name().as_ref() == "row" => {
                out.extend_from_slice(&xml[copied..start]);
                text.clear();
                emit_row_cells(&mut text, &p, &mut pending, row, u32::MAX);
                out.extend_from_slice(text.as_bytes());
                copied = start;
            }
            Event::End(e) if e.local_name().as_ref() == "sheetData" => {
                out.extend_from_slice(&xml[copied..start]);
                text.clear();
                emit_new_rows(&mut text, &p, &mut pending, u32::MAX);
                out.extend_from_slice(text.as_bytes());
                copied = start;
                in_data = false;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !seen_data && !edits.is_empty() {
        return Err(corrupt("worksheet without sheetData"));
    }
    if pending.peek().is_some() {
        // Aba sem `</sheetData>` (truncada): as edições não teriam lugar.
        return Err(corrupt("sheetData not closed"));
    }
    out.extend_from_slice(&xml[copied..]);
    Ok(out)
}

/// Avança até depois do `</c>` da célula aberta; devolve a posição.
fn skip_to_cell_end(rd: &mut Reader<&[u8]>) -> Result<usize, Error> {
    let mut depth = 0u32;
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Start(_) => depth += 1,
            Event::End(e) if depth == 0 && e.local_name().as_ref() == "c" => {
                return Ok(rd.buffer_position() as usize);
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::Eof => return Err(corrupt("cell not closed")),
            _ => {}
        }
    }
}

/// Troca o valor guardado de uma célula de fórmula, mantendo a abertura
/// (menos `t`), o `<f>` e os demais filhos byte a byte.
fn revalue_cell(cell: &[u8], p: &str, value: &OutValue) -> Result<String, Error> {
    let mut rd = Reader::from_reader(cell);
    let (t, v) = value.parts();
    let new_v = format!("<{p}v>{v}</{p}v>");
    let mut out = String::with_capacity(cell.len() + 16);
    let text = |a: usize, b: usize| String::from_utf8_lossy(&cell[a..b]).into_owned();
    let mut depth = 0u32;
    let mut skipping = false;
    let mut copied = 0usize;
    let mut v_done = false;
    loop {
        let start = rd.buffer_position() as usize;
        let ev = rd.read_event().map_err(corrupt)?;
        let end = rd.buffer_position() as usize;
        match ev {
            Event::Start(e) if depth == 0 && e.local_name().as_ref() == "c" => {
                // Valor com metadados (tipo de dado, imagem na célula): um `<v>`
                // simples ficaria incoerente com o `vm`. Sai como estava.
                if attr(&e, "vm").is_some() {
                    return Ok(String::from_utf8_lossy(cell).into_owned());
                }
                let mut open = String::from_utf8_lossy(&open_tag_without(&e, "t")).into_owned();
                open.truncate(open.len() - 1);
                out.push_str(&open);
                out.push_str(t);
                out.push('>');
                copied = end;
                depth = 1;
            }
            Event::Empty(e) if depth == 0 && e.local_name().as_ref() == "c" => {
                // Sem filhos: não há fórmula para manter.
                return Err(corrupt("revalue of a cell without formula"));
            }
            Event::Start(e) if depth == 1 => {
                let name = e.local_name();
                let n = name.as_ref();
                if n == "v" || n == "is" {
                    out.push_str(&text(copied, start));
                    skipping = true;
                } else if n == "extLst" && !v_done {
                    out.push_str(&text(copied, start));
                    out.push_str(&new_v);
                    v_done = true;
                    copied = start;
                }
                depth += 1;
            }
            Event::Empty(e) if depth == 1 => {
                let name = e.local_name();
                let n = name.as_ref();
                if n == "v" || n == "is" {
                    out.push_str(&text(copied, start));
                    copied = end;
                } else if n == "extLst" && !v_done {
                    out.push_str(&text(copied, start));
                    out.push_str(&new_v);
                    v_done = true;
                    copied = start;
                }
            }
            Event::End(_) if depth == 2 && skipping => {
                skipping = false;
                copied = end;
                depth -= 1;
            }
            Event::End(e) if depth == 1 && e.local_name().as_ref() == "c" => {
                out.push_str(&text(copied, start));
                if !v_done {
                    out.push_str(&new_v);
                }
                out.push_str(&text(start, end));
                return Ok(out);
            }
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::Eof => return Err(corrupt("cell not closed")),
            _ => {}
        }
    }
}

/// Elementos que o esquema do workbook põe depois de `calcPr`.
const AFTER_CALC_PR: [&str; 9] = [
    "oleSize",
    "customWorkbookViews",
    "pivotCaches",
    "smartTagPr",
    "smartTagTypes",
    "webPublishing",
    "fileRecoveryPr",
    "webPublishObjects",
    "extLst",
];

/// Põe `fullCalcOnLoad="1"` no `<calcPr>`, ou cria um no lugar que o esquema
/// pede (antes de `oleSize`…`extLst`, senão antes de `</workbook>`).
pub(crate) fn full_calc_on_load(xml: &[u8]) -> Result<Vec<u8>, Error> {
    let mut rd = Reader::from_reader(xml);
    let mut depth = 0u32;
    loop {
        let start = rd.buffer_position() as usize;
        let ev = rd.read_event().map_err(corrupt)?;
        let end = rd.buffer_position() as usize;
        let empty = matches!(ev, Event::Empty(_));
        match ev {
            Event::Empty(e) | Event::Start(e)
                if depth == 1 && e.local_name().as_ref() == "calcPr" =>
            {
                if attr(&e, "fullCalcOnLoad").is_some_and(|v| v == "1" || v == "true") {
                    return Ok(xml.to_vec());
                }
                let mut v = xml[..start].to_vec();
                let mut open = open_tag_without(&e, "fullCalcOnLoad");
                open.truncate(open.len() - 1);
                v.extend_from_slice(&open);
                v.extend_from_slice(if empty {
                    b" fullCalcOnLoad=\"1\"/>" as &[u8]
                } else {
                    b" fullCalcOnLoad=\"1\">"
                });
                v.extend_from_slice(&xml[end..]);
                return Ok(v);
            }
            Event::Empty(e) | Event::Start(e)
                if depth == 1 && AFTER_CALC_PR.contains(&e.local_name().as_ref()) =>
            {
                return Ok(insert_calc_pr(xml, start, &prefix_of(&e)));
            }
            Event::Start(_) => depth += 1,
            Event::End(e) => {
                if depth == 1 && e.local_name().as_ref() == "workbook" {
                    let name = e.name();
                    let full: &str = name.as_ref();
                    let p = full
                        .rsplit_once(':')
                        .map(|(p, _)| format!("{p}:"))
                        .unwrap_or_default();
                    return Ok(insert_calc_pr(xml, start, &p));
                }
                depth = depth.saturating_sub(1);
            }
            Event::Eof => return Err(corrupt("workbook without </workbook>")),
            _ => {}
        }
    }
}

fn insert_calc_pr(xml: &[u8], at: usize, p: &str) -> Vec<u8> {
    let mut v = xml[..at].to_vec();
    v.extend_from_slice(format!("<{p}calcPr fullCalcOnLoad=\"1\"/>").as_bytes());
    v.extend_from_slice(&xml[at..]);
    v
}

/// Troca o `ref` do `<f t="array">` da célula (área derramada atual). Sem
/// matriz ou com o mesmo `ref`, a célula sai igual.
fn set_array_ref(cell: &str, area: &str) -> Result<String, Error> {
    let mut rd = Reader::from_reader(cell.as_bytes());
    loop {
        let start = rd.buffer_position() as usize;
        let ev = rd.read_event().map_err(corrupt)?;
        let end = rd.buffer_position() as usize;
        match ev {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "f" => {
                if attr(&e, "t").as_deref() != Some("array")
                    || attr(&e, "ref").as_deref() == Some(area)
                {
                    return Ok(cell.to_string());
                }
                let empty = cell.as_bytes()[..end].ends_with(b"/>");
                let mut open = String::from_utf8_lossy(&open_tag_without(&e, "ref")).into_owned();
                open.truncate(open.len() - 1);
                let mut out = String::with_capacity(cell.len() + 16);
                out.push_str(&cell[..start]);
                out.push_str(&open);
                out.push_str(&format!(" ref=\"{}\"", escape(area)));
                out.push_str(if empty { "/>" } else { ">" });
                out.push_str(&cell[end..]);
                return Ok(out);
            }
            Event::Eof => return Ok(cell.to_string()),
            _ => {}
        }
    }
}

/// Abertura da tag sem o atributo `skip`; os outros valores saem crus, já
/// escapados como no original.
/// Troca só o atributo `s` da abertura da célula (0 tira o atributo).
fn restyle_cell(cell: &str, style: u32) -> Result<String, Error> {
    let mut rd = Reader::from_reader(cell.as_bytes());
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "c" => {
                let end = rd.buffer_position() as usize;
                let empty = cell.as_bytes()[..end].ends_with(b"/>");
                let mut open = open_tag_without(&e, "s");
                open.truncate(open.len() - 1);
                let mut out = String::from_utf8_lossy(&open).into_owned();
                if style > 0 {
                    out.push_str(&format!(" s=\"{style}\""));
                }
                out.push_str(if empty { "/>" } else { ">" });
                out.push_str(&cell[end..]);
                return Ok(out);
            }
            Event::Eof => return Err(corrupt("cell without <c>")),
            _ => {}
        }
    }
}

pub(crate) fn open_tag_without(e: &BytesStart, skip: &str) -> Vec<u8> {
    let mut s = b"<".to_vec();
    s.extend_from_slice(e.name().as_ref().as_bytes());
    for a in e.attributes().with_checks(false).flatten() {
        let key: &str = a.key.as_ref();
        if key == skip {
            continue;
        }
        s.push(b' ');
        s.extend_from_slice(key.as_bytes());
        s.extend_from_slice(b"=\"");
        s.extend_from_slice(a.value.replace('"', "&quot;").as_bytes());
        s.push(b'"');
    }
    s.push(b'>');
    s
}

/// Tira os elementos `tag` cujo atributo `name` termina com `suffix`.
pub(crate) fn remove_elements(
    xml: &[u8],
    tag: &str,
    name: &str,
    suffix: &str,
) -> Result<Vec<u8>, Error> {
    let mut rd = Reader::from_reader(xml);
    let mut out = Vec::with_capacity(xml.len());
    let mut copied = 0;
    loop {
        let start = rd.buffer_position() as usize;
        let ev = rd.read_event().map_err(corrupt)?;
        let end = rd.buffer_position() as usize;
        match ev {
            Event::Empty(e) if e.local_name().as_ref() == tag => {
                if attr(&e, name).is_some_and(|v| v.ends_with(suffix)) {
                    out.extend_from_slice(&xml[copied..start]);
                    copied = end;
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out.extend_from_slice(&xml[copied..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn office_escapes_round_trip() {
        assert_eq!(encode_office_text("a\u{1}b"), "a_x0001_b");
        assert_eq!(encode_office_text("_x0041_"), "_x005F_x0041_");
        assert_eq!(encode_office_text("linha\nnova\tok"), "linha\nnova\tok");
        let back = crate::read::decode_office_escapes("_x005F_x0041_ a_x0001_b");
        assert_eq!(back, "_x0041_ a\u{1}b");
    }

    #[test]
    fn calc_pr_is_added_or_updated() {
        let a = full_calc_on_load(b"<workbook><sheets/><calcPr calcId=\"1\"/></workbook>").unwrap();
        assert_eq!(
            a,
            b"<workbook><sheets/><calcPr calcId=\"1\" fullCalcOnLoad=\"1\"/></workbook>"
        );
        let b = full_calc_on_load(b"<x:workbook><x:sheets/></x:workbook>").unwrap();
        assert_eq!(
            b,
            b"<x:workbook><x:sheets/><x:calcPr fullCalcOnLoad=\"1\"/></x:workbook>"
        );
        let c = full_calc_on_load(b"<workbook><calcPr fullCalcOnLoad=\"0\"/></workbook>").unwrap();
        assert_eq!(c, b"<workbook><calcPr fullCalcOnLoad=\"1\"/></workbook>");
        // Sem calcPr, entra antes de extLst (ordem do esquema).
        let d =
            full_calc_on_load(b"<workbook><sheets/><extLst><ext/></extLst></workbook>").unwrap();
        assert_eq!(
            d,
            b"<workbook><sheets/><calcPr fullCalcOnLoad=\"1\"/><extLst><ext/></extLst></workbook>"
        );
        // calcPr com abertura e fechamento.
        let e = full_calc_on_load(b"<workbook><calcPr calcId=\"2\"></calcPr></workbook>").unwrap();
        assert_eq!(
            e,
            b"<workbook><calcPr calcId=\"2\" fullCalcOnLoad=\"1\"></calcPr></workbook>"
        );
    }

    #[test]
    fn carriage_return_and_forbidden_chars_are_escaped() {
        assert_eq!(encode_office_text("a\rb\u{FFFE}"), "a_x000D_b_xFFFE_");
    }

    #[test]
    fn numbers_use_exponent_only_outside_common_range() {
        assert_eq!(number_xml(999.0), "999");
        assert_eq!(number_xml(-0.25), "-0.25");
        assert_eq!(number_xml(0.0), "0");
        assert_eq!(number_xml(1e300), "1E+300");
        assert_eq!(number_xml(1.5e-12), "1.5E-12");
    }
}
