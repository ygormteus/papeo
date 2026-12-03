//! Pasta de trabalho aberta: leitura, edição, recálculo e gravação sem perdas.

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Write};
use std::ops::RangeInclusive;
use std::rc::Rc;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub use crate::calc::SpillWhy;
use crate::calc::{Book, Calc, CellId, Name, SpillWrites};
use crate::error::{corrupt, Blocked, Error};
use crate::formula::{parse, to_file, Locale, Value};
use crate::grid::{Arena, Cell, CellValue, Formula, FormulaKind, Grid, Kind};
use crate::package::{dir_of, parse_rels, rels_name, Package};
use crate::read::{dynamic_cms, shared_strings, sheet_grid, workbook_info, DefinedName};
use crate::sheet_layout::SheetLayout;
use crate::styles::{default_theme, theme_colors, Styles};
pub use crate::styles::{CellStyle, FormatChange, HAlign, VAlign};
pub use crate::write::Input;
use crate::write::{full_calc_on_load, remove_elements, splice_sheet, Edit, OutValue};
use crate::xml::{MAX_COL, MAX_ROW};

mod layout;
mod sheets;
pub use layout::StructureWarning;

/// Limite descompactado do pacote (spec 35 R22).
pub const MAX_UNCOMPRESSED: u64 = 500 * 1024 * 1024;

/// Teto de células preenchidas em toda a pasta: mantém a memória limitada
/// (cerca de 30 a 60 B por célula) mesmo num arquivo feito para inchar.
pub const MAX_CELLS: usize = 10_000_000;

/// Limites do Excel para o conteúdo de uma célula.
pub const MAX_TEXT_CHARS: usize = 32_767;
pub const MAX_FORMULA_CHARS: usize = 8_192;

const REL_OFFICE_DOCUMENT: &str = "/officeDocument";
const REL_WORKSHEET: &str = "/worksheet";
const REL_SHARED_STRINGS: &str = "/sharedStrings";
const REL_CALC_CHAIN: &str = "/calcChain";
const REL_STYLES: &str = "/styles";
const REL_THEME: &str = "/theme";
const REL_METADATA: &str = "/sheetMetadata";
const METADATA_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sheetMetadata";
const METADATA_CONTENT: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheetMetadata+xml";

/// `metadata.xml` criado quando a pasta ganha a primeira matriz dinâmica
/// (spec 45, R15): o mesmo que o Excel 365 grava, um tipo `XLDAPR` e um
/// metadado de célula (`cm="1"`).
/// `ref` atual de cada origem dinâmica da aba, por (linha, coluna).
type ArrayRefs = BTreeMap<(u32, u32), String>;

const NEW_METADATA: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<metadata xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" ",
    "xmlns:xda=\"http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray\">",
    "<metadataTypes count=\"1\"><metadataType name=\"XLDAPR\" minSupportedVersion=\"120000\" ",
    "copy=\"1\" pasteAll=\"1\" pasteValues=\"1\" merge=\"1\" splitFirst=\"1\" rowColShift=\"1\" ",
    "clearFormats=\"1\" clearComments=\"1\" assign=\"1\" coerce=\"1\" cellMeta=\"1\"/>",
    "</metadataTypes><futureMetadata name=\"XLDAPR\" count=\"1\"><bk><extLst>",
    "<ext uri=\"{bdbb8cdc-fa1e-496e-a857-3c3f30c029c3}\">",
    "<xda:dynamicArrayProperties fDynamic=\"1\" fCollapsed=\"0\"/></ext></extLst></bk>",
    "</futureMetadata><cellMetadata count=\"1\"><bk><rc t=\"1\" v=\"0\"/></bk></cellMetadata>",
    "</metadata>"
);

/// Teto de células de uma mudança de formato (célula vazia formatada vira
/// célula no arquivo). Linha e coluna inteiras ficam para os formatos de
/// linha/coluna do Excel.
pub const MAX_FORMAT_CELLS: u64 = 1 << 16;

struct Sheet {
    name: String,
    part: String,
    grid: Grid,
    layout: SheetLayout,
    edits: BTreeMap<(u32, u32), Edit>,
}

/// Uma célula para leitura.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellView<'a> {
    /// Valor; numa fórmula, o calculado pelo Papeo ou, se ele não sabe
    /// calcular, o último gravado no arquivo (R14).
    pub value: CellValue<'a>,
    /// Fórmula como no arquivo (inglês, sem `=`). Vazia na célula não mestre
    /// de uma fórmula compartilhada.
    pub formula: Option<&'a str>,
    pub formula_kind: Option<FormulaKind>,
    /// Fórmula que o Papeo não sabe calcular: o valor é o gravado (R14).
    pub uncalculated: bool,
    /// Fórmula em referência circular (o valor mostrado é 0).
    pub circular: bool,
    /// Índice do formato em `styles.xml` (`cellXfs`).
    pub style: u32,
}

