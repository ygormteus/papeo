//! Estrutura da pasta (spec 35 etapa 4, R5, R10, R11): inserir e excluir
//! linhas e colunas. A grade, as edições e as fórmulas de todas as abas
//! mudam na hora; o XML é refeito na gravação (`crate::structure`).

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use super::Workbook;
use crate::error::{Blocked, Error};
use crate::formula::adjust::{adjust_index, adjust_text, Axis, Op};
use crate::formula::{parse, to_file, Expr, Locale};
use crate::grid::{Cell, Formula, FormulaKind, Grid, Kind};
use crate::package::{dir_of, parse_rels, rels_name, Package};
use crate::structure;
use crate::write::{Edit, Input};
use crate::xml::{attr, parse_ref, MAX_COL, MAX_ROW};

use quick_xml::events::Event;
use quick_xml::Reader;

const REL_TABLE: &str = "/table";
const REL_PIVOT: &str = "/pivotTable";
const REL_THREADED: &str = "/threadedComment";
const REL_EXTERNAL: &str = "/externalLink";

pub(crate) use crate::sheet_layout::Area;
use crate::sheet_layout::{self, ColRange, SheetLayout};

/// Partes refeitas (ou novas) e partes a tirar do pacote.
pub(crate) type OpsOutput = (HashMap<String, Vec<u8>>, Vec<String>);

/// Uma mudança a refazer no XML na gravação, em ordem.
pub(crate) enum Step {
    /// Inserir/excluir/renomear/excluir aba, com (parte, nome) de cada aba
    /// de então.
    Struct(Op, Vec<(String, String)>),
    /// `<cols>` inteiro da aba (pela parte, que não muda com a ordem).
    Cols(String, Vec<ColRange>),
    RowHeight(String, u32, Option<f64>),
    Freeze(String, Option<(u32, u32)>),
    /// `<mergeCells>` inteiro da aba.
    Merges(String, Vec<Area>),
    /// Lista de abas em `workbook.xml`, com a parte da aba (criada ou
    /// excluída junto com a relação e o tipo).
    Sheets(structure::SheetListEdit, String),
}

/// O que a gravação não sabe ajustar numa mudança de estrutura (R11). O app
/// mostra a lista e oferece Cancelar/Continuar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StructureWarning {
    /// Tabela dinâmica na aba: o intervalo de origem e o lugar dela não mudam.
    PivotTable,
    /// Extensões do Excel 2010+ (minigráficos, segmentações, formatação
    /// condicional e validação novas) não são ajustadas.
    Extensions,
    /// Comentários encadeados (o comentário clássico é ajustado).
    ThreadedComments,
    /// Vínculos com outras pastas.
    ExternalLinks,
    /// Fórmulas que o Papeo não entende: ficam como estão.
    UnparsedFormulas(usize),
    /// Ordenação, quebras de página, intervalos protegidos, erros
    /// ignorados, tabela de dados ou critério de filtro por coluna.
    OtherRanges,
}

/// Matrizes e tabelas de cada aba, nas coordenadas atuais.
#[derive(Default)]
pub(crate) struct Extras {
    pub arrays: Vec<Vec<Area>>,
    pub tables: Vec<Vec<Area>>,
    /// Linhas de totais de cada tabela (na ordem de `tables`).
    pub totals: Vec<Vec<u32>>,
    /// Ordenação, quebras, intervalos protegidos, erros ignorados, tabela
    /// de dados ou filtro com coluna: não ajustados.
    pub other: Vec<bool>,
    /// Partes de tabela dinâmica, comentário encadeado e extensões por aba.
    pub pivot: Vec<bool>,
    pub threaded: Vec<bool>,
    pub ext: Vec<bool>,
    pub external_links: bool,
}

fn area_of(r: &str) -> Option<Area> {
    let (a, b) = r.split_once(':').unwrap_or((r, r));
    let (r1, c1) = parse_ref(a.trim())?;
    let (r2, c2) = parse_ref(b.trim())?;
    Some((r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2)))
}

/// Faixa `[lo, hi]` de um retângulo no eixo.
fn span(a: &Area, axis: Axis) -> (u32, u32) {
    match axis {
        Axis::Rows => (a.0, a.2),
        Axis::Cols => (a.1, a.3),
    }
}

/// Ajusta um retângulo; `None`: todo excluído.
fn shift_area(a: &Area, _axis: Axis, op: &Op) -> Option<Area> {
    // Mesma regra do XML (`adjust_area`), em tempo constante.
    sheet_layout::parse_area(&crate::formula::adjust::adjust_area(
        &sheet_layout::area_text(a),
        op,
    )?)
}

/// A fórmula aponta para a aba `target`?
fn points_to(e: &Expr, home: &str, target: &str) -> bool {
    let t = target.to_lowercase();
    let mut hit = false;
    e.for_each_ref(&mut |sheet, _| {
        let s = sheet.unwrap_or(home);
        if s.to_lowercase() == t {
            hit = true;
        }
    });
    hit
}

