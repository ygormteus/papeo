//! Operações estruturais (spec 35 etapa 4, R10) reaplicadas ao XML na
//! gravação: inserir/excluir linhas e colunas desloca células, mesclas,
//! formatação condicional, validação, filtros, links, comentários, âncoras
//! de desenho, tabelas e séries de gráfico. Fórmulas comuns de células não
//! passam por aqui: viram edições (texto ajustado) no `Workbook`.

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use crate::error::{corrupt, Error};
use crate::formula::adjust::{adjust_area, adjust_index, adjust_sqref, adjust_text, Axis, Op};
use crate::xml::{attr, col_name, escape, parse_ref, push_ref, MAX_COL, MAX_ROW};

/// Aba, eixo e ponto de uma operação de linhas/colunas.
pub(crate) fn positional(op: &Op) -> Option<(&str, Axis, u32, u32, bool)> {
    match op {
        Op::Insert { sheet, axis, at, n } => Some((sheet, *axis, *at, *n, false)),
        Op::Delete { sheet, axis, at, n } => Some((sheet, *axis, *at, *n, true)),
        _ => None,
    }
}

fn same_sheet(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Abertura de elemento com atributos trocados (`Some`), tirados (`None`) ou
/// acrescentados (os que não existiam), na ordem original.
pub(crate) fn tag_with(e: &BytesStart, changes: &[(&str, Option<String>)], empty: bool) -> String {
    let mut s = String::from("<");
    s.push_str(e.name().as_ref());
    let mut done = vec![false; changes.len()];
    for a in e.attributes().with_checks(false).flatten() {
        let key = a.key.as_ref().to_string();
        match changes.iter().position(|(k, _)| *k == key) {
            Some(i) => {
                done[i] = true;
                if let Some(v) = &changes[i].1 {
                    s.push_str(&format!(" {key}=\"{}\"", escape(v)));
                }
            }
            None => {
                s.push(' ');
                s.push_str(&key);
                s.push_str("=\"");
                s.push_str(&a.value.replace('"', "&quot;"));
                s.push('"');
            }
        }
    }
    for (i, (k, v)) in changes.iter().enumerate() {
        if let (false, Some(v)) = (done[i], v) {
            s.push_str(&format!(" {k}=\"{}\"", escape(v)));
        }
    }
    s.push_str(if empty { "/>" } else { ">" });
    s
}

/// Pula o elemento aberto; devolve a posição depois do `</…>`.
fn skip_element(rd: &mut Reader<&[u8]>) -> Result<usize, Error> {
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

/// Lê o texto do elemento aberto até o fim dele (sem filhos). `None` se
/// tiver filhos (o chamador deixa como está).
fn read_text(rd: &mut Reader<&[u8]>) -> Result<(Option<String>, usize), Error> {
    let mut s = String::new();
    let mut plain = true;
    let mut depth = 1u32;
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Text(t) if depth == 1 => s.push_str(&t.xml10_content()),
            Event::CData(t) if depth == 1 => s.push_str(&t.xml10_content()),
            Event::GeneralRef(r) if depth == 1 => push_ref(&mut s, &r),
            Event::Start(_) => {
                plain = false;
                depth += 1;
            }
            Event::Empty(_) => plain = false,
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    let end = rd.buffer_position() as usize;
                    return Ok((plain.then_some(s), end));
                }
            }
            Event::Eof => return Err(corrupt("element not closed")),
            _ => {}
        }
    }
}

