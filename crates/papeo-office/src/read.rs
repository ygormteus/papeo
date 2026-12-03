//! Leitura do `.xlsx` para a grade.

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use crate::calc::MAX_SPILL_CELLS;
use crate::error::{corrupt, Error};
use crate::grid::{Arena, Cell, Formula, FormulaKind, Grid, Kind};
use crate::sheet_layout::SheetLayout;
use crate::xml::{attr, parse_ref, push_ref, MAX_COL, MAX_ROW};

/// Aba listada no `workbook.xml`, com a parte já resolvida.
pub(crate) struct SheetEntry {
    pub name: String,
    pub rel_id: String,
}

/// Nome definido (`<definedName>`), com a fórmula como no arquivo.
pub(crate) struct DefinedName {
    pub name: String,
    /// Índice da aba (na ordem de `<sheets>`) quando o nome é local.
    pub local_sheet: Option<usize>,
    pub text: String,
}

pub(crate) struct WorkbookInfo {
    pub sheets: Vec<SheetEntry>,
    pub names: Vec<DefinedName>,
    /// Datas a partir de 1904 (`<workbookPr date1904="1">`).
    pub date1904: bool,
}

pub(crate) fn workbook_info(xml: &[u8]) -> Result<WorkbookInfo, Error> {
    let mut info = WorkbookInfo {
        sheets: Vec::new(),
        names: Vec::new(),
        date1904: false,
    };
    let mut rd = Reader::from_reader(xml);
    let mut name: Option<(String, Option<usize>)> = None;
    let mut text = String::new();
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Empty(e) | Event::Start(e) if e.local_name().as_ref() == "sheet" => {
                info.sheets.push(SheetEntry {
                    name: attr(&e, "name").unwrap_or_default(),
                    rel_id: attr(&e, "id").ok_or_else(|| corrupt("sheet without r:id"))?,
                });
            }
            Event::Empty(e) | Event::Start(e) if e.local_name().as_ref() == "workbookPr" => {
                info.date1904 = attr(&e, "date1904").is_some_and(|v| v == "1" || v == "true");
            }
            Event::Start(e) if e.local_name().as_ref() == "definedName" => {
                let local = attr(&e, "localSheetId").and_then(|v| v.trim().parse().ok());
                name = attr(&e, "name").map(|n| (n, local));
                text.clear();
            }
            Event::Text(t) if name.is_some() => {
                text.push_str(&t.xml10_content());
            }
            Event::GeneralRef(r) if name.is_some() => push_ref(&mut text, &r),
            Event::End(e) if e.local_name().as_ref() == "definedName" => {
                if let Some((n, local_sheet)) = name.take() {
                    info.names.push(DefinedName {
                        name: n,
                        local_sheet,
                        text: std::mem::take(&mut text),
                    });
                }
            }
            Event::Eof => return Ok(info),
            _ => {}
        }
    }
}

/// Desfaz o escape `_xHHHH_` que o Office usa para caracteres de controle.
pub(crate) fn decode_office_escapes(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.contains("_x") {
        return s.into();
    }
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'_' && i + 7 <= b.len() && b[i + 1] == b'x' && b[i + 6] == b'_' {
            if let Some(ch) = s
                .get(i + 2..i + 6)
                .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .and_then(char::from_u32)
            {
                out.push(ch);
                i += 7;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap_or('\u{FFFD}');
        out.push(ch);
        i += ch.len_utf8();
    }
    out.into()
}

pub(crate) fn shared_strings(xml: &[u8]) -> Result<Arena, Error> {
    let mut arena = Arena::default();
    let mut rd = Reader::from_reader(xml);
    let (mut cur, mut in_t, mut phonetic) = (String::new(), false, false);
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Start(e) => match e.local_name().as_ref() {
                "si" => cur.clear(),
                "t" if !phonetic => in_t = true,
                "rPh" => phonetic = true,
                _ => {}
            },
            Event::End(e) => match e.local_name().as_ref() {
                "si" => {
                    arena.push(&decode_office_escapes(&cur));
                }
                "t" => in_t = false,
                "rPh" => phonetic = false,
                _ => {}
            },
            Event::Empty(e) if e.local_name().as_ref() == "si" => {
                arena.push("");
            }
            Event::Text(t) if in_t => cur.push_str(&t.xml10_content()),
            Event::CData(t) if in_t => cur.push_str(&t.xml10_content()),
            Event::GeneralRef(r) if in_t => push_ref(&mut cur, &r),
            Event::Eof => {
                arena.shrink();
                return Ok(arena);
            }
            _ => {}
        }
    }
}