/// Fórmula a reescrever como fórmula comum na posição antiga.
pub(crate) struct Rewrite {
    pub sheet: usize,
    pub row: u32,
    pub col: u32,
    pub text: String,
    /// Fórmula de matriz: só o texto muda (a gravação ajusta o XML dela).
    pub array: bool,
}

impl Workbook {
    pub fn insert_rows(&mut self, sheet: usize, at: u32, n: u32) -> Result<(), Error> {
        self.shift(sheet, Axis::Rows, at, n, false)
    }

    pub fn delete_rows(&mut self, sheet: usize, at: u32, n: u32) -> Result<(), Error> {
        self.shift(sheet, Axis::Rows, at, n, true)
    }

    pub fn insert_cols(&mut self, sheet: usize, at: u32, n: u32) -> Result<(), Error> {
        self.shift(sheet, Axis::Cols, at, n, false)
    }

    pub fn delete_cols(&mut self, sheet: usize, at: u32, n: u32) -> Result<(), Error> {
        self.shift(sheet, Axis::Cols, at, n, true)
    }

    /// O que não será ajustado se a estrutura da aba mudar (R11).
    pub fn structure_warnings(&mut self, sheet: usize) -> Result<Vec<StructureWarning>, Error> {
        if sheet >= self.sheets.len() {
            return Err(Error::NoSheet);
        }
        self.load_extras()?;
        let x = self.extras.as_ref().expect("carregado");
        let mut w = Vec::new();
        if x.pivot[sheet] {
            w.push(StructureWarning::PivotTable);
        }
        if x.ext[sheet] {
            w.push(StructureWarning::Extensions);
        }
        if x.other[sheet] {
            w.push(StructureWarning::OtherRanges);
        }
        if x.threaded[sheet] {
            w.push(StructureWarning::ThreadedComments);
        }
        if x.external_links {
            w.push(StructureWarning::ExternalLinks);
        }
        let mut bad = 0usize;
        for s in &self.sheets {
            for row in &s.grid.rows {
                for c in &row.cells {
                    if c.kind() != Kind::Formula {
                        continue;
                    }
                    let Some(f) = s.grid.formulas.get(c.payload as usize) else {
                        continue;
                    };
                    let child = matches!(f.kind(), FormulaKind::Shared { master: false, .. });
                    if !child && parse(s.grid.formula_text.get(f.text), Locale::En).is_err() {
                        bad += 1;
                    }
                }
            }
        }
        if bad > 0 {
            w.push(StructureWarning::UnparsedFormulas(bad));
        }
        Ok(w)
    }

    /// Lê matrizes, tabelas e o que gera aviso, uma vez (antes da primeira
    /// operação; depois as áreas acompanham as operações).
    pub(crate) fn load_extras(&mut self) -> Result<(), Error> {
        if self.extras.is_some() {
            return Ok(());
        }
        let mut pkg = Package::open(&self.bytes, self.limit)?;
        let mut x = Extras::default();
        let wb_rels = parse_rels(
            &pkg.read(&rels_name(&self.workbook_part))?,
            dir_of(&self.workbook_part),
        )?;
        x.external_links = wb_rels.iter().any(|r| r.kind.ends_with(REL_EXTERNAL));
        for s in &self.sheets {
            let xml = pkg.read(&s.part)?;
            // Só matriz antiga (Ctrl+Shift+Enter); a dinâmica se ajusta (R20).
            let legacy = array_refs(&xml)?
                .into_iter()
                .filter(|a| {
                    s.grid
                        .cell(a.0, a.1)
                        .filter(|c| c.kind() == Kind::Formula)
                        .and_then(|c| s.grid.formulas.get(c.payload as usize))
                        .is_some_and(|f| f.kind() == FormulaKind::Array)
                })
                .collect();
            x.arrays.push(legacy);
            x.ext.push(has_extensions(&xml));
            let rels_part = rels_name(&s.part);
            let rels = if pkg.has(&rels_part) {
                parse_rels(&pkg.read(&rels_part)?, dir_of(&s.part))?
            } else {
                Vec::new()
            };
            let mut tables = Vec::new();
            let mut totals = Vec::new();
            for r in rels.iter().filter(|r| r.kind.ends_with(REL_TABLE)) {
                if pkg.has(&r.target) {
                    if let Some((a, t)) = table_ref(&pkg.read(&r.target)?) {
                        tables.push(a);
                        totals.push(t);
                    }
                }
            }
            x.tables.push(tables);
            x.totals.push(totals);
            x.other.push(has_other(&xml));
            x.pivot
                .push(rels.iter().any(|r| r.kind.ends_with(REL_PIVOT)));
            x.threaded
                .push(rels.iter().any(|r| r.kind.ends_with(REL_THREADED)));
        }
        // Tabela dinâmica alimentada por esta aba (mesmo morando em outra).
        for name in pkg.names() {
            if name.starts_with("xl/pivotCache/pivotCacheDefinition") && name.ends_with(".xml") {
                let xml = pkg.read(&name)?;
                for (i, s) in self.sheets.iter().enumerate() {
                    if source_sheet(&xml).is_some_and(|n| n.eq_ignore_ascii_case(&s.name)) {
                        x.pivot[i] = true;
                    }
                }
            }
        }
        self.extras = Some(x);
        Ok(())
    }