/// O que fazer com um elemento.
enum Act {
    Keep,
    /// Tira o elemento inteiro.
    Drop,
    /// Troca atributos.
    Attrs(Vec<(&'static str, Option<String>)>),
    /// Troca o texto (elemento sem filhos) por `f(texto)`; `None` mantém.
    Text,
}

/// Percorre o XML trocando só o que `decide` pede; o resto sai igual.
fn rewrite(
    xml: &[u8],
    mut decide: impl FnMut(&[String], &BytesStart, bool) -> Act,
    mut text: impl FnMut(&[String], &BytesStart, &str) -> Option<String>,
) -> Result<Vec<u8>, Error> {
    let mut out = Vec::with_capacity(xml.len() + 256);
    let mut rd = Reader::from_reader(xml);
    let mut copied = 0usize;
    let mut path: Vec<String> = Vec::new();
    loop {
        let start = rd.buffer_position() as usize;
        let ev = rd.read_event().map_err(corrupt)?;
        let end = rd.buffer_position() as usize;
        match ev {
            Event::Start(e) | Event::Empty(e) => {
                let empty = xml[start..end].ends_with(b"/>");
                let name = e.local_name().as_ref().to_string();
                match decide(&path, &e, empty) {
                    Act::Keep => {}
                    Act::Drop => {
                        out.extend_from_slice(&xml[copied..start]);
                        copied = if empty { end } else { skip_element(&mut rd)? };
                        continue;
                    }
                    Act::Attrs(ch) => {
                        out.extend_from_slice(&xml[copied..start]);
                        out.extend_from_slice(tag_with(&e, &ch, empty).as_bytes());
                        copied = end;
                    }
                    Act::Text if !empty => {
                        let (t, close) = read_text(&mut rd)?;
                        path.push(name);
                        let new = t.as_deref().and_then(|t| text(&path, &e, t));
                        path.pop();
                        if let Some(new) = new {
                            out.extend_from_slice(&xml[copied..start]);
                            out.extend_from_slice(&xml[start..end]);
                            out.extend_from_slice(escape(&new).as_bytes());
                            let qn = e.name().as_ref().to_string();
                            out.extend_from_slice(format!("</{qn}>").as_bytes());
                            copied = close;
                        }
                        continue;
                    }
                    Act::Text => {}
                }
                if !empty {
                    path.push(name);
                }
            }
            Event::End(_) => {
                path.pop();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out.extend_from_slice(&xml[copied..]);
    Ok(out)
}

fn area_or_a1(area: &str, op: &Op) -> String {
    adjust_area(area, op).unwrap_or_else(|| "A1".into())
}

/// Parte de uma aba. `home`: nome da aba (para fórmulas sem aba).
pub(crate) fn sheet_part(xml: &[u8], home: &str, op: &Op) -> Result<Vec<u8>, Error> {
    let here = positional(op).filter(|p| same_sheet(p.0, home));
    // Posição implícita (linhas/células sem `r`).
    let mut row = 0u32;
    let mut col = 0u32;
    rewrite(
        xml,
        |path, e, _empty| {
            let name = e.local_name();
            let name = name.as_ref();
            let parent = path.last().map(String::as_str).unwrap_or("");
            // Fórmulas guardadas fora das células: texto ajustado sempre.
            let array = name == "f" && attr(e, "t").as_deref() == Some("array");
            // (O `ref` das matrizes muda no segundo passo, abaixo.)
            if array || matches!(name, "formula" | "formula1" | "formula2") {
                return Act::Text;
            }
            let Some((_, axis, ..)) = here else {
                if name == "hyperlink" {
                    if let Some(l) = attr(e, "location") {
                        if let Ok(Some(t)) = adjust_text(&l, home, op) {
                            return Act::Attrs(vec![("location", Some(t))]);
                        }
                    }
                }
                return Act::Keep;
            };
            match (parent, name) {
                ("sheetData", "row") => {
                    row = match attr(e, "r").and_then(|r| r.trim().parse().ok()) {
                        Some(r) => r,
                        None => row + 1,
                    };
                    col = 0;
                    let had_r = attr(e, "r").is_some();
                    let r = if axis == Axis::Rows {
                        match adjust_index(row, axis, op) {
                            Some(r) => r,
                            None => return Act::Drop,
                        }
                    } else {
                        row
                    };
                    // Linha que não muda sai igual (em colunas, `spans` fica
                    // velho e sai).
                    match axis {
                        Axis::Rows if had_r && r == row => Act::Keep,
                        Axis::Rows => Act::Attrs(vec![("r", Some(r.to_string()))]),
                        Axis::Cols => Act::Attrs(vec![("r", Some(r.to_string())), ("spans", None)]),
                    }
                }
                ("row", "c") => {
                    col = match attr(e, "r").and_then(|r| parse_ref(&r)) {
                        Some((_, c)) => c,
                        None => col + 1,
                    };
                    let (r, c) = match axis {
                        Axis::Rows => (adjust_index(row, axis, op).unwrap_or(row), col),
                        Axis::Cols => match adjust_index(col, axis, op) {
                            Some(c) => (row, c),
                            None => return Act::Drop,
                        },
                    };
                    if attr(e, "r").is_some() && (r, c) == (row, col) {
                        Act::Keep
                    } else {
                        Act::Attrs(vec![("r", Some(format!("{}{r}", col_name(c))))])
                    }
                }
                ("worksheet", "dimension") => match attr(e, "ref") {
                    Some(r) => Act::Attrs(vec![("ref", Some(area_or_a1(&r, op)))]),
                    None => Act::Keep,
                },
                ("cols", "col") if axis == Axis::Cols => {
                    let num = |k| attr(e, k).and_then(|v| v.trim().parse::<u32>().ok());
                    let (Some(min), Some(max)) = (num("min"), num("max")) else {
                        return Act::Keep;
                    };
                    let (min, max) = (min.clamp(1, MAX_COL), max.clamp(1, MAX_COL));
                    match adjust_area(&format!("{}:{}", col_name(min), col_name(max)), op).and_then(
                        |a| {
                            let (a, b) = a.split_once(':').unwrap_or((&a, &a));
                            Some((col_of(a)?, col_of(b)?))
                        },
                    ) {
                        Some((a, b)) => Act::Attrs(vec![
                            ("min", Some(a.to_string())),
                            ("max", Some(b.to_string())),
                        ]),
                        None => Act::Drop,
                    }
                }
                ("worksheet", "mergeCells") | ("worksheet", "dataValidations") => {
                    Act::Attrs(vec![("count", None)])
                }
                ("mergeCells", "mergeCell") => match attr(e, "ref") {
                    Some(r) => match adjust_area(&r, op) {
                        Some(n) if n.contains(':') => Act::Attrs(vec![("ref", Some(n))]),
                        _ => Act::Drop,
                    },
                    None => Act::Keep,
                },
                ("hyperlinks", "hyperlink") => match attr(e, "ref") {
                    Some(r) => match adjust_area(&r, op) {
                        Some(n) => {
                            let mut ch = vec![("ref", Some(n))];
                            if let Some(l) = attr(e, "location") {
                                if let Ok(Some(t)) = adjust_text(&l, home, op) {
                                    ch.push(("location", Some(t)));
                                }
                            }
                            Act::Attrs(ch)
                        }
                        None => Act::Drop,
                    },
                    None => Act::Keep,
                },
                ("worksheet", "autoFilter") => match attr(e, "ref") {
                    Some(r) => match adjust_area(&r, op) {
                        Some(n) => Act::Attrs(vec![("ref", Some(n))]),
                        None => Act::Drop,
                    },
                    None => Act::Keep,
                },
                ("worksheet", "conditionalFormatting") | ("dataValidations", "dataValidation") => {
                    match attr(e, "sqref") {
                        Some(r) => match adjust_sqref(&r, op) {
                            Some(n) => Act::Attrs(vec![("sqref", Some(n))]),
                            None => Act::Drop,
                        },
                        None => Act::Keep,
                    }
                }
                ("sheetView", "selection") => {
                    let mut ch = Vec::new();
                    if let Some(a) = attr(e, "activeCell") {
                        ch.push(("activeCell", Some(area_or_a1(&a, op))));
                    }
                    if let Some(s) = attr(e, "sqref") {
                        ch.push((
                            "sqref",
                            Some(adjust_sqref(&s, op).unwrap_or_else(|| "A1".into())),
                        ));
                    }
                    Act::Attrs(ch)
                }
                ("sheetView", "pane") => match attr(e, "topLeftCell") {
                    Some(a) => Act::Attrs(vec![("topLeftCell", Some(area_or_a1(&a, op)))]),
                    None => Act::Keep,
                },
                ("c", "f") => match attr(e, "ref") {
                    // Compartilhada que andou inteira junto (as outras viraram
                    // fórmulas comuns no `Workbook`).
                    Some(r) => match adjust_area(&r, op) {
                        Some(n) => Act::Attrs(vec![("ref", Some(n))]),
                        None => Act::Keep,
                    },
                    None => Act::Keep,
                },
                _ => Act::Keep,
            }
        },
        |_path, _e, t| adjust_text(t, home, op).ok().flatten(),
    )
    .and_then(|x| {
        // Segundo passo só para o `ref` das matrizes (o primeiro trocou o
        // texto delas).
        match here {
            Some(_) => rewrite(
                &x,
                |_, e, _| {
                    if e.local_name().as_ref() == "f" && attr(e, "t").as_deref() == Some("array") {
                        if let Some(r) = attr(e, "ref") {
                            if let Some(n) = adjust_area(&r, op) {
                                return Act::Attrs(vec![("ref", Some(n))]);
                            }
                        }
                    }
                    Act::Keep
                },
                |_, _, _| None,
            ),
            None => Ok(x),
        }
    })
    // Pais que ficaram sem filhos: só na aba da operação (as outras saem iguais).
    .and_then(|x| match here {
        Some(_) => drop_empty(&x, &["mergeCells", "hyperlinks", "dataValidations", "cols"]),
        None => Ok(x),
    })
}

/// Tira os elementos `names` que ficaram sem filhos (o esquema exige ao
/// menos um).
pub(crate) fn drop_empty(xml: &[u8], names: &[&str]) -> Result<Vec<u8>, Error> {
    let mut rd = Reader::from_reader(xml);
    let mut out = Vec::with_capacity(xml.len());
    let mut copied = 0usize;
    // Abertura pendente: (início, nome) de um elemento alvo ainda sem filhos.
    let mut open: Option<(usize, String)> = None;
    loop {
        let start = rd.buffer_position() as usize;
        let ev = rd.read_event().map_err(corrupt)?;
        let end = rd.buffer_position() as usize;
        match ev {
            Event::Start(e) => {
                let n = e.local_name().as_ref().to_string();
                open = names.contains(&n.as_str()).then_some((start, n));
            }
            Event::Empty(e) => {
                let n = e.local_name();
                if open.is_none() && names.contains(&n.as_ref()) {
                    out.extend_from_slice(&xml[copied..start]);
                    copied = end;
                }
                open = None;
            }
            Event::End(e) => {
                if let Some((s, n)) = open.take() {
                    if e.local_name().as_ref() == n {
                        out.extend_from_slice(&xml[copied..s]);
                        copied = end;
                    }
                }
            }
            Event::Text(t) if t.as_ref().trim().is_empty() => {}
            Event::Eof => break,
            _ => open = None,
        }
    }
    out.extend_from_slice(&xml[copied..]);
    Ok(out)
}

/// Tira os elementos `tag` cujo atributo `name` é exatamente `value`.
pub(crate) fn remove_exact(
    xml: &[u8],
    tag: &str,
    name: &str,
    value: &str,
) -> Result<Vec<u8>, Error> {
    rewrite(
        xml,
        |_, e, _| {
            if e.local_name().as_ref() == tag && attr(e, name).as_deref() == Some(value) {
                Act::Drop
            } else {
                Act::Keep
            }
        },
        |_, _, _| None,
    )
}

fn col_of(a: &str) -> Option<u32> {
    let letters: String = a.chars().filter(|c| c.is_ascii_alphabetic()).collect();
    parse_ref(&format!("{letters}1")).map(|(_, c)| c)
}

/// `workbook.xml`: nomes definidos. `sheets`: nomes das abas na ordem de
/// `<sheets>` (para `localSheetId`).
pub(crate) fn workbook_part(xml: &[u8], sheets: &[String], op: &Op) -> Result<Vec<u8>, Error> {
    rewrite(
        xml,
        |_, e, _| {
            if e.local_name().as_ref() == "definedName" {
                Act::Text
            } else {
                Act::Keep
            }
        },
        |_, e, t| {
            let home = attr(e, "localSheetId")
                .and_then(|i| i.trim().parse::<usize>().ok())
                .and_then(|i| sheets.get(i))
                .map_or("", String::as_str);
            adjust_text(t, home, op).ok().flatten()
        },
    )
}

/// Gráfico: séries (`c:f`), sempre com aba.
pub(crate) fn chart_part(xml: &[u8], op: &Op) -> Result<Vec<u8>, Error> {
    rewrite(
        xml,
        |_, e, _| {
            if e.local_name().as_ref() == "f" {
                Act::Text
            } else {
                Act::Keep
            }
        },
        |_, _, t| adjust_text(t, "", op).ok().flatten(),
    )
}

/// Comentários da aba da operação: `ref` de cada um.
pub(crate) fn comments_part(xml: &[u8], op: &Op) -> Result<Vec<u8>, Error> {
    rewrite(
        xml,
        |_, e, _| {
            if e.local_name().as_ref() != "comment" {
                return Act::Keep;
            }
            match attr(e, "ref") {
                Some(r) => match adjust_area(&r, op) {
                    Some(n) => Act::Attrs(vec![("ref", Some(n))]),
                    None => Act::Drop,
                },
                None => Act::Keep,
            }
        },
        |_, _, _| None,
    )
}

/// Desenho da aba da operação: âncoras `from`/`to` (linha e coluna em base 0).
pub(crate) fn drawing_part(xml: &[u8], op: &Op) -> Result<Vec<u8>, Error> {
    let Some((_, axis, at, ..)) = positional(op) else {
        return Ok(xml.to_vec());
    };
    let want = match axis {
        Axis::Rows => "row",
        Axis::Cols => "col",
    };
    let max = match axis {
        Axis::Rows => MAX_ROW,
        Axis::Cols => MAX_COL,
    };
    rewrite(
        xml,
        |path, e, _| {
            let parent = path.last().map(String::as_str).unwrap_or("");
            if e.local_name().as_ref() == want && matches!(parent, "from" | "to") {
                Act::Text
            } else {
                Act::Keep
            }
        },
        |_, _, t| {
            let v: u32 = t.trim().parse().ok()?;
            let one = v.checked_add(1)?.min(max);
            // Linha/coluna excluída: o objeto encosta na primeira que fica.
            let fallback = match op {
                Op::Insert { .. } => max,
                _ => at.min(max),
            };
            let new = adjust_index(one, axis, op).unwrap_or(fallback) - 1;
            (new != v).then(|| new.to_string())
        },
    )
}

/// Tabela da aba da operação: `ref` da tabela e do filtro dela.
pub(crate) fn table_part(xml: &[u8], op: &Op) -> Result<Vec<u8>, Error> {
    rewrite(
        xml,
        |path, e, _| {
            let name = e.local_name();
            let top = path.len() <= 1;
            if top && matches!(name.as_ref(), "table" | "autoFilter") {
                if let Some(r) = attr(e, "ref") {
                    if let Some(n) = adjust_area(&r, op) {
                        return Act::Attrs(vec![("ref", Some(n))]);
                    }
                }
            }
            Act::Keep
        },
        |_, _, _| None,
    )
}

/// Desenho VML das notas: `<x:Row>`/`<x:Column>` (base 0) de cada forma; a
/// forma de nota em linha/coluna excluída sai inteira. Texto simples (o VML
/// do Office nem sempre é XML bem formado).
pub(crate) fn vml_part(xml: &[u8], op: &Op) -> Vec<u8> {
    let Some((_, axis, ..)) = positional(op) else {
        return xml.to_vec();
    };
    let s = String::from_utf8_lossy(xml);
    let tag = match axis {
        Axis::Rows => "x:Row",
        Axis::Cols => "x:Column",
    };
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(s.len());
    let mut rest: &str = &s;
    while let Some(i) = rest.find("<v:shape ") {
        let Some(j) = rest[i..]
            .find("</v:shape>")
            .map(|j| i + j + "</v:shape>".len())
        else {
            break;
        };
        out.push_str(&rest[..i]);
        let shape = &rest[i..j];
        match shape.find(&open).and_then(|a| {
            let b = shape[a..].find(&close)? + a;
            Some((a + open.len(), b))
        }) {
            Some((a, b)) => match shape[a..b].trim().parse::<u32>() {
                Ok(v) => {
                    // Nota em linha/coluna excluída: a forma sai inteira.
                    if let Some(n) = adjust_index(v.saturating_add(1), axis, op) {
                        out.push_str(&shape[..a]);
                        out.push_str(&(n - 1).to_string());
                        out.push_str(&shape[b..]);
                    }
                }
                Err(_) => out.push_str(shape),
            },
            None => out.push_str(shape),
        }
        rest = &rest[j..];
    }
    out.push_str(rest);
    out.into_bytes()
}

/// Mudança na lista de abas de `workbook.xml`.
#[derive(Clone, Debug)]
pub(crate) enum SheetListEdit {
    /// Aba nova no fim; `rel_id` da relação criada.
    Add {
        name: String,
        rel_id: String,
    },
    Remove {
        name: String,
    },
    /// Põe a aba antes de `before` (ou no fim).
    Move {
        name: String,
        before: Option<String>,
    },
    Rename {
        from: String,
        to: String,
    },
}

/// Aplica `edit` aos `<sheet>` de `workbook.xml` e acompanha `localSheetId`
/// dos nomes (nome local de aba excluída sai) e `activeTab`/`firstSheet`.
pub(crate) fn workbook_sheets(xml: &[u8], edit: &SheetListEdit) -> Result<Vec<u8>, Error> {
    // 1. As abas como estão (trecho cru, nome, id).
    let mut rd = Reader::from_reader(xml);
    let mut items: Vec<(usize, usize, String, u32)> = Vec::new();
    let mut sheets_end = None;
    let mut prefix = String::new();
    let mut id_key = String::from("r:id");
    loop {
        let start = rd.buffer_position() as usize;
        let ev = rd.read_event().map_err(corrupt)?;
        let end = rd.buffer_position() as usize;
        match ev {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "sheet" => {
                let close = if xml[start..end].ends_with(b"/>") {
                    end
                } else {
                    skip_element(&mut rd)?
                };
                prefix = crate::xml::prefix_of(&e);
                for a in e.attributes().with_checks(false).flatten() {
                    let k = a.key.as_ref();
                    if k.ends_with(":id") || k == "id" {
                        id_key = k.to_string();
                    }
                }
                let id = attr(&e, "sheetId")
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                items.push((start, close, attr(&e, "name").unwrap_or_default(), id));
            }
            Event::End(e) if e.local_name().as_ref() == "sheets" => {
                sheets_end = Some(start);
                break;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let (Some(first), Some(sheets_end)) = (items.first().map(|i| i.0), sheets_end) else {
        return Err(corrupt("workbook without sheets"));
    };
    let find = |n: &str| items.iter().position(|i| i.2.eq_ignore_ascii_case(n));
    let raw = |i: usize| String::from_utf8_lossy(&xml[items[i].0..items[i].1]).into_owned();
    // Ordem nova: índices antigos (None = aba nova).
    let mut order: Vec<Option<usize>> = (0..items.len()).map(Some).collect();
    let mut texts: Vec<String> = (0..items.len()).map(raw).collect();
    match edit {
        SheetListEdit::Add { name, rel_id } => {
            let id = items.iter().map(|i| i.3).max().unwrap_or(0) + 1;
            order.push(None);
            texts.push(format!(
                "<{prefix}sheet name=\"{}\" sheetId=\"{id}\" {id_key}=\"{}\"/>",
                escape(name),
                escape(rel_id)
            ));
        }
        SheetListEdit::Remove { name } => {
            let i = find(name).ok_or(Error::NoSheet)?;
            order.retain(|o| *o != Some(i));
        }
        SheetListEdit::Move { name, before } => {
            let i = find(name).ok_or(Error::NoSheet)?;
            order.retain(|o| *o != Some(i));
            let at = match before {
                Some(b) => {
                    let j = find(b).ok_or(Error::NoSheet)?;
                    order
                        .iter()
                        .position(|o| *o == Some(j))
                        .unwrap_or(order.len())
                }
                None => order.len(),
            };
            order.insert(at, Some(i));
        }
        SheetListEdit::Rename { from, to } => {
            let i = find(from).ok_or(Error::NoSheet)?;
            let mut r = Reader::from_reader(texts[i].as_bytes());
            if let Ok(Event::Empty(e) | Event::Start(e)) = r.read_event() {
                let empty = texts[i].ends_with("/>") && !texts[i].contains("</");
                let tag = tag_with(&e, &[("name", Some(to.clone()))], empty);
                texts[i] = if empty {
                    tag
                } else {
                    let open_end = texts[i].find('>').map_or(0, |p| p + 1);
                    format!("{tag}{}", &texts[i][open_end..])
                };
            }
        }
    }
    let new_of_old = |old: usize| order.iter().position(|o| *o == Some(old));
    // 2. Monta: o que vem antes da 1ª aba, as abas na ordem nova, o resto.
    let mut s = String::from_utf8_lossy(&xml[..first]).into_owned();
    for o in &order {
        match o {
            Some(i) => s.push_str(&texts[*i]),
            None => s.push_str(texts.last().map_or("", String::as_str)),
        }
    }
    s.push_str(&String::from_utf8_lossy(&xml[sheets_end..]));
    // 3. Nomes locais e vista.
    let remap = |v: &str| -> Option<String> {
        let old: usize = v.trim().parse().ok()?;
        new_of_old(old).map(|n| n.to_string())
    };
    rewrite(
        s.as_bytes(),
        |_, e, _| match e.local_name().as_ref() {
            "definedName" => match attr(e, "localSheetId") {
                Some(v) => match remap(&v) {
                    Some(n) => Act::Attrs(vec![("localSheetId", Some(n))]),
                    None => Act::Drop,
                },
                None => Act::Keep,
            },
            "workbookView" => {
                let mut ch = Vec::new();
                for k in ["activeTab", "firstSheet"] {
                    if let Some(v) = attr(e, k) {
                        ch.push((k, Some(remap(&v).unwrap_or_else(|| "0".into()))));
                    }
                }
                Act::Attrs(ch)
            }
            _ => Act::Keep,
        },
        |_, _, _| None,
    )
}

/// Acrescenta um filho antes do fechamento do elemento raiz.
pub(crate) fn append_child(xml: &[u8], child: &str) -> Result<Vec<u8>, Error> {
    let s = String::from_utf8_lossy(xml);
    let at = s.rfind("</").ok_or_else(|| corrupt("root not closed"))?;
    let mut out = s[..at].to_string();
    out.push_str(child);
    out.push_str(&s[at..]);
    Ok(out.into_bytes())
}

/// Aba nova vazia.
pub(crate) const NEW_SHEET: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    "\n",
    r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
    r#"<dimension ref="A1"/><sheetViews><sheetView workbookViewId="0"/></sheetViews>"#,
    r#"<sheetFormatPr defaultRowHeight="15"/><sheetData/>"#,
    r#"<pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/>"#,
    "</worksheet>"
);