pub struct Workbook {
    bytes: Vec<u8>,
    limit: u64,
    workbook_part: String,
    calc_chain: Option<String>,
    shared: Arena,
    sheets: Vec<Sheet>,
    names: Vec<DefinedName>,
    date1904: bool,
    locale: Locale,
    utc_offset_minutes: i32,
    /// Motor de cálculo, montado na primeira edição (ou em `recalc_all`).
    calc: Option<Calc>,
    styles: Styles,
    styles_part: Option<String>,
    /// Matrizes, tabelas e avisos de estrutura (carregados na 1ª operação).
    extras: Option<layout::Extras>,
    /// Mudanças de estrutura e de forma desde a última gravação, em ordem.
    ops: Vec<layout::Step>,
    /// Parte `metadata.xml` do pacote, se houver.
    metadata: Option<String>,
    /// `cm` de matriz dinâmica já presente no `metadata.xml` (spec 45).
    dynamic_cm: Option<u32>,
}

impl Workbook {
    pub fn open(bytes: Vec<u8>) -> Result<Workbook, Error> {
        Workbook::open_with_limit(bytes, MAX_UNCOMPRESSED)
    }

    /// Como [`Workbook::open`], com outro limite descompactado (testes).
    pub fn open_with_limit(bytes: Vec<u8>, limit: u64) -> Result<Workbook, Error> {
        let mut pkg = Package::open(&bytes, limit)?;
        let root = parse_rels(&pkg.read("_rels/.rels")?, "")?;
        let workbook_part = root
            .iter()
            .find(|r| r.kind.ends_with(REL_OFFICE_DOCUMENT))
            .map(|r| r.target.clone())
            .ok_or_else(|| corrupt("no officeDocument relationship"))?;
        let wb_rels = parse_rels(
            &pkg.read(&rels_name(&workbook_part))?,
            dir_of(&workbook_part),
        )?;
        let by_id: HashMap<&str, (&str, &str)> = wb_rels
            .iter()
            .map(|r| (r.id.as_str(), (r.kind.as_str(), r.target.as_str())))
            .collect();
        let shared = match wb_rels
            .iter()
            .find(|r| r.kind.ends_with(REL_SHARED_STRINGS))
        {
            Some(r) if pkg.has(&r.target) => shared_strings(&pkg.read(&r.target)?)?,
            _ => Arena::default(),
        };
        let calc_chain = wb_rels
            .iter()
            .find(|r| r.kind.ends_with(REL_CALC_CHAIN))
            .map(|r| r.target.clone());
        let theme = match wb_rels.iter().find(|r| r.kind.ends_with(REL_THEME)) {
            Some(r) if pkg.has(&r.target) => theme_colors(&pkg.read(&r.target)?),
            _ => default_theme(),
        };
        let styles_part = wb_rels
            .iter()
            .find(|r| r.kind.ends_with(REL_STYLES))
            .map(|r| r.target.clone())
            .filter(|t| pkg.has(t));
        let styles = match &styles_part {
            // Estilos ilegíveis (o Excel repara): a pasta abre, sem formatos,
            // e `set_format` recusa (nada se grava por cima deles).
            Some(p) => Styles::parse(&pkg.read(p)?, theme).unwrap_or_else(|_| Styles::empty()),
            None => Styles::empty(),
        };
        let metadata = wb_rels
            .iter()
            .find(|r| r.kind.ends_with(REL_METADATA))
            .map(|r| r.target.clone())
            .filter(|t| pkg.has(t));
        let dynamic = match &metadata {
            Some(m) => dynamic_cms(&pkg.read(m)?),
            None => Vec::new(),
        };
        let info = workbook_info(&pkg.read(&workbook_part)?)?;
        let mut sheets = Vec::new();
        // Posição em `<sheets>` → índice nas abas de planilha.
        let mut position = Vec::new();
        let mut cells = 0usize;
        for entry in info.sheets {
            let Some(&(kind, target)) = by_id.get(entry.rel_id.as_str()) else {
                return Err(corrupt(format!(
                    "sheet {} without relationship",
                    entry.name
                )));
            };
            // Abas de gráfico e de diálogo ficam preservadas, mas fora da grade.
            if !kind.ends_with(REL_WORKSHEET) {
                position.push(None);
                continue;
            }
            // Duas abas na mesma parte: a gravação de uma apagaria a da outra.
            if sheets.iter().any(|s: &Sheet| s.part == target) {
                return Err(corrupt(format!("sheet part {target} used twice")));
            }
            let (grid, layout) = sheet_grid(&pkg.read(target)?, &dynamic)?;
            cells = cells.saturating_add(grid.cell_count());
            if cells > MAX_CELLS {
                return Err(Error::TooLarge);
            }
            position.push(Some(sheets.len()));
            sheets.push(Sheet {
                name: entry.name,
                part: target.to_string(),
                grid,
                layout,
                edits: BTreeMap::new(),
            });
        }
        if sheets.is_empty() {
            return Err(corrupt("no worksheet"));
        }
        // Nome local de aba de gráfico não serve às fórmulas: fica de fora.
        let names = info
            .names
            .into_iter()
            .filter_map(|mut n| match n.local_sheet {
                None => Some(n),
                Some(p) => {
                    n.local_sheet = Some((*position.get(p)?)?);
                    Some(n)
                }
            })
            .collect();
        drop(pkg);
        Ok(Workbook {
            bytes,
            limit,
            workbook_part,
            calc_chain,
            shared,
            sheets,
            names,
            date1904: info.date1904,
            locale: Locale::En,
            utc_offset_minutes: 0,
            calc: None,
            styles,
            styles_part,
            extras: None,
            ops: Vec::new(),
            metadata,
            dynamic_cm: dynamic.first().copied(),
        })
    }