    fn shift(
        &mut self,
        sheet: usize,
        axis: Axis,
        at: u32,
        n: u32,
        delete: bool,
    ) -> Result<(), Error> {
        let s = self.sheets.get(sheet).ok_or(Error::NoSheet)?;
        let max = match axis {
            Axis::Rows => MAX_ROW,
            Axis::Cols => MAX_COL,
        };
        if at == 0 || n == 0 || n > max || at > max || (delete && at - 1 + n > max) {
            return Err(Error::OutOfRange);
        }
        let name = s.name.clone();
        let op = if delete {
            Op::Delete {
                sheet: name.clone(),
                axis,
                at,
                n,
            }
        } else {
            Op::Insert {
                sheet: name.clone(),
                axis,
                at,
                n,
            }
        };
        // Recusas (como o Excel).
        if !delete {
            let (r, c) = s.grid.extent();
            let far = match axis {
                Axis::Rows => r,
                Axis::Cols => c,
            };
            if far > max - n && far >= at {
                return Err(Error::Blocked(Blocked::DataAtEdge));
            }
        }
        self.load_extras()?;
        let x = self.extras.as_ref().expect("carregado");
        let end = if delete { at + n - 1 } else { at };
        for a in &x.arrays[sheet] {
            let (lo, hi) = span(a, axis);
            let partial = if delete {
                lo <= end && hi >= at && !(lo >= at && hi <= end)
            } else {
                lo < at && at <= hi
            };
            if partial {
                return Err(Error::Blocked(Blocked::ArrayFormula));
            }
        }
        for (i, t) in x.tables[sheet].iter().enumerate() {
            let (lo, hi) = span(t, axis);
            let blocked = match (axis, delete) {
                (Axis::Cols, false) => lo < at && at <= hi,
                (Axis::Cols, true) => lo <= end && hi >= at,
                // Cabeçalho ou todas as linhas de dados.
                (Axis::Rows, true) => {
                    let totals = x.totals[sheet].get(i).copied().unwrap_or(0);
                    let data_end = hi.saturating_sub(totals);
                    (at <= lo && lo <= end) || (at <= lo + 1 && end >= data_end)
                }
                (Axis::Rows, false) => false,
            };
            if blocked {
                return Err(Error::Blocked(Blocked::Table));
            }
        }

        let rewrites = self.formulas_to_rewrite(&op, sheet, Some((axis, at, n, delete)));

        // Áreas derramadas: a origem excluída leva a área junto; as outras
        // andam (e o recálculo abaixo derrama de novo; spec 45, R20).
        let s = &mut self.sheets[sheet];
        let spills = std::mem::take(&mut s.grid.spills);
        let mut orphans = Vec::new();
        for (&(r1, c1), &(r2, c2)) in &spills {
            let origin = match axis {
                Axis::Rows => adjust_index(r1, axis, &op),
                Axis::Cols => adjust_index(c1, axis, &op),
            };
            match (origin, shift_area(&(r1, c1, r2, c2), axis, &op)) {
                (Some(_), Some(a)) => {
                    s.grid.spills.insert((a.0, a.1), (a.2, a.3));
                }
                _ => {
                    for r in r1..=r2 {
                        for c in c1..=c2 {
                            if (r, c) != (r1, c1) {
                                orphans.push((r, c));
                            }
                        }
                    }
                }
            }
        }
        for (r, c) in orphans {
            let style = s.grid.cell(r, c).map_or(0, |x| x.style);
            if style == 0 {
                s.grid.remove(r, c);
            } else {
                s.grid.put(r, Cell::new(c as u16, style, Kind::Empty, 0));
            }
            s.edits.insert((r, c), Edit::new(Input::Clear, style));
        }

        // Grade e edições da aba.
        match axis {
            Axis::Rows => s.grid.shift_rows(at, n, delete),
            Axis::Cols => s.grid.shift_cols(at, n, delete),
        }
        let edits = std::mem::take(&mut s.edits);
        s.edits = edits
            .into_iter()
            .filter_map(|((r, c), e)| {
                let (r, c) = match axis {
                    Axis::Rows => (adjust_index(r, axis, &op)?, c),
                    Axis::Cols => (r, adjust_index(c, axis, &op)?),
                };
                Some(((r, c), e))
            })
            .collect::<BTreeMap<_, _>>();

        for w in rewrites {
            let (row, col) = if w.sheet == sheet {
                match axis {
                    Axis::Rows => match adjust_index(w.row, axis, &op) {
                        Some(r) => (r, w.col),
                        None => continue,
                    },
                    Axis::Cols => match adjust_index(w.col, axis, &op) {
                        Some(c) => (w.row, c),
                        None => continue,
                    },
                }
            } else {
                (w.row, w.col)
            };
            self.apply_rewrite(w.sheet, row, col, w.text, w.array)?;
        }

        self.adjust_names(&op);
        let names = self.snapshot();
        // Matrizes e tabelas acompanham.
        if let Some(x) = self.extras.as_mut() {
            x.arrays[sheet] = x.arrays[sheet]
                .iter()
                .filter_map(|a| shift_area(a, axis, &op))
                .collect();
            // Tabelas e totais andam juntos (a que sai leva o total junto).
            let kept: Vec<(Area, u32)> = x.tables[sheet]
                .iter()
                .enumerate()
                .filter_map(|(i, a)| {
                    let t = x.totals[sheet].get(i).copied().unwrap_or(0);
                    Some((shift_area(a, axis, &op)?, t))
                })
                .collect();
            x.tables[sheet] = kept.iter().map(|k| k.0).collect();
            x.totals[sheet] = kept.iter().map(|k| k.1).collect();
        }
        self.sheets[sheet].layout.shift(&op, axis);
        self.ops.push(Step::Struct(op, names));
        self.calc = None;
        self.recalc_all();
        Ok(())
    }

