//! Abas (spec 35 R5): criar, renomear, reordenar e excluir.

use std::collections::BTreeMap;

use super::layout::Step;
use super::{Sheet, Workbook};
use crate::error::{Blocked, Error};
use crate::formula::adjust::Op;
use crate::grid::Grid;
use crate::package::Package;
use crate::sheet_layout::SheetLayout;
use crate::structure::SheetListEdit;

/// Nome de aba aceito pelo Excel: 1 a 31 caracteres, sem `[]:*?/\`, sem
/// apóstrofo nas pontas, diferente das outras (sem caixa) e de "History".
fn check_name(name: &str, others: impl Iterator<Item = String>) -> Result<(), Error> {
    let n = name.chars().count();
    let bad = n == 0
        || n > 31
        || name.contains(['[', ']', ':', '*', '?', '/', '\\'])
        || name.starts_with('\'')
        || name.ends_with('\'')
        || name.chars().any(char::is_control)
        || name.eq_ignore_ascii_case("history");
    if bad {
        return Err(Error::BadSheetName);
    }
    let low = name.to_lowercase();
    if others.into_iter().any(|o| o.to_lowercase() == low) {
        return Err(Error::SheetNameTaken);
    }
    Ok(())
}

impl Workbook {
    /// Cria uma aba vazia no fim; devolve o índice.
    pub fn add_sheet(&mut self, name: &str) -> Result<usize, Error> {
        check_name(name, self.sheets.iter().map(|s| s.name.clone()))?;
        self.load_extras()?;
        let pkg = Package::open(&self.bytes, self.limit)?;
        let existing = pkg.names();
        drop(pkg);
        let dir = {
            let wb = &self.workbook_part;
            let d = crate::package::dir_of(wb);
            if d.is_empty() {
                "worksheets".to_string()
            } else {
                format!("{d}/worksheets")
            }
        };
        let used =
            |p: &str| existing.iter().any(|e| e == p) || self.sheets.iter().any(|s| s.part == p);
        let part = (1..)
            .map(|i| format!("{dir}/sheet{i}.xml"))
            .find(|p| !used(p))
            .expect("sempre há um nome livre");
        let rels_xml = {
            let mut pkg = Package::open(&self.bytes, self.limit)?;
            pkg.read(&crate::package::rels_name(&self.workbook_part))?
        };
        let rels_text = String::from_utf8_lossy(&rels_xml).into_owned();
        let pending = |id: &str| {
            self.ops.iter().any(
                |s| matches!(s, Step::Sheets(SheetListEdit::Add { rel_id, .. }, _) if rel_id == id),
            )
        };
        let rel_id = (1..)
            .map(|i| format!("rIdPapeo{i}"))
            .find(|id| !pending(id) && !rels_text.contains(&format!("\"{id}\"")))
            .expect("sempre há um id livre");
        self.sheets.push(Sheet {
            name: name.to_string(),
            part: part.clone(),
            grid: Grid::default(),
            layout: SheetLayout::default(),
            edits: BTreeMap::new(),
        });
        if let Some(x) = self.extras.as_mut() {
            x.arrays.push(Vec::new());
            x.tables.push(Vec::new());
            x.pivot.push(false);
            x.threaded.push(false);
            x.ext.push(false);
            x.totals.push(Vec::new());
            x.other.push(false);
        }
        self.ops.push(Step::Sheets(
            SheetListEdit::Add {
                name: name.to_string(),
                rel_id,
            },
            part,
        ));
        self.calc = None;
        self.prepare_calc();
        Ok(self.sheets.len() - 1)
    }