    pub fn sheet_count(&self) -> usize {
        self.sheets.len()
    }

    pub fn sheet_name(&self, sheet: usize) -> Option<&str> {
        self.sheets.get(sheet).map(|s| s.name.as_str())
    }

    /// Células preenchidas (com valor, fórmula ou formato) da aba.
    pub fn cell_count(&self, sheet: usize) -> usize {
        self.sheets.get(sheet).map_or(0, |s| s.grid.cell_count())
    }

    /// Maior linha e maior coluna com célula na aba (0 sem células).
    pub fn extent(&self, sheet: usize) -> (u32, u32) {
        self.sheets.get(sheet).map_or((0, 0), |s| s.grid.extent())
    }

    /// Memória ocupada pelas células e textos (spec 35 R19), sem o arquivo
    /// nem o motor de cálculo.
    pub fn heap_bytes(&self) -> usize {
        self.shared.heap_bytes()
            + self
                .sheets
                .iter()
                .map(|s| s.grid.heap_bytes())
                .sum::<usize>()
    }

    pub fn is_modified(&self) -> bool {
        self.sheets.iter().any(|s| !s.edits.is_empty())
            || self.styles.is_modified()
            || !self.ops.is_empty()
    }

    /// Formato resolvido de um índice de estilo ([`CellView::style`]).
    pub fn style(&self, style: u32) -> CellStyle {
        self.styles.cell_style(style)
    }

    /// Muda o formato das células do retângulo, mantendo o conteúdo. Os
    /// estilos existentes não mudam: o que faltar é acrescentado ao fim.
    pub fn set_format(
        &mut self,
        sheet: usize,
        rows: RangeInclusive<u32>,
        cols: RangeInclusive<u32>,
        change: &FormatChange,
    ) -> Result<(), Error> {
        let (r1, r2, c1, c2) = (*rows.start(), *rows.end(), *cols.start(), *cols.end());
        if r1 == 0 || c1 == 0 || r1 > r2 || c1 > c2 || r2 > MAX_ROW || c2 > MAX_COL {
            return Err(Error::OutOfRange);
        }
        if u64::from(r2 - r1 + 1) * u64::from(c2 - c1 + 1) > MAX_FORMAT_CELLS {
            return Err(Error::TooLarge);
        }
        if sheet >= self.sheets.len() {
            return Err(Error::NoSheet);
        }
        let mut derived: HashMap<u32, u32> = HashMap::new();
        for row in r1..=r2 {
            for col in c1..=c2 {
                let s = &self.sheets[sheet];
                let current = s.grid.cell(row, col).copied();
                let base = current.map_or(0, |c| c.style);
                let new = match derived.get(&base) {
                    Some(&n) => n,
                    None => {
                        let n = self.styles.derive(base, change)?;
                        derived.insert(base, n);
                        n
                    }
                };
                if new == base {
                    continue;
                }
                let s = &mut self.sheets[sheet];
                match current {
                    Some(c) if c.kind() == Kind::Empty && new == 0 => s.grid.remove(row, col),
                    Some(mut c) => {
                        c.style = new;
                        s.grid.put(row, c);
                    }
                    None => s.grid.put(row, Cell::new(col as u16, new, Kind::Empty, 0)),
                }
                match s.edits.get_mut(&(row, col)) {
                    Some(e) => e.style = new,
                    None => {
                        s.edits.insert((row, col), Edit::restyle(new));
                    }
                }
            }
        }
        Ok(())
    }

    /// Pasta com datas a partir de 1904.
    pub fn date1904(&self) -> bool {
        self.date1904
    }

    /// Idioma das conversões de texto e número no cálculo (como o Excel,
    /// que usa o idioma do sistema). Padrão: inglês.
    pub fn set_locale(&mut self, locale: Locale) {
        self.locale = locale;
        if let Some(c) = self.calc.as_mut() {
            c.locale = locale;
        }
    }

    /// Fuso horário local para AGORA e HOJE, em minutos a somar ao UTC.
    pub fn set_utc_offset_minutes(&mut self, minutes: i32) {
        self.utc_offset_minutes = minutes;
        if let Some(c) = self.calc.as_mut() {
            c.utc_offset_minutes = minutes;
        }
    }