    /// Fórmulas que mudam de texto (ou deixam de ser compartilhadas) com a
    /// operação, nas posições de antes.
    /// `pos`: eixo, ponto, quantidade e exclusão, nas operações de linhas e
    /// colunas da aba `sheet` (renomear/excluir aba: `None`).
    pub(crate) fn formulas_to_rewrite(
        &self,
        op: &Op,
        sheet: usize,
        pos: Option<(Axis, u32, u32, bool)>,
    ) -> Vec<Rewrite> {
        let target = &self.sheets[sheet].name;
        let mut out = Vec::new();
        for (si_sheet, s) in self.sheets.iter().enumerate() {
            let grid = &s.grid;
            let home = s.name.as_str();
            let groups = shared_groups(grid);
            // Grupos desfeitos: apontam para a aba da operação, ou moram nela e
            // a operação passa pelo meio deles (deslocamento desigual).
            let mut unshare: HashMap<u32, Rc<Expr>> = HashMap::new();
            for (&si, g) in &groups {
                let Ok(ast) = parse(grid.formula_text.get(g.text), Locale::En) else {
                    continue;
                };
                let uneven = pos.is_some_and(|(axis, at, n, delete)| {
                    let threshold = if delete { at.saturating_add(n) } else { at };
                    let (lo, hi) = span(&g.area, axis);
                    si_sheet == sheet && lo < threshold && hi >= at
                });
                // Aponta para a aba: desfaz só se o texto de alguma célula
                // do grupo mudar (a mestre guarda um texto só).
                let changes = !uneven
                    && points_to(&ast, home, target)
                    && g.cells.iter().any(|&(r, c)| {
                        let e = ast.offset(
                            i64::from(r) - i64::from(g.master.0),
                            i64::from(c) - i64::from(g.master.1),
                        );
                        matches!(adjust_text(&to_file(&e), home, op), Ok(Some(_)))
                    });
                if uneven || changes {
                    unshare.insert(si, Rc::new(ast));
                }
            }
            for row in &grid.rows {
                for c in &row.cells {
                    if c.kind() != Kind::Formula {
                        continue;
                    }
                    let Some(f) = grid.formulas.get(c.payload as usize) else {
                        continue;
                    };
                    let col = u32::from(c.col);
                    let old = match f.kind() {
                        FormulaKind::Array => {
                            let t = grid.formula_text.get(f.text);
                            if let Ok(Some(new)) = adjust_text(t, home, op) {
                                out.push(Rewrite {
                                    sheet: si_sheet,
                                    row: row.r,
                                    col,
                                    text: new,
                                    array: true,
                                });
                            }
                            continue;
                        }
                        // Origem dinâmica: fórmula comum que se ajusta e derrama
                        // de novo (spec 45, R20).
                        FormulaKind::Normal | FormulaKind::Dynamic => {
                            let t = grid.formula_text.get(f.text);
                            match adjust_text(t, home, op) {
                                Ok(Some(new)) => Some(new),
                                _ => None,
                            }
                        }
                        FormulaKind::Shared { si, .. } => {
                            let (Some(ast), Some(g)) = (unshare.get(&si), groups.get(&si)) else {
                                continue;
                            };
                            let e = ast.offset(
                                i64::from(row.r) - i64::from(g.master.0),
                                i64::from(col) - i64::from(g.master.1),
                            );
                            let text = to_file(&e);
                            Some(adjust_text(&text, home, op).ok().flatten().unwrap_or(text))
                        }
                    };
                    if let Some(text) = old {
                        out.push(Rewrite {
                            sheet: si_sheet,
                            row: row.r,
                            col,
                            text,
                            array: false,
                        });
                    }
                }
            }
        }
        out
    }