    /// Renomeia a aba; fórmulas, nomes e gráficos acompanham.
    pub fn rename_sheet(&mut self, sheet: usize, name: &str) -> Result<(), Error> {
        let from = self.sheets.get(sheet).ok_or(Error::NoSheet)?.name.clone();
        if from == name {
            return Ok(());
        }
        // Avisos com o nome de antes (tabela dinâmica alimentada pela aba).
        self.load_extras()?;
        check_name(
            name,
            self.sheets
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != sheet)
                .map(|(_, s)| s.name.clone()),
        )?;
        let op = Op::Rename {
            from: from.clone(),
            to: name.to_string(),
        };
        let before = self.snapshot();
        let rewrites = self.formulas_to_rewrite(&op, sheet, None);
        for w in rewrites {
            self.apply_rewrite(w.sheet, w.row, w.col, w.text, w.array)?;
        }
        self.adjust_names(&op);
        self.sheets[sheet].name = name.to_string();
        self.ops.push(Step::Struct(op, before));
        self.ops.push(Step::Sheets(
            SheetListEdit::Rename {
                from,
                to: name.to_string(),
            },
            self.sheets[sheet].part.clone(),
        ));
        self.calc = None;
        self.recalc_all();
        Ok(())
    }

    /// Põe a aba `from` na posição `to` (entre as abas de planilha).
    pub fn move_sheet(&mut self, from: usize, to: usize) -> Result<(), Error> {
        let n = self.sheets.len();
        if from >= n || to >= n {
            return Err(Error::NoSheet);
        }
        if from == to {
            return Ok(());
        }
        let name = self.sheets[from].name.clone();
        let part = self.sheets[from].part.clone();
        let s = self.sheets.remove(from);
        self.sheets.insert(to, s);
        let before = self.sheets.get(to + 1).map(|s| s.name.clone());
        // Índices em memória: nomes locais e matrizes/tabelas.
        let map = |i: usize| -> usize {
            if i == from {
                to
            } else if from < to && i > from && i <= to {
                i - 1
            } else if to < from && i >= to && i < from {
                i + 1
            } else {
                i
            }
        };
        for d in &mut self.names {
            d.local_sheet = d.local_sheet.map(map);
        }
        if let Some(x) = self.extras.as_mut() {
            fn mv<T>(v: &mut Vec<T>, from: usize, to: usize) {
                let e = v.remove(from);
                v.insert(to, e);
            }
            mv(&mut x.arrays, from, to);
            mv(&mut x.tables, from, to);
            mv(&mut x.pivot, from, to);
            mv(&mut x.threaded, from, to);
            mv(&mut x.ext, from, to);
            mv(&mut x.totals, from, to);
            mv(&mut x.other, from, to);
        }
        self.ops
            .push(Step::Sheets(SheetListEdit::Move { name, before }, part));
        self.calc = None;
        self.prepare_calc();
        Ok(())
    }

    /// Exclui a aba; referências a ela viram `#REF!`. Recusa a última aba.
    pub fn delete_sheet(&mut self, sheet: usize) -> Result<(), Error> {
        let s = self.sheets.get(sheet).ok_or(Error::NoSheet)?;
        let name = s.name.clone();
        let part = s.part.clone();
        if self.sheets.len() == 1 {
            return Err(Error::Blocked(Blocked::LastSheet));
        }
        self.load_extras()?;
        let op = Op::DeleteSheet {
            sheet: name.clone(),
        };
        let before = self.snapshot();
        let rewrites = self.formulas_to_rewrite(&op, sheet, None);
        for w in rewrites.into_iter().filter(|w| w.sheet != sheet) {
            self.apply_rewrite(w.sheet, w.row, w.col, w.text, w.array)?;
        }
        self.adjust_names(&op);
        self.sheets.remove(sheet);
        self.names.retain(|d| d.local_sheet != Some(sheet));
        for d in &mut self.names {
            d.local_sheet = d.local_sheet.map(|i| if i > sheet { i - 1 } else { i });
        }
        if let Some(x) = self.extras.as_mut() {
            x.arrays.remove(sheet);
            x.tables.remove(sheet);
            x.pivot.remove(sheet);
            x.threaded.remove(sheet);
            x.ext.remove(sheet);
            x.totals.remove(sheet);
            x.other.remove(sheet);
        }
        // A parte some na gravação: as transformações seguintes não a tocam.
        let before: Vec<(String, String)> =
            before.into_iter().filter(|(p, _)| *p != part).collect();
        self.ops.push(Step::Struct(op, before));
        self.ops
            .push(Step::Sheets(SheetListEdit::Remove { name }, part));
        self.calc = None;
        self.recalc_all();
        Ok(())
    }
}