    fn book(&self) -> Book<'_> {
        Book {
            names: self.sheets.iter().map(|s| s.name.as_str()).collect(),
            grids: self.sheets.iter().map(|s| &s.grid).collect(),
            shared: &self.shared,
            merges: self
                .sheets
                .iter()
                .map(|s| s.layout.merges.as_slice())
                .collect(),
        }
    }

    /// Recalcula a partir das células mudadas e grava na grade o que as
    /// matrizes dinâmicas derramaram (spec 45).
    fn recalc_from(&mut self, changed: &[CellId]) {
        let Some(mut calc) = self.calc.take() else {
            return;
        };
        calc.recalc(&self.book(), changed);
        let w = calc.take_spill_writes();
        self.calc = Some(calc);
        self.apply_spills(w);
    }

    /// Grava as células derramadas na grade (e nas edições, para o
    /// arquivo) e atualiza as áreas.
    fn apply_spills(&mut self, w: SpillWrites) {
        for ((sheet, row, col), v) in w.cells {
            let Some(s) = self.sheets.get_mut(sheet) else {
                continue;
            };
            let style = s.grid.cell(row, col).map_or(0, |c| c.style);
            let c16 = col as u16;
            let (cell, edit) = match &v {
                Value::Number(n) => (
                    Some(Cell::new(c16, style, Kind::Number, n.to_bits())),
                    Edit::new(Input::Number(*n), style),
                ),
                // Arena cheia: a célula fica vazia, nunca com o valor antigo.
                Value::Text(t) => match s.grid.texts.try_intern(t) {
                    Some(i) => (
                        Some(Cell::new(c16, style, Kind::Text, u64::from(i))),
                        Edit::new(Input::Text(t.to_string()), style),
                    ),
                    None => (
                        (style != 0).then(|| Cell::new(c16, style, Kind::Empty, 0)),
                        Edit::new(Input::Clear, style),
                    ),
                },
                Value::Bool(b) => (
                    Some(Cell::new(c16, style, Kind::Bool, u64::from(*b))),
                    Edit::plain(OutValue::Bool(*b), style),
                ),
                Value::Error(k) => match s.grid.texts.try_intern(k.en()) {
                    Some(i) => (
                        Some(Cell::new(c16, style, Kind::Error, u64::from(i))),
                        Edit::plain(OutValue::Error(k.en()), style),
                    ),
                    None => (
                        (style != 0).then(|| Cell::new(c16, style, Kind::Empty, 0)),
                        Edit::new(Input::Clear, style),
                    ),
                },
                Value::Empty | Value::Array(_) => (
                    (style != 0).then(|| Cell::new(c16, style, Kind::Empty, 0)),
                    Edit::new(Input::Clear, style),
                ),
            };
            match cell {
                Some(c) => s.grid.put(row, c),
                None => s.grid.remove(row, col),
            }
            s.edits.insert((row, col), edit);
        }
        for ((sheet, row, col), area) in w.areas {
            let Some(s) = self.sheets.get_mut(sheet) else {
                continue;
            };
            match area {
                Some(a) => {
                    s.grid.spills.insert((row, col), (a.r2, a.c2));
                }
                None => {
                    s.grid.spills.remove(&(row, col));
                }
            }
        }
    }

    /// Origem da área derramada a que a célula pertence (`None` também na
    /// própria origem). Células derramadas são só de leitura (R11, R13).
    pub fn spill_origin(&self, sheet: usize, row: u32, col: u32) -> Option<(u32, u32)> {
        let o = self.sheets.get(sheet)?.grid.spill_owner(row, col)?;
        (o != (row, col)).then_some(o)
    }

    /// Áreas derramadas (origem no canto superior esquerdo) que cruzam o
    /// retângulo: (linha 1, coluna 1, linha 2, coluna 2).
    pub fn spills_in(
        &self,
        sheet: usize,
        rows: RangeInclusive<u32>,
        cols: RangeInclusive<u32>,
    ) -> Vec<(u32, u32, u32, u32)> {
        let Some(s) = self.sheets.get(sheet) else {
            return Vec::new();
        };
        s.grid
            .spills
            .range(..=(*rows.end(), u32::MAX))
            .filter(|(&(r1, c1), &(r2, c2))| {
                r2 >= *rows.start() && c1 <= *cols.end() && c2 >= *cols.start() && r1 <= *rows.end()
            })
            .map(|(&(r1, c1), &(r2, c2))| (r1, c1, r2, c2))
            .collect()
    }

    /// Por que a fórmula da célula está em `#SPILL!` (R6, R8).
    pub fn spill_blocked(&self, sheet: usize, row: u32, col: u32) -> Option<SpillWhy> {
        let calc = self.calc.as_ref()?;
        calc.blocked.get(&(sheet, row, col)).map(|b| b.1)
    }

    /// A fórmula da célula está em `#SPILL!` (a gravação a mantém dinâmica).
    pub(crate) fn is_spill_blocked(&self, sheet: usize, row: u32, col: u32) -> bool {
        self.calc
            .as_ref()
            .is_some_and(|c| c.blocked.contains_key(&(sheet, row, col)))
    }

    /// Monta o motor de cálculo (análise das fórmulas e índice de
    /// dependências). Feito sozinho na primeira edição; o app pode chamar
    /// antes, numa thread de trabalho, para a primeira edição ser imediata.
    pub fn prepare_calc(&mut self) {
        if self.calc.is_some() {
            return;
        }
        let mut names: HashMap<String, Vec<Name>> = HashMap::new();
        for n in &self.names {
            if let Ok(e) = parse(&n.text, Locale::En) {
                names.entry(n.name.to_uppercase()).or_default().push(Name {
                    local_sheet: n.local_sheet,
                    expr: Rc::new(e),
                });
            }
        }
        let mut calc = Calc::build(&self.book(), names, self.date1904);
        calc.locale = self.locale;
        calc.utc_offset_minutes = self.utc_offset_minutes;
        // Fórmulas sem valor gravado (arquivo de outro programa, por exemplo).
        let book = self.book();
        let mut missing = Vec::new();
        for (s, grid) in book.grids.iter().enumerate() {
            for row in &grid.rows {
                for cell in &row.cells {
                    if cell.kind() == Kind::Formula
                        && grid
                            .formulas
                            .get(cell.payload as usize)
                            .is_some_and(|f| f.value_kind() == Kind::Empty)
                    {
                        missing.push((s, row.r, u32::from(cell.col)));
                    }
                }
            }
        }
        if !missing.is_empty() {
            calc.recalc(&book, &missing);
        }
        let w = calc.take_spill_writes();
        self.calc = Some(calc);
        self.apply_spills(w);
    }

    /// Recalcula todas as fórmulas.
    pub fn recalc_all(&mut self) {
        self.prepare_calc();
        let Some(mut calc) = self.calc.take() else {
            return;
        };
        calc.recalc_all(&self.book());
        let w = calc.take_spill_writes();
        self.calc = Some(calc);
        self.apply_spills(w);
    }

    fn view<'a>(&'a self, sheet: usize, row: u32, cell: &Cell) -> CellView<'a> {
        let grid = &self.sheets[sheet].grid;
        let value = |kind: Kind, payload: u64| -> CellValue<'a> {
            match kind {
                Kind::Number => CellValue::Number(f64::from_bits(payload)),
                Kind::Shared => CellValue::Text(self.shared.get(payload as u32)),
                Kind::Text => CellValue::Text(grid.texts.get(payload as u32)),
                Kind::Bool => CellValue::Bool(payload != 0),
                Kind::Error => CellValue::Error(grid.texts.get(payload as u32)),
                Kind::Empty | Kind::Formula => CellValue::Empty,
            }
        };
        match cell.kind() {
            Kind::Formula => {
                let id = (sheet, row, u32::from(cell.col));
                let f: Option<&Formula> = grid.formulas.get(cell.payload as usize);
                let calc = self.calc.as_ref();
                let computed = calc.and_then(|c| c.values.get(&id)).map(|v| match v {
                    Value::Number(n) => CellValue::Number(*n),
                    Value::Text(t) => CellValue::Text(t),
                    Value::Bool(b) => CellValue::Bool(*b),
                    Value::Error(k) => CellValue::Error(k.en()),
                    Value::Empty | Value::Array(_) => CellValue::Empty,
                });
                CellView {
                    value: computed.unwrap_or_else(|| {
                        f.map_or(CellValue::Empty, |f| value(f.value_kind(), f.value))
                    }),
                    formula: f.map(|f| grid.formula_text.get(f.text)),
                    formula_kind: f.map(Formula::kind),
                    uncalculated: calc.is_some_and(|c| c.uncalculated.contains(&id)),
                    circular: calc.is_some_and(|c| c.circular.contains(&id)),
                    style: cell.style,
                }
            }
            k => CellView {
                value: value(k, cell.payload),
                formula: None,
                formula_kind: None,
                uncalculated: false,
                circular: false,
                style: cell.style,
            },
        }
    }

    pub fn cell(&self, sheet: usize, row: u32, col: u32) -> Option<CellView<'_>> {
        let s = self.sheets.get(sheet)?;
        let cell = s.grid.cell(row, col)?;
        Some(self.view(sheet, row, cell))
    }

    /// Células preenchidas numa faixa (a área visível da grade; spec 35 R18).
    pub fn cells_in(
        &self,
        sheet: usize,
        rows: RangeInclusive<u32>,
        cols: RangeInclusive<u32>,
    ) -> Vec<(u32, u32, CellView<'_>)> {
        let Some(s) = self.sheets.get(sheet) else {
            return Vec::new();
        };
        let first = s.grid.rows.partition_point(|r| r.r < *rows.start());
        let mut out = Vec::new();
        for row in s.grid.rows[first..]
            .iter()
            .take_while(|r| r.r <= *rows.end())
        {
            let start = row
                .cells
                .partition_point(|c| u32::from(c.col) < *cols.start());
            for cell in row.cells[start..]
                .iter()
                .take_while(|c| u32::from(c.col) <= *cols.end())
            {
                out.push((row.r, u32::from(cell.col), self.view(sheet, row.r, cell)));
            }
        }
        out
    }

    /// Edita uma célula e recalcula as que dependem dela. O formato da
    /// célula é mantido. Fórmulas vêm na forma do arquivo (inglês, `,`), com
    /// ou sem `=`; o app converte a forma da tela com
    /// [`crate::formula::display_to_file`].
    pub fn set(&mut self, sheet: usize, row: u32, col: u32, input: Input) -> Result<(), Error> {
        if !(1..=MAX_ROW).contains(&row) || !(1..=MAX_COL).contains(&col) {
            return Err(Error::OutOfRange);
        }
        let input = match input {
            Input::Number(n) if !n.is_finite() => return Err(Error::OutOfRange),
            Input::Text(t) if t.chars().count() > MAX_TEXT_CHARS => return Err(Error::TooLong),
            Input::Formula(f) => {
                let body = f.strip_prefix('=').unwrap_or(&f);
                if body.trim().is_empty() {
                    return Err(Error::EmptyFormula);
                }
                if body.chars().count() > MAX_FORMULA_CHARS {
                    return Err(Error::TooLong);
                }
                let expr = parse(body, Locale::En).map_err(|e| Error::BadFormula { pos: e.pos })?;
                let text = to_file(&expr);
                if text.chars().count() > MAX_FORMULA_CHARS {
                    return Err(Error::TooLong);
                }
                Input::Formula(text)
            }
            other => other,
        };
        let s = self.sheets.get(sheet).ok_or(Error::NoSheet)?;
        // Célula derramada: só a origem se edita (R11).
        if s.grid
            .spill_owner(row, col)
            .is_some_and(|o| o != (row, col))
        {
            return Err(Error::Blocked(Blocked::Spill));
        }
        let current = s.grid.cell(row, col).copied();
        let fkind = current
            .filter(|c| c.kind() == Kind::Formula)
            .and_then(|c| s.grid.formulas.get(c.payload as usize).map(Formula::kind));
        // Motor antes da mudança: o índice se monta com o estado anterior.
        self.prepare_calc();
        match fkind {
            // Mestre de compartilhada: as outras células viram fórmulas
            // comuns com o próprio texto, e a mestre pode mudar.
            Some(FormulaKind::Shared { si, master: true }) => {
                self.unshare(sheet, si)?;
                self.calc = None;
                self.prepare_calc();
            }
            Some(FormulaKind::Array) => {
                if let Some(x) = self.extras.as_mut() {
                    x.arrays[sheet].retain(|a| (a.0, a.1) != (row, col));
                }
            }
            _ => {}
        }
        // Origem trocada ou apagada: a área derramada se esvazia (R12).
        let mut changed: Vec<CellId> = vec![(sheet, row, col)];
        if let Some((r2, c2)) = self.sheets[sheet].grid.spills.remove(&(row, col)) {
            let mut cleared = Vec::new();
            for r in row..=r2 {
                for c in col..=c2 {
                    if (r, c) != (row, col) {
                        cleared.push(((sheet, r, c), Value::Empty));
                        changed.push((sheet, r, c));
                    }
                }
            }
            self.apply_spills(SpillWrites {
                cells: cleared,
                areas: Vec::new(),
            });
        }
        let s = &mut self.sheets[sheet];
        let style = current.map_or(0, |c| c.style);
        let c16 = col as u16;
        match &input {
            Input::Number(n) => s
                .grid
                .put(row, Cell::new(c16, style, Kind::Number, n.to_bits())),
            Input::Text(t) => {
                let i = s.grid.texts.try_push(t).ok_or(Error::TooLarge)?;
                s.grid
                    .put(row, Cell::new(c16, style, Kind::Text, u64::from(i)));
            }
            Input::Formula(f) => {
                let text = s.grid.formula_text.try_push(f).ok_or(Error::TooLarge)?;
                // Fórmula digitada no Papeo derrama, como no Excel 365.
                s.grid
                    .formulas
                    .push(Formula::new(text, FormulaKind::Dynamic));
                let idx = (s.grid.formulas.len() - 1) as u64;
                s.grid.put(row, Cell::new(c16, style, Kind::Formula, idx));
            }
            // Sem formato, a célula some do arquivo; o modelo acompanha.
            Input::Clear if style == 0 => s.grid.remove(row, col),
            Input::Clear => s.grid.put(row, Cell::new(c16, style, Kind::Empty, 0)),
        }
        let is_formula = matches!(input, Input::Formula(_));
        s.edits.insert((row, col), Edit::new(input, style));
        let id: CellId = (sheet, row, col);
        if let Some(mut calc) = self.calc.take() {
            calc.unindex_cell(id);
            calc.touch(id);
            let book = self.book();
            if is_formula {
                calc.index_cell(&book, id);
            }
            drop(book);
            self.calc = Some(calc);
            self.recalc_from(&changed);
        }
        Ok(())
    }

    /// Bytes do arquivo gravado. Sem edições, devolve o original intacto.
    /// Depois de gravar, o resultado passa a ser a base das próximas edições.
    pub fn save(&mut self) -> Result<Vec<u8>, Error> {
        if !self.is_modified() {
            return Ok(self.bytes.clone());
        }
        let (out, created) = self.write()?;
        // Confere o próprio resultado antes de aceitá-lo como base.
        Package::open(&out, self.limit.saturating_mul(2))?;
        self.bytes = out.clone();
        if let Some(part) = created {
            self.metadata = Some(part);
            self.dynamic_cm = Some(1);
        }
        self.styles.saved();
        self.ops.clear();
        for s in &mut self.sheets {
            s.edits.clear();
        }
        Ok(out)
    }

    /// `cm` para gravar uma matriz dinâmica nova: o do arquivo ou o do
    /// `metadata.xml` a criar. `None`: o arquivo tem `metadata.xml` sem o
    /// tipo dinâmico; a fórmula sai como matriz antiga (ver spec 45).
    fn new_cm(&self) -> Option<u32> {
        match (self.dynamic_cm, &self.metadata) {
            (Some(cm), _) => Some(cm),
            (None, None) => Some(1),
            (None, Some(_)) => None,
        }
    }

    /// Edições da aba mais os valores recalculados pelo Papeo que mudaram,
    /// e o `ref` atual de cada matriz dinâmica do arquivo (spec 45, R15).
    fn edits_to_write(&self, sheet: usize) -> (BTreeMap<(u32, u32), Edit>, ArrayRefs) {
        let mut edits = self.edits_with_values(sheet);
        let s = &self.sheets[sheet];
        let mut refs = BTreeMap::new();
        for row in &s.grid.rows {
            for cell in &row.cells {
                if cell.kind() != Kind::Formula {
                    continue;
                }
                let Some(f) = s.grid.formulas.get(cell.payload as usize) else {
                    continue;
                };
                if f.kind() != FormulaKind::Dynamic {
                    continue;
                }
                let (r, c) = (row.r, u32::from(cell.col));
                let area = s.grid.spills.get(&(r, c)).copied().unwrap_or((r, c));
                let text = area_ref(r, c, area.0, area.1);
                match edits.get_mut(&(r, c)) {
                    Some(e) if matches!(e.input, Input::Formula(_)) => {
                        let Input::Formula(t) = &e.input else {
                            continue;
                        };
                        let dynamic = s.grid.spills.contains_key(&(r, c))
                            || self.is_spill_blocked(sheet, r, c)
                            || may_spill(t);
                        if dynamic {
                            e.array = Some((self.new_cm(), text));
                        }
                    }
                    _ => {
                        refs.insert((r, c), text);
                    }
                }
            }
        }
        (edits, refs)
    }

    fn edits_with_values(&self, sheet: usize) -> BTreeMap<(u32, u32), Edit> {
        let s = &self.sheets[sheet];
        let mut edits = s.edits.clone();
        let Some(calc) = self.calc.as_ref() else {
            return edits;
        };
        let book = self.book();
        for (&(sh, row, col), v) in &calc.values {
            if sh != sheet {
                continue;
            }
            let Some(out) = out_value(v) else { continue };
            match edits.get_mut(&(row, col)) {
                Some(e) if e.restyle => {
                    // Formato novo numa fórmula do arquivo: o valor também
                    // muda se o Papeo recalculou.
                    let stored = s.grid.cell(row, col).map(|c| book.stored(sheet, c));
                    if stored.is_some_and(|st| !same(&st, v)) {
                        e.revalue = true;
                        e.value = Some(out);
                    }
                }
                Some(e) if matches!(e.input, Input::Formula(_)) => e.value = Some(out),
                Some(_) => {}
                None => {
                    let Some(cell) = s.grid.cell(row, col) else {
                        continue;
                    };
                    if !same(&book.stored(sheet, cell), v) {
                        edits.insert((row, col), Edit::revalue(out));
                    }
                }
            }
        }
        edits
    }

    /// Pacote gravado e, se criou o `metadata.xml`, o nome da parte.
    fn write(&self) -> Result<(Vec<u8>, Option<String>), Error> {
        let mut pkg = Package::open(&self.bytes, self.limit)?;
        let (mut changed, dropped) = self.apply_ops(&mut pkg)?;
        let mut needs_metadata = false;
        for (i, s) in self.sheets.iter().enumerate() {
            let (edits, refs) = self.edits_to_write(i);
            if edits.is_empty() {
                continue;
            }
            needs_metadata |= self.metadata.is_none()
                && edits
                    .values()
                    .any(|e| e.array.as_ref().is_some_and(|a| a.0.is_some()));
            let base = match changed.get(&s.part) {
                Some(x) => x.clone(),
                None => pkg.read(&s.part)?,
            };
            changed.insert(s.part.clone(), splice_sheet(&base, &edits, &refs)?);
        }
        if let Some(part) = self
            .styles_part
            .as_ref()
            .filter(|_| self.styles.is_modified())
        {
            changed.insert(part.clone(), self.styles.write(&pkg.read(part)?)?);
        }
        // Valores de fórmulas que o Papeo não calcula podem ter ficado velhos:
        // o Excel recalcula ao abrir. A cadeia de cálculo é refeita por ele.
        let wb = match changed.get(&self.workbook_part) {
            Some(x) => x.clone(),
            None => pkg.read(&self.workbook_part)?,
        };
        changed.insert(self.workbook_part.clone(), full_calc_on_load(&wb)?);
        let mut drop_part = None;
        if let Some(cc) = self.calc_chain.as_deref().filter(|cc| pkg.has(cc)) {
            drop_part = Some(cc.to_string());
            let rels = rels_name(&self.workbook_part);
            let xml = pkg.read(&rels)?;
            changed.insert(
                rels,
                remove_elements(&xml, "Relationship", "Type", REL_CALC_CHAIN)?,
            );
            let ct = pkg.read("[Content_Types].xml")?;
            let name = format!("/{cc}");
            changed.insert(
                "[Content_Types].xml".into(),
                remove_elements(&ct, "Override", "PartName", &name)?,
            );
        }
        // Primeira matriz dinâmica da pasta: cria o `metadata.xml` com o tipo
        // e a relação (R15).
        let mut created = None;
        if needs_metadata {
            let dir = dir_of(&self.workbook_part);
            // Pasta na raiz do pacote: sem barra no começo do nome.
            let name = |n: u32| {
                let file = if n == 1 {
                    "metadata.xml".to_string()
                } else {
                    format!("metadata{n}.xml")
                };
                if dir.is_empty() {
                    file
                } else {
                    format!("{dir}/{file}")
                }
            };
            let mut part = name(1);
            let mut n = 1;
            while pkg.has(&part) || changed.contains_key(&part) {
                n += 1;
                part = name(n);
            }
            let rels = rels_name(&self.workbook_part);
            let rel_xml = match changed.get(&rels) {
                Some(x) => x.clone(),
                None => pkg.read(&rels)?,
            };
            let ids: Vec<String> = parse_rels(&rel_xml, dir)?
                .into_iter()
                .map(|r| r.id)
                .collect();
            let mut k = ids.len() + 1;
            while ids.contains(&format!("rId{k}")) {
                k += 1;
            }
            let target = part.strip_prefix(&format!("{dir}/")).unwrap_or(&part);
            changed.insert(
                rels.clone(),
                crate::structure::append_child(
                    &rel_xml,
                    &format!("<Relationship Id=\"rId{k}\" Type=\"{METADATA_TYPE}\" Target=\"{target}\"/>"),
                )?,
            );
            let ct = match changed.get("[Content_Types].xml") {
                Some(x) => x.clone(),
                None => pkg.read("[Content_Types].xml")?,
            };
            changed.insert(
                "[Content_Types].xml".into(),
                crate::structure::append_child(
                    &ct,
                    &format!("<Override PartName=\"/{part}\" ContentType=\"{METADATA_CONTENT}\"/>"),
                )?,
            );
            changed.insert(part.clone(), NEW_METADATA.as_bytes().to_vec());
            created = Some(part);
        }
        drop(pkg);

        let mut zip = ZipArchive::new(Cursor::new(&self.bytes[..])).map_err(corrupt)?;
        let mut out = ZipWriter::new(Cursor::new(Vec::with_capacity(self.bytes.len() + 4096)));
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for i in 0..zip.len() {
            let name = zip
                .by_index_raw(i)
                .map_err(corrupt)?
                .name()
                .map_err(corrupt)?
                .to_string();
            if drop_part.as_deref() == Some(name.as_str()) || dropped.contains(&name) {
                continue;
            }
            match changed.get(&name) {
                Some(data) => {
                    out.start_file(name.as_str(), opts).map_err(corrupt)?;
                    out.write_all(data).map_err(corrupt)?;
                }
                // Sem recomprimir: os bytes saem iguais.
                None => out
                    .raw_copy_file(zip.by_index_raw(i).map_err(corrupt)?)
                    .map_err(corrupt)?,
            }
        }
        // Partes novas (abas criadas), em ordem estável.
        let mut new_parts: Vec<&String> = changed
            .keys()
            .filter(|k| zip.index_for_name(k).is_none())
            .collect();
        new_parts.sort();
        for name in new_parts {
            out.start_file(name.as_str(), opts).map_err(corrupt)?;
            out.write_all(&changed[name]).map_err(corrupt)?;
        }
        Ok((out.finish().map_err(corrupt)?.into_inner(), created))
    }
}