    pub(crate) fn apply_rewrite(
        &mut self,
        sheet: usize,
        row: u32,
        col: u32,
        text: String,
        array: bool,
    ) -> Result<(), Error> {
        if !array {
            return self.replace_formula(sheet, row, col, text);
        }
        let g = &mut self.sheets[sheet].grid;
        let Some(cell) = g.cell(row, col).copied() else {
            return Ok(());
        };
        let t = g.formula_text.try_push(&text).ok_or(Error::TooLarge)?;
        if let Some(f) = g.formulas.get_mut(cell.payload as usize) {
            f.text = t;
        }
        Ok(())
    }

    /// Troca a fórmula da célula por uma comum com `text`, mantendo o valor
    /// guardado e o formato, e registra a edição.
    pub(crate) fn replace_formula(
        &mut self,
        sheet: usize,
        row: u32,
        col: u32,
        text: String,
    ) -> Result<(), Error> {
        let s = &mut self.sheets[sheet];
        let Some(cell) = s.grid.cell(row, col).copied() else {
            return Ok(());
        };
        let old = s.grid.formulas.get(cell.payload as usize).copied();
        let t = s.grid.formula_text.try_push(&text).ok_or(Error::TooLarge)?;
        let kind = match old.map(|o| o.kind()) {
            Some(FormulaKind::Dynamic) => FormulaKind::Dynamic,
            _ => FormulaKind::Normal,
        };
        let mut f = Formula::new(t, kind);
        if let Some(o) = old {
            f.set_value(o.value_kind(), o.value);
        }
        s.grid.formulas.push(f);
        let idx = (s.grid.formulas.len() - 1) as u64;
        s.grid
            .put(row, Cell::new(col as u16, cell.style, Kind::Formula, idx));
        let edit = s
            .edits
            .entry((row, col))
            .or_insert_with(|| Edit::new(Input::Clear, cell.style));
        edit.input = Input::Formula(text);
        edit.restyle = false;
        edit.revalue = false;
        edit.value = None;
        Ok(())
    }

    /// Desfaz o grupo compartilhado `si` da aba: cada célula vira fórmula
    /// comum com o próprio texto (para editar a mestre, por exemplo).
    pub(crate) fn unshare(&mut self, sheet: usize, si: u32) -> Result<(), Error> {
        let grid = &self.sheets[sheet].grid;
        let groups = shared_groups(grid);
        let Some(g) = groups.get(&si) else {
            return Ok(());
        };
        let Ok(ast) = parse(grid.formula_text.get(g.text), Locale::En) else {
            return Ok(());
        };
        let cells: Vec<(u32, u32, String)> = g
            .cells
            .iter()
            .map(|&(r, c)| {
                let e = ast.offset(
                    i64::from(r) - i64::from(g.master.0),
                    i64::from(c) - i64::from(g.master.1),
                );
                (r, c, to_file(&e))
            })
            .collect();
        for (r, c, t) in cells {
            self.replace_formula(sheet, r, c, t)?;
        }
        Ok(())
    }
}

/// Grupo compartilhado: mestre, texto e área ocupada.
struct Group {
    master: (u32, u32),
    text: u32,
    area: Area,
    cells: Vec<(u32, u32)>,
}

fn shared_groups(grid: &Grid) -> HashMap<u32, Group> {
    let mut g: HashMap<u32, Group> = HashMap::new();
    let mut areas: HashMap<u32, Area> = HashMap::new();
    let mut members: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
    for row in &grid.rows {
        for c in &row.cells {
            if c.kind() != Kind::Formula {
                continue;
            }
            let Some(f) = grid.formulas.get(c.payload as usize) else {
                continue;
            };
            if let FormulaKind::Shared { si, master } = f.kind() {
                let col = u32::from(c.col);
                let a = areas.entry(si).or_insert((row.r, col, row.r, col));
                *a = (a.0.min(row.r), a.1.min(col), a.2.max(row.r), a.3.max(col));
                members.entry(si).or_default().push((row.r, col));
                if master {
                    g.insert(
                        si,
                        Group {
                            master: (row.r, col),
                            text: f.text,
                            area: (0, 0, 0, 0),
                            cells: Vec::new(),
                        },
                    );
                }
            }
        }
    }
    for (si, grp) in &mut g {
        if let Some(a) = areas.get(si) {
            grp.area = *a;
        }
        grp.cells = members.remove(si).unwrap_or_default();
    }
    g
}

/// `ref` das fórmulas de matriz da aba.
fn array_refs(xml: &[u8]) -> Result<Vec<Area>, Error> {
    let mut rd = Reader::from_reader(xml);
    let mut v = Vec::new();
    loop {
        match rd.read_event().map_err(crate::error::corrupt)? {
            Event::Start(e) | Event::Empty(e)
                if e.local_name().as_ref() == "f" && attr(&e, "t").as_deref() == Some("array") =>
            {
                if let Some(a) = attr(&e, "ref").and_then(|r| area_of(&r)) {
                    v.push(a);
                }
            }
            Event::Eof => return Ok(v),
            _ => {}
        }
    }
}

