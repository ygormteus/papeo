//! Pasta de trabalho aberta: leitura, edição e gravação sem perdas.

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Write};
use std::ops::RangeInclusive;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::error::{corrupt, Error};
use crate::grid::{Arena, Cell, CellValue, Formula, FormulaKind, Grid, Kind};
use crate::package::{dir_of, parse_rels, rels_name, Package};
use crate::read::{shared_strings, sheet_grid, workbook_sheets};
pub use crate::write::Input;
use crate::write::{full_calc_on_load, remove_elements, splice_sheet, Edit};
use crate::xml::{MAX_COL, MAX_ROW};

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

struct Sheet {
    name: String,
    part: String,
    grid: Grid,
    edits: BTreeMap<(u32, u32), Edit>,
}

/// Uma célula para leitura.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellView<'a> {
    /// Valor; numa fórmula, o último valor calculado (pelo arquivo ou pelo
    /// Papeo). Vazio numa fórmula recém-editada (etapa 2 calcula).
    pub value: CellValue<'a>,
    /// Fórmula como no arquivo (inglês, sem `=`). Vazia na célula não mestre
    /// de uma fórmula compartilhada.
    pub formula: Option<&'a str>,
    pub formula_kind: Option<FormulaKind>,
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
        let mut sheets = Vec::new();
        let mut cells = 0usize;
        for entry in workbook_sheets(&pkg.read(&workbook_part)?)? {
            let Some(&(kind, target)) = by_id.get(entry.rel_id.as_str()) else {
                return Err(corrupt(format!(
                    "sheet {} without relationship",
                    entry.name
                )));
            };
            // Abas de gráfico e de diálogo ficam preservadas, mas fora da grade.
            if !kind.ends_with(REL_WORKSHEET) {
                continue;
            }
            // Duas abas na mesma parte: a gravação de uma apagaria a da outra.
            if sheets.iter().any(|s: &Sheet| s.part == target) {
                return Err(corrupt(format!("sheet part {target} used twice")));
            }
            let grid = sheet_grid(&pkg.read(target)?)?;
            cells = cells.saturating_add(grid.cell_count());
            if cells > MAX_CELLS {
                return Err(Error::TooLarge);
            }
            sheets.push(Sheet {
                name: entry.name,
                part: target.to_string(),
                grid,
                edits: BTreeMap::new(),
            });
        }
        if sheets.is_empty() {
            return Err(corrupt("no worksheet"));
        }
        drop(pkg);
        Ok(Workbook {
            bytes,
            limit,
            workbook_part,
            calc_chain,
            shared,
            sheets,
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

    /// Memória ocupada pelas células e textos (spec 35 R19), sem o arquivo.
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
    }

    fn view<'a>(&'a self, grid: &'a Grid, cell: &Cell) -> CellView<'a> {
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
                let f: Option<&Formula> = grid.formulas.get(cell.payload as usize);
                CellView {
                    value: f.map_or(CellValue::Empty, |f| value(f.value_kind(), f.value)),
                    formula: f.map(|f| grid.formula_text.get(f.text)),
                    formula_kind: f.map(Formula::kind),
                    style: cell.style,
                }
            }
            k => CellView {
                value: value(k, cell.payload),
                formula: None,
                formula_kind: None,
                style: cell.style,
            },
        }
    }

    pub fn cell(&self, sheet: usize, row: u32, col: u32) -> Option<CellView<'_>> {
        let s = self.sheets.get(sheet)?;
        let cell = s.grid.cell(row, col)?;
        Some(self.view(&s.grid, cell))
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
                out.push((row.r, u32::from(cell.col), self.view(&s.grid, cell)));
            }
        }
        out
    }

    /// Edita uma célula. O formato da célula é mantido.
    pub fn set(&mut self, sheet: usize, row: u32, col: u32, input: Input) -> Result<(), Error> {
        if !(1..=MAX_ROW).contains(&row) || !(1..=MAX_COL).contains(&col) {
            return Err(Error::OutOfRange);
        }
        match &input {
            Input::Number(n) if !n.is_finite() => return Err(Error::OutOfRange),
            Input::Text(t) if t.chars().count() > MAX_TEXT_CHARS => return Err(Error::TooLong),
            Input::Formula(f) => {
                let body = f.strip_prefix('=').unwrap_or(f);
                if body.trim().is_empty() {
                    return Err(Error::EmptyFormula);
                }
                if body.chars().count() > MAX_FORMULA_CHARS {
                    return Err(Error::TooLong);
                }
            }
            _ => {}
        }
        let s = self.sheets.get_mut(sheet).ok_or(Error::NoSheet)?;
        let current = s.grid.cell(row, col).copied();
        if let Some(c) = current.filter(|c| c.kind() == Kind::Formula) {
            if let Some(FormulaKind::Shared { master: true, .. }) =
                s.grid.formulas.get(c.payload as usize).map(Formula::kind)
            {
                return Err(Error::SharedFormulaMaster { row, col });
            }
        }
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
                let body = f.strip_prefix('=').unwrap_or(f);
                let text = s.grid.formula_text.try_push(body).ok_or(Error::TooLarge)?;
                s.grid
                    .formulas
                    .push(Formula::new(text, FormulaKind::Normal));
                let idx = (s.grid.formulas.len() - 1) as u64;
                s.grid.put(row, Cell::new(c16, style, Kind::Formula, idx));
            }
            // Sem formato, a célula some do arquivo; o modelo acompanha.
            Input::Clear if style == 0 => s.grid.remove(row, col),
            Input::Clear => s.grid.put(row, Cell::new(c16, style, Kind::Empty, 0)),
        }
        s.edits.insert((row, col), Edit { input, style });
        Ok(())
    }

    /// Bytes do arquivo gravado. Sem edições, devolve o original intacto.
    /// Depois de gravar, o resultado passa a ser a base das próximas edições.
    pub fn save(&mut self) -> Result<Vec<u8>, Error> {
        if !self.is_modified() {
            return Ok(self.bytes.clone());
        }
        let out = self.write()?;
        // Confere o próprio resultado antes de aceitá-lo como base.
        Package::open(&out, self.limit.saturating_mul(2))?;
        self.bytes = out.clone();
        for s in &mut self.sheets {
            s.edits.clear();
        }
        Ok(out)
    }

    fn write(&self) -> Result<Vec<u8>, Error> {
        let mut pkg = Package::open(&self.bytes, self.limit)?;
        let mut changed: HashMap<String, Vec<u8>> = HashMap::new();
        for s in self.sheets.iter().filter(|s| !s.edits.is_empty()) {
            changed.insert(s.part.clone(), splice_sheet(&pkg.read(&s.part)?, &s.edits)?);
        }
        // Os valores guardados de outras fórmulas podem ter ficado velhos:
        // o Excel recalcula ao abrir. A cadeia de cálculo é refeita por ele.
        changed.insert(
            self.workbook_part.clone(),
            full_calc_on_load(&pkg.read(&self.workbook_part)?)?,
        );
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
            if drop_part.as_deref() == Some(name.as_str()) {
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
        Ok(out.finish().map_err(corrupt)?.into_inner())
    }
}