/// `A1` ou `A1:C3`.
fn area_ref(r1: u32, c1: u32, r2: u32, c2: u32) -> String {
    let a = format!("{}{r1}", crate::xml::col_name(c1));
    if (r1, c1) == (r2, c2) {
        a
    } else {
        format!("{a}:{}{r2}", crate::xml::col_name(c2))
    }
}

/// Fórmula (forma do arquivo) que pode devolver matriz conforme os dados:
/// grava-se como matriz dinâmica mesmo com resultado de uma célula, senão
/// o Excel a abriria com interseção implícita (`@`).
fn may_spill(text: &str) -> bool {
    let Ok(e) = parse(text.strip_prefix('=').unwrap_or(text), Locale::En) else {
        return false;
    };
    let mut hit = false;
    e.for_each_call(&mut |name| {
        hit |= matches!(
            name,
            "FILTER" | "UNIQUE" | "SORT" | "SORTBY" | "SEQUENCE" | "ANCHORARRAY" | "TRANSPOSE"
        );
    });
    hit
}

fn out_value(v: &Value) -> Option<OutValue> {
    Some(match v {
        Value::Number(n) => OutValue::Number(*n),
        Value::Text(t) => OutValue::Text(t.to_string()),
        Value::Bool(b) => OutValue::Bool(*b),
        Value::Error(k) => OutValue::Error(k.en()),
        Value::Empty | Value::Array(_) => return None,
    })
}

/// Mesmo valor guardado (número bit a bit, para não regravar à toa).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.to_bits() == y.to_bits(),
        _ => a == b,
    }
}