/// A aba tem extensões que a gravação não ajusta?
fn has_extensions(xml: &[u8]) -> bool {
    let s = String::from_utf8_lossy(xml);
    [
        "sparklineGroups",
        "x14:conditionalFormatting",
        "x14:dataValidation",
        "slicerList",
        "timelineRefs",
    ]
    .iter()
    .any(|k| s.contains(k))
}

/// Elementos com posições que a gravação não ajusta.
fn has_other(xml: &[u8]) -> bool {
    let s = String::from_utf8_lossy(xml);
    [
        "<sortState",
        "<rowBreaks",
        "<colBreaks",
        "<protectedRanges",
        "<ignoredErrors",
        "dataTable",
        "<filterColumn",
        ":sortState",
        ":rowBreaks",
        ":colBreaks",
    ]
    .iter()
    .any(|k| s.contains(k))
}

fn table_ref(xml: &[u8]) -> Option<(Area, u32)> {
    let mut rd = Reader::from_reader(xml);
    loop {
        match rd.read_event().ok()? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "table" => {
                let totals = attr(&e, "totalsRowCount")
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                return Some((area_of(&attr(&e, "ref")?)?, totals));
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

fn source_sheet(xml: &[u8]) -> Option<String> {
    let mut rd = Reader::from_reader(xml);
    loop {
        match rd.read_event().ok()? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "worksheetSource" => {
                return attr(&e, "sheet");
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

const REL_COMMENTS: &str = "/comments";
const REL_DRAWING: &str = "/drawing";
const REL_VML: &str = "/vmlDrawing";

impl Workbook {
    /// Partes refeitas pelas operações de estrutura, em ordem.
    /// Partes refeitas (ou novas) e partes a tirar do pacote.
    pub(crate) fn apply_ops(&self, pkg: &mut Package) -> Result<OpsOutput, Error> {
        let mut changed: HashMap<String, Vec<u8>> = HashMap::new();
        let mut dropped: Vec<String> = Vec::new();
        if self.ops.is_empty() {
            return Ok((changed, dropped));
        }
        fn get(
            changed: &HashMap<String, Vec<u8>>,
            pkg: &mut Package,
            part: &str,
        ) -> Result<Vec<u8>, Error> {
            match changed.get(part) {
                Some(x) => Ok(x.clone()),
                None => pkg.read(part),
            }
        }
        fn put(changed: &mut HashMap<String, Vec<u8>>, part: &str, old: &[u8], new: Vec<u8>) {
            if new != old {
                changed.insert(part.to_string(), new);
            }
        }
        let charts: Vec<String> = pkg
            .names()
            .into_iter()
            .filter(|n| n.starts_with("xl/charts/chart") && n.ends_with(".xml"))
            .collect();
        for step in &self.ops {
            let (op, names) = match step {
                Step::Struct(op, names) => (op, names),
                Step::Sheets(edit, part) => {
                    let wb = &self.workbook_part;
                    let xml = get(&changed, pkg, wb)?;
                    let new = structure::workbook_sheets(&xml, edit)?;
                    put(&mut changed, wb, &xml, new);
                    let rels = rels_name(wb);
                    let rel_xml = get(&changed, pkg, &rels)?;
                    let ct = get(&changed, pkg, "[Content_Types].xml")?;
                    match edit {
                        structure::SheetListEdit::Add { rel_id, .. } => {
                            let dir = dir_of(wb);
                            let target = part.strip_prefix(&format!("{dir}/")).unwrap_or(part);
                            let r = structure::append_child(
                                &rel_xml,
                                &format!(
                                    "<Relationship Id=\"{rel_id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"{target}\"/>"
                                ),
                            )?;
                            put(&mut changed, &rels, &rel_xml, r);
                            let c = structure::append_child(
                                &ct,
                                &format!(
                                    "<Override PartName=\"/{part}\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
                                ),
                            )?;
                            put(&mut changed, "[Content_Types].xml", &ct, c);
                            changed.insert(part.clone(), structure::NEW_SHEET.as_bytes().to_vec());
                            dropped.retain(|d| d != part);
                        }
                        structure::SheetListEdit::Remove { .. } => {
                            let ids: Vec<String> = parse_rels(&rel_xml, dir_of(wb))?
                                .into_iter()
                                .filter(|r| r.target == *part)
                                .map(|r| r.id)
                                .collect();
                            let mut r = rel_xml.clone();
                            for id in ids {
                                r = structure::remove_exact(&r, "Relationship", "Id", &id)?;
                            }
                            put(&mut changed, &rels, &rel_xml, r);
                            let c = structure::remove_exact(
                                &ct,
                                "Override",
                                "PartName",
                                &format!("/{part}"),
                            )?;
                            put(&mut changed, "[Content_Types].xml", &ct, c);
                            changed.remove(part);
                            dropped.push(part.clone());
                            dropped.push(rels_name(part));
                        }
                        _ => {}
                    }
                    continue;
                }
                Step::Cols(part, cols) => {
                    let xml = get(&changed, pkg, part)?;
                    let new = sheet_layout::write_cols(&xml, cols)?;
                    put(&mut changed, part, &xml, new);
                    continue;
                }
                Step::RowHeight(part, r, h) => {
                    let xml = get(&changed, pkg, part)?;
                    let new = sheet_layout::write_row_height(&xml, *r, *h)?;
                    put(&mut changed, part, &xml, new);
                    continue;
                }
                Step::Freeze(part, f) => {
                    let xml = get(&changed, pkg, part)?;
                    let new = sheet_layout::write_freeze(&xml, *f)?;
                    put(&mut changed, part, &xml, new);
                    continue;
                }
                Step::Merges(part, m) => {
                    let xml = get(&changed, pkg, part)?;
                    let new = sheet_layout::write_merges(&xml, m)?;
                    put(&mut changed, part, &xml, new);
                    continue;
                }
            };
            let target = structure::positional(op).map(|p| p.0.to_lowercase());
            for (part, home) in names {
                let xml = get(&changed, pkg, part)?;
                let new = structure::sheet_part(&xml, home, op)?;
                put(&mut changed, part, &xml, new);
                if target.as_deref() != Some(home.to_lowercase().as_str()) {
                    continue;
                }
                let rels_part = rels_name(part);
                if !pkg.has(&rels_part) {
                    continue;
                }
                let rels = parse_rels(&pkg.read(&rels_part)?, dir_of(part))?;
                for r in &rels {
                    if !pkg.has(&r.target) {
                        continue;
                    }
                    let xml = get(&changed, pkg, &r.target)?;
                    let new = if r.kind.ends_with(REL_COMMENTS) {
                        structure::comments_part(&xml, op)?
                    } else if r.kind.ends_with(REL_DRAWING) {
                        structure::drawing_part(&xml, op)?
                    } else if r.kind.ends_with(REL_VML) {
                        structure::vml_part(&xml, op)
                    } else if r.kind.ends_with(REL_TABLE) {
                        structure::table_part(&xml, op)?
                    } else {
                        continue;
                    };
                    put(&mut changed, &r.target, &xml, new);
                }
            }
            for c in &charts {
                let xml = get(&changed, pkg, c)?;
                let new = structure::chart_part(&xml, op)?;
                put(&mut changed, c, &xml, new);
            }
            let xml = get(&changed, pkg, &self.workbook_part)?;
            // `workbook.xml` já tem os nomes da época da operação.
            let order: Vec<String> = crate::read::workbook_info(&xml)?
                .sheets
                .into_iter()
                .map(|s| s.name)
                .collect();
            let new = structure::workbook_part(&xml, &order, op)?;
            put(&mut changed, &self.workbook_part, &xml, new);
        }
        dropped.retain(|d| !changed.contains_key(d));
        Ok((changed, dropped))
    }

    /// (parte, nome) de cada aba agora.
    pub(crate) fn snapshot(&self) -> Vec<(String, String)> {
        self.sheets
            .iter()
            .map(|s| (s.part.clone(), s.name.clone()))
            .collect()
    }

    /// Nomes definidos acompanham a operação (o motor os lê da lista).
    pub(crate) fn adjust_names(&mut self, op: &Op) {
        let names: Vec<String> = self.sheets.iter().map(|s| s.name.clone()).collect();
        for d in &mut self.names {
            let home = d
                .local_sheet
                .and_then(|i| names.get(i))
                .map_or("", String::as_str);
            if let Ok(Some(t)) = adjust_text(&d.text, home, op) {
                d.text = t;
            }
        }
    }
}

impl Workbook {
    /// Larguras, alturas, painel congelado e mesclas da aba.
    pub fn sheet_layout(&self, sheet: usize) -> Option<&SheetLayout> {
        self.sheets.get(sheet).map(|s| &s.layout)
    }

    /// Largura das colunas `min..=max` em caracteres (`None`: padrão).
    pub fn set_col_width(
        &mut self,
        sheet: usize,
        min: u32,
        max: u32,
        width: Option<f64>,
    ) -> Result<(), Error> {
        if min == 0
            || min > max
            || max > MAX_COL
            || width.is_some_and(|w| !(0.0..=255.0).contains(&w))
        {
            return Err(Error::OutOfRange);
        }
        let s = self.sheets.get_mut(sheet).ok_or(Error::NoSheet)?;
        s.layout.set_width(min, max, width);
        let cols = s.layout.cols.clone();
        let part = self.sheets[sheet].part.clone();
        self.ops.push(Step::Cols(part, cols));
        Ok(())
    }

    /// Altura da linha em pontos (`None`: automática).
    pub fn set_row_height(
        &mut self,
        sheet: usize,
        row: u32,
        height: Option<f64>,
    ) -> Result<(), Error> {
        if row == 0 || row > MAX_ROW || height.is_some_and(|h| !(0.0..=409.0).contains(&h)) {
            return Err(Error::OutOfRange);
        }
        let s = self.sheets.get_mut(sheet).ok_or(Error::NoSheet)?;
        let info = s.layout.rows.entry(row).or_default();
        info.height = height;
        if info.height.is_none() && !info.hidden {
            s.layout.rows.remove(&row);
        }
        let part = self.sheets[sheet].part.clone();
        self.ops.push(Step::RowHeight(part, row, height));
        Ok(())
    }

    /// Congela as primeiras `rows` linhas e `cols` colunas (`None` ou
    /// `(0, 0)`: descongela).
    pub fn set_freeze(&mut self, sheet: usize, freeze: Option<(u32, u32)>) -> Result<(), Error> {
        let freeze = freeze.filter(|&(r, c)| r > 0 || c > 0);
        if freeze.is_some_and(|(r, c)| r >= MAX_ROW || c >= MAX_COL) {
            return Err(Error::OutOfRange);
        }
        let s = self.sheets.get_mut(sheet).ok_or(Error::NoSheet)?;
        s.layout.freeze = freeze;
        let part = self.sheets[sheet].part.clone();
        self.ops.push(Step::Freeze(part, freeze));
        Ok(())
    }

    /// Mescla o retângulo. Como o Excel, só o valor do canto superior
    /// esquerdo fica (o app avisa antes); recusa sobreposição com outra
    /// mescla ou com uma matriz.
    pub fn merge(&mut self, sheet: usize, area: Area) -> Result<(), Error> {
        let (r1, c1, r2, c2) = area;
        if r1 == 0
            || c1 == 0
            || r1 > r2
            || c1 > c2
            || r2 > MAX_ROW
            || c2 > MAX_COL
            || (r1, c1) == (r2, c2)
        {
            return Err(Error::OutOfRange);
        }
        let s = self.sheets.get(sheet).ok_or(Error::NoSheet)?;
        let hit = |a: &Area| a.0 <= r2 && a.2 >= r1 && a.1 <= c2 && a.3 >= c1;
        if s.layout.merges.iter().any(hit) {
            return Err(Error::Blocked(Blocked::Merge));
        }
        self.load_extras()?;
        if self.extras.as_ref().expect("carregado").arrays[sheet]
            .iter()
            .any(hit)
        {
            return Err(Error::Blocked(Blocked::ArrayFormula));
        }
        // Área derramada (spec 45): recusa antes de limpar qualquer célula.
        let s = &self.sheets[sheet];
        if s.grid
            .spills
            .iter()
            .any(|(&(a1, b1), &(a2, b2))| hit(&(a1, b1, a2, b2)))
        {
            return Err(Error::Blocked(Blocked::Spill));
        }
        let mut clear = Vec::new();
        for row in s.grid.rows.iter().filter(|r| (r1..=r2).contains(&r.r)) {
            for c in &row.cells {
                let col = u32::from(c.col);
                if (c1..=c2).contains(&col) && (row.r, col) != (r1, c1) && c.kind() != Kind::Empty {
                    clear.push((row.r, col));
                }
            }
        }
        for (r, c) in clear {
            self.set(sheet, r, c, Input::Clear)?;
        }
        let s = &mut self.sheets[sheet];
        s.layout.merges.push(area);
        let m = s.layout.merges.clone();
        let part = s.part.clone();
        self.ops.push(Step::Merges(part, m));
        Ok(())
    }

    /// Desfaz as mesclas que tocam o retângulo.
    pub fn unmerge(&mut self, sheet: usize, area: Area) -> Result<(), Error> {
        let (r1, c1, r2, c2) = area;
        let s = self.sheets.get_mut(sheet).ok_or(Error::NoSheet)?;
        let before = s.layout.merges.len();
        s.layout
            .merges
            .retain(|a| !(a.0 <= r2 && a.2 >= r1 && a.1 <= c2 && a.3 >= c1));
        if s.layout.merges.len() != before {
            let m = s.layout.merges.clone();
            let part = s.part.clone();
            self.ops.push(Step::Merges(part, m));
        }
        Ok(())
    }
}

impl Workbook {
    /// Texto da fórmula da célula na forma do arquivo; numa filha de
    /// compartilhada, o da mestre deslocado (para o editor).
    pub fn formula_text(&self, sheet: usize, row: u32, col: u32) -> Option<String> {
        let grid = &self.sheets.get(sheet)?.grid;
        let cell = grid.cell(row, col)?;
        if cell.kind() != Kind::Formula {
            return None;
        }
        let f = grid.formulas.get(cell.payload as usize)?;
        match f.kind() {
            FormulaKind::Shared { si, master: false } => {
                let groups = shared_groups(grid);
                let g = groups.get(&si)?;
                let ast = parse(grid.formula_text.get(g.text), Locale::En).ok()?;
                Some(to_file(&ast.offset(
                    i64::from(row) - i64::from(g.master.0),
                    i64::from(col) - i64::from(g.master.1),
                )))
            }
            _ => Some(grid.formula_text.get(f.text).to_string()),
        }
    }
}