/// Índices `cm` (a partir de 1) que o `metadata.xml` liga a uma matriz
/// dinâmica: `cellMetadata` → `rc t` (tipo `XLDAPR`) → `rc v` (bloco de
/// `futureMetadata` com `fDynamic="1"`). Qualquer incoerência fica fora
/// (a fórmula segue como matriz antiga; spec 45, R19).
pub(crate) fn dynamic_cms(xml: &[u8]) -> Vec<u32> {
    let mut rd = Reader::from_reader(xml);
    let mut types: Vec<String> = Vec::new();
    // Blocos do `futureMetadata name="XLDAPR"`: dinâmico ou não.
    let mut future: Vec<bool> = Vec::new();
    let mut in_future = false;
    let mut in_cell = false;
    let mut cells: Vec<Option<(u32, u32)>> = Vec::new();
    loop {
        let ev = match rd.read_event() {
            Ok(e) => e,
            Err(_) => return Vec::new(),
        };
        match ev {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                "metadataType" => types.push(attr(&e, "name").unwrap_or_default()),
                "futureMetadata" => in_future = attr(&e, "name").as_deref() == Some("XLDAPR"),
                "cellMetadata" => in_cell = true,
                "bk" if in_future => future.push(false),
                "bk" if in_cell => cells.push(None),
                "dynamicArrayProperties" if in_future => {
                    if let Some(last) = future.last_mut() {
                        *last = attr(&e, "fDynamic").is_some_and(|v| v == "1" || v == "true");
                    }
                }
                "rc" if in_cell => {
                    let t = attr(&e, "t").and_then(|v| v.trim().parse().ok());
                    let v = attr(&e, "v").and_then(|v| v.trim().parse().ok());
                    if let (Some(last), Some(t), Some(v)) = (cells.last_mut(), t, v) {
                        last.get_or_insert((t, v));
                    }
                }
                _ => {}
            },
            Event::End(e) => match e.local_name().as_ref() {
                "futureMetadata" => in_future = false,
                "cellMetadata" => in_cell = false,
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    cells
        .iter()
        .enumerate()
        .filter_map(|(i, rc)| {
            let (t, v) = (*rc)?;
            let name = types.get((t as usize).checked_sub(1)?)?;
            let dynamic = name == "XLDAPR" && *future.get(v as usize)?;
            dynamic.then_some(i as u32 + 1)
        })
        .collect()
}

/// Célula em leitura: atributos e o que veio dentro dela.
struct Open {
    row: u32,
    col: u32,
    style: u32,
    t: Option<String>,
    v: Option<String>,
    inline: Option<String>,
    f: Option<(String, FormulaKind)>,
    /// `cm` da célula (metadado de célula).
    cm: Option<u32>,
    /// `ref` do `<f>`.
    fref: Option<String>,
}

/// Fórmula de matriz candidata a dinâmica: (linha, coluna, índice da
/// fórmula, `ref`).
type Candidate = (u32, u32, usize, String);

fn cell_pos(e: &BytesStart, row: u32, prev_col: u32) -> Result<(u32, u32), Error> {
    match attr(e, "r") {
        Some(r) => {
            let (rr, c) = parse_ref(&r).ok_or_else(|| corrupt(format!("cell ref {r}")))?;
            if rr != row {
                return Err(corrupt(format!("cell {r} outside row {row}")));
            }
            Ok((rr, c))
        }
        None if prev_col < MAX_COL => Ok((row, prev_col + 1)),
        None => Err(corrupt("too many columns")),
    }
}

fn formula_kind(e: &BytesStart) -> FormulaKind {
    match attr(e, "t").as_deref() {
        Some("shared") => FormulaKind::Shared {
            si: attr(e, "si").and_then(|s| s.parse().ok()).unwrap_or(0),
            master: attr(e, "ref").is_some(),
        },
        Some("array") => FormulaKind::Array,
        _ => FormulaKind::Normal,
    }
}

fn store(grid: &mut Grid, c: Open, dynamic: &[u32], found: &mut Vec<Candidate>) {
    let (kind, payload) = match (c.t.as_deref(), c.v.as_deref(), c.inline.as_deref()) {
        (Some("inlineStr"), _, Some(text)) => (
            Kind::Text,
            u64::from(grid.texts.push(&decode_office_escapes(text))),
        ),
        (_, None, _) => (Kind::Empty, 0),
        (Some("s"), Some(v), _) => match v.trim().parse::<u32>() {
            Ok(i) => (Kind::Shared, u64::from(i)),
            Err(_) => (Kind::Empty, 0),
        },
        (Some("b"), Some(v), _) => (Kind::Bool, u64::from(v.trim() == "1")),
        (Some("e"), Some(v), _) => (Kind::Error, u64::from(grid.texts.push(v))),
        (Some("str" | "d" | "inlineStr"), Some(v), _) => (
            Kind::Text,
            u64::from(grid.texts.push(&decode_office_escapes(v))),
        ),
        (_, Some(v), _) => match v.trim().parse::<f64>() {
            Ok(n) if n.is_finite() => (Kind::Number, n.to_bits()),
            Ok(_) => (Kind::Text, u64::from(grid.texts.push(v))),
            Err(_) => (Kind::Text, u64::from(grid.texts.push(v))),
        },
    };
    let col = c.col as u16; // conferido contra MAX_COL na leitura
    let cell = match c.f {
        Some((text, fkind)) => {
            let mut f = Formula::new(grid.formula_text.push(&text), fkind);
            f.set_value(kind, payload);
            grid.formulas.push(f);
            if fkind == FormulaKind::Array && c.cm.is_some_and(|cm| dynamic.contains(&cm)) {
                if let Some(r) = c.fref {
                    found.push((c.row, c.col, grid.formulas.len() - 1, r));
                }
            }
            Cell::new(
                col,
                c.style,
                Kind::Formula,
                (grid.formulas.len() - 1) as u64,
            )
        }
        None => Cell::new(col, c.style, kind, payload),
    };
    if let Some(r) = grid.rows.last_mut().filter(|r| r.r == c.row) {
        r.cells.push(cell);
    } else {
        grid.rows.push(crate::grid::Row {
            r: c.row,
            cells: vec![cell],
        });
    }
}

/// Matrizes dinâmicas lidas: a origem vira `FormulaKind::Dynamic` e a área
/// é registrada (R14). `ref` fora da aba, que não começa na origem, grande
/// demais, sobreposto a outra área ou com fórmula dentro: fica como matriz
/// antiga, com os bytes intactos (R19).
fn register_spills(grid: &mut Grid, found: Vec<Candidate>) {
    let mut ok: Vec<(u32, u32, usize, u32, u32)> = Vec::new();
    for (row, col, fi, r) in found {
        let (a, b) = r.split_once(':').unwrap_or((&r, &r));
        let (Some((r1, c1)), Some((r2, c2))) = (parse_ref(a.trim()), parse_ref(b.trim())) else {
            continue;
        };
        let cells = u64::from(r2.saturating_sub(r1) + 1) * u64::from(c2.saturating_sub(c1) + 1);
        if (r1, c1) != (row, col) || r2 < r1 || c2 < c1 || cells > MAX_SPILL_CELLS {
            continue;
        }
        ok.push((row, col, fi, r2, c2));
    }
    let overlaps = |i: usize, j: usize| {
        let (a, b) = (ok[i], ok[j]);
        a.0 <= b.3 && a.3 >= b.0 && a.1 <= b.4 && a.4 >= b.1
    };
    let mut bad = vec![false; ok.len()];
    for i in 0..ok.len() {
        for j in i + 1..ok.len() {
            if overlaps(i, j) {
                bad[i] = true;
                bad[j] = true;
            }
        }
    }
    for (i, &(row, col, fi, r2, c2)) in ok.iter().enumerate() {
        if bad[i] {
            continue;
        }
        // Outra fórmula dentro da área: incoerente.
        let start = grid.rows.partition_point(|x| x.r < row);
        let inner_formula = grid.rows[start..]
            .iter()
            .take_while(|x| x.r <= r2)
            .flat_map(|x| x.cells.iter().map(move |c| (x.r, c)))
            .any(|(r, c)| {
                let cc = u32::from(c.col);
                (col..=c2).contains(&cc) && (r, cc) != (row, col) && c.kind() == Kind::Formula
            });
        if inner_formula {
            continue;
        }
        if let Some(f) = grid.formulas.get_mut(fi) {
            f.set_kind(FormulaKind::Dynamic);
        }
        if (r2, c2) != (row, col) {
            grid.spills.insert((row, col), (r2, c2));
        }
    }
}

pub(crate) fn sheet_grid(xml: &[u8], dynamic: &[u32]) -> Result<(Grid, SheetLayout), Error> {
    let mut grid = Grid::default();
    let mut found: Vec<Candidate> = Vec::new();
    let mut layout = SheetLayout::default();
    let mut rd = Reader::from_reader(xml);
    let mut row = 0u32;
    let mut prev_col = 0u32;
    let mut open: Option<Open> = None;
    // 0 nada, 1 <v>, 2 <f>, 3 <t> do texto inline
    let mut field = 0u8;
    let mut in_is = false;
    let mut phonetic = false;
    let mut buf = String::new();
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "row" => {
                row = match attr(&e, "r") {
                    Some(r) => r.trim().parse().map_err(|_| corrupt(format!("row {r}")))?,
                    None => row + 1,
                };
                if row == 0 || row > MAX_ROW {
                    return Err(corrupt(format!("row {row}")));
                }
                layout.row(row, &e);
                prev_col = 0;
            }
            Event::Start(e) if e.local_name().as_ref() == "c" => {
                let (r, c) = cell_pos(&e, row, prev_col)?;
                prev_col = c;
                open = Some(Open {
                    row: r,
                    col: c,
                    style: attr(&e, "s").and_then(|s| s.parse().ok()).unwrap_or(0),
                    t: attr(&e, "t"),
                    v: None,
                    inline: None,
                    f: None,
                    cm: attr(&e, "cm").and_then(|s| s.trim().parse().ok()),
                    fref: None,
                });
            }
            Event::Empty(e) if e.local_name().as_ref() == "c" => {
                let (r, c) = cell_pos(&e, row, prev_col)?;
                prev_col = c;
                let style = attr(&e, "s").and_then(|s| s.parse().ok()).unwrap_or(0);
                store(
                    &mut grid,
                    Open {
                        row: r,
                        col: c,
                        style,
                        t: None,
                        v: None,
                        inline: None,
                        f: None,
                        cm: None,
                        fref: None,
                    },
                    dynamic,
                    &mut found,
                );
            }
            Event::Start(e) if open.is_some() => {
                buf.clear();
                match e.local_name().as_ref() {
                    "v" => field = 1,
                    "f" => {
                        field = 2;
                        if let Some(o) = open.as_mut() {
                            o.f = Some((String::new(), formula_kind(&e)));
                            o.fref = attr(&e, "ref");
                        }
                    }
                    "is" => {
                        in_is = true;
                        if let Some(o) = open.as_mut() {
                            o.inline = Some(String::new());
                        }
                    }
                    "rPh" => phonetic = true,
                    "t" if in_is && !phonetic => field = 3,
                    _ => {}
                }
            }
            Event::Empty(e) if open.is_some() => match e.local_name().as_ref() {
                "f" => {
                    if let Some(o) = open.as_mut() {
                        o.f = Some((String::new(), formula_kind(&e)));
                        o.fref = attr(&e, "ref");
                    }
                }
                "is" => {
                    if let Some(o) = open.as_mut() {
                        o.inline = Some(String::new());
                    }
                }
                _ => {}
            },
            Event::Start(e) | Event::Empty(e) => layout.element(&e),
            Event::Text(t) if field != 0 => buf.push_str(&t.xml10_content()),
            Event::CData(t) if field != 0 => buf.push_str(&t.xml10_content()),
            Event::GeneralRef(r) if field != 0 => push_ref(&mut buf, &r),
            Event::End(e) => match e.local_name().as_ref() {
                "v" if field == 1 => {
                    if let Some(o) = open.as_mut() {
                        o.v = Some(std::mem::take(&mut buf));
                    }
                    field = 0;
                }
                "f" if field == 2 => {
                    if let Some((text, _)) = open.as_mut().and_then(|o| o.f.as_mut()) {
                        *text = std::mem::take(&mut buf);
                    }
                    field = 0;
                }
                "t" if field == 3 => {
                    if let Some(s) = open.as_mut().and_then(|o| o.inline.as_mut()) {
                        s.push_str(&buf);
                    }
                    buf.clear();
                    field = 0;
                }
                "rPh" => phonetic = false,
                "is" => in_is = false,
                "c" => {
                    if let Some(c) = open.take() {
                        store(&mut grid, c, dynamic, &mut found);
                    }
                    field = 0;
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    grid.finish();
    if !found.is_empty() {
        register_spills(&mut grid, found);
    }
    Ok((grid, layout))
}
