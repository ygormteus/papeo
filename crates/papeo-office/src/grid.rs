//! Células de uma aba em memória compacta (spec 35 R19: ≤ 40 MB para
//! 1 milhão de células). Uma célula ocupa 16 bytes; fórmula e valor guardado
//! ficam numa tabela à parte; textos numa arena só.

use std::collections::{BTreeMap, HashMap};

/// Textos concatenados num buffer único, indexados por (início, tamanho).
#[derive(Default)]
pub(crate) struct Arena {
    buf: String,
    spans: Vec<(u32, u32)>,
    /// Textos de áreas derramadas (spec 45): recalcular devolve o mesmo
    /// índice em vez de crescer a arena a cada edição.
    interned: HashMap<Box<str>, u32>,
}

impl Arena {
    pub fn push(&mut self, s: &str) -> u32 {
        let start = self.buf.len() as u32;
        self.buf.push_str(s);
        self.spans.push((start, s.len() as u32));
        (self.spans.len() - 1) as u32
    }

    /// Como `push`, mas recusa passar do que um índice de 32 bits alcança.
    pub fn try_push(&mut self, s: &str) -> Option<u32> {
        let fits = self
            .buf
            .len()
            .checked_add(s.len())
            .is_some_and(|n| n <= u32::MAX as usize)
            && self.spans.len() < u32::MAX as usize;
        fits.then(|| self.push(s))
    }

    /// Como `try_push`, mas o mesmo texto devolve sempre o mesmo índice.
    pub fn try_intern(&mut self, s: &str) -> Option<u32> {
        if let Some(&i) = self.interned.get(s) {
            return Some(i);
        }
        let i = self.try_push(s)?;
        self.interned.insert(s.into(), i);
        Some(i)
    }

    pub fn get(&self, i: u32) -> &str {
        match self.spans.get(i as usize) {
            Some(&(s, n)) => self.buf.get(s as usize..(s + n) as usize).unwrap_or(""),
            None => "",
        }
    }

    pub fn shrink(&mut self) {
        self.buf.shrink_to_fit();
        self.spans.shrink_to_fit();
    }

    pub fn heap_bytes(&self) -> usize {
        self.buf.capacity()
            + self.spans.capacity() * std::mem::size_of::<(u32, u32)>()
            + self.interned.keys().map(|k| k.len() + 24).sum::<usize>()
    }
}

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Empty = 0,
    Number = 1,
    /// Índice nos textos compartilhados do pacote.
    Shared = 2,
    /// Índice nos textos da aba (texto inline, resultado de fórmula).
    Text = 3,
    Bool = 4,
    /// Índice nos textos da aba (`#N/A`, `#DIV/0!`…).
    Error = 5,
    /// `payload` é o índice em `Grid::formulas`.
    Formula = 6,
}

impl Kind {
    fn from_u8(v: u8) -> Kind {
        match v {
            1 => Kind::Number,
            2 => Kind::Shared,
            3 => Kind::Text,
            4 => Kind::Bool,
            5 => Kind::Error,
            6 => Kind::Formula,
            _ => Kind::Empty,
        }
    }
}

/// 16 bytes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cell {
    pub payload: u64,
    pub style: u32,
    pub col: u16,
    kind: u8,
}

impl Cell {
    pub fn new(col: u16, style: u32, kind: Kind, payload: u64) -> Cell {
        Cell {
            payload,
            style,
            col,
            kind: kind as u8,
        }
    }

    pub fn kind(&self) -> Kind {
        Kind::from_u8(self.kind)
    }
}

/// Tipo de fórmula como o Excel grava.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormulaKind {
    Normal,
    /// Fórmula compartilhada (`t="shared"`). Na mestre o texto vem escrito;
    /// nas outras o texto é vazio e vale o da mestre, deslocado.
    Shared {
        si: u32,
        master: bool,
    },
    /// Fórmula de matriz (`t="array"`), só na célula do canto.
    Array,
    /// Fórmula de matriz dinâmica do Excel 365 (`t="array"` com `cm` ligado
    /// ao metadado `XLDAPR`; spec 45, R14): calculada e derramada pelo
    /// Papeo como uma fórmula comum.
    Dynamic,
}

/// Fórmula com o valor que o arquivo guardou para ela. 24 bytes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Formula {
    pub value: u64,
    pub text: u32,
    pub si: u32,
    value_kind: u8,
    fkind: u8,
}

const F_NORMAL: u8 = 0;
const F_SHARED: u8 = 1;
const F_SHARED_MASTER: u8 = 2;
const F_ARRAY: u8 = 3;
const F_DYNAMIC: u8 = 4;

impl Formula {
    pub fn new(text: u32, kind: FormulaKind) -> Formula {
        let (fkind, si) = match kind {
            FormulaKind::Normal => (F_NORMAL, 0),
            FormulaKind::Shared { si, master: false } => (F_SHARED, si),
            FormulaKind::Shared { si, master: true } => (F_SHARED_MASTER, si),
            FormulaKind::Array => (F_ARRAY, 0),
            FormulaKind::Dynamic => (F_DYNAMIC, 0),
        };
        Formula {
            value: 0,
            text,
            si,
            value_kind: Kind::Empty as u8,
            fkind,
        }
    }

    pub fn kind(&self) -> FormulaKind {
        match self.fkind {
            F_SHARED => FormulaKind::Shared {
                si: self.si,
                master: false,
            },
            F_SHARED_MASTER => FormulaKind::Shared {
                si: self.si,
                master: true,
            },
            F_ARRAY => FormulaKind::Array,
            F_DYNAMIC => FormulaKind::Dynamic,
            _ => FormulaKind::Normal,
        }
    }

    /// Troca o tipo mantendo texto e valor (matriz do arquivo reconhecida
    /// como dinâmica).
    pub fn set_kind(&mut self, kind: FormulaKind) {
        let f = Formula::new(self.text, kind);
        self.fkind = f.fkind;
        self.si = f.si;
    }

    pub fn value_kind(&self) -> Kind {
        Kind::from_u8(self.value_kind)
    }

    pub fn set_value(&mut self, kind: Kind, payload: u64) {
        self.value_kind = kind as u8;
        self.value = payload;
    }
}

/// Valor de uma célula para leitura.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CellValue<'a> {
    Empty,
    Number(f64),
    Text(&'a str),
    Bool(bool),
    Error(&'a str),
}

pub(crate) struct Row {
    pub r: u32,
    pub cells: Vec<Cell>,
}

#[derive(Default)]
pub(crate) struct Grid {
    pub rows: Vec<Row>,
    pub formulas: Vec<Formula>,
    pub formula_text: Arena,
    pub texts: Arena,
    /// Áreas derramadas (spec 45): origem (linha, coluna) → canto inferior
    /// direito. As células da área, fora a origem, guardam só o valor.
    pub spills: BTreeMap<(u32, u32), (u32, u32)>,
}

impl Grid {
    /// Origem da área derramada que contém a célula (a própria origem
    /// também conta).
    pub fn spill_owner(&self, row: u32, col: u32) -> Option<(u32, u32)> {
        if self.spills.is_empty() {
            return None;
        }
        self.spills
            .range(..=(row, u32::MAX))
            .find(|(&(r1, c1), &(r2, c2))| r1 <= row && row <= r2 && c1 <= col && col <= c2)
            .map(|(&o, _)| o)
    }

    pub fn cell(&self, row: u32, col: u32) -> Option<&Cell> {
        let i = self.rows.binary_search_by_key(&row, |r| r.r).ok()?;
        let cells = &self.rows[i].cells;
        let col = u16::try_from(col).ok()?;
        let j = cells.binary_search_by_key(&col, |c| c.col).ok()?;
        Some(&cells[j])
    }

    /// Põe (ou troca) a célula, mantendo linhas e colunas em ordem.
    pub fn put(&mut self, row: u32, cell: Cell) {
        let i = match self.rows.binary_search_by_key(&row, |r| r.r) {
            Ok(i) => i,
            Err(i) => {
                self.rows.insert(
                    i,
                    Row {
                        r: row,
                        cells: Vec::new(),
                    },
                );
                i
            }
        };
        let cells = &mut self.rows[i].cells;
        match cells.binary_search_by_key(&cell.col, |c| c.col) {
            Ok(j) => cells[j] = cell,
            Err(j) => cells.insert(j, cell),
        }
    }

    /// Tira a célula; a linha que fica vazia sai também.
    pub fn remove(&mut self, row: u32, col: u32) {
        let Ok(i) = self.rows.binary_search_by_key(&row, |r| r.r) else {
            return;
        };
        let Ok(col) = u16::try_from(col) else { return };
        if let Ok(j) = self.rows[i].cells.binary_search_by_key(&col, |c| c.col) {
            self.rows[i].cells.remove(j);
            if self.rows[i].cells.is_empty() {
                self.rows.remove(i);
            }
        }
    }

    /// Ordena e libera a folga dos vetores depois da leitura.
    pub fn finish(&mut self) {
        let sorted = self.rows.windows(2).all(|w| w[0].r < w[1].r);
        if !sorted {
            self.rows.sort_by_key(|r| r.r);
            self.rows.dedup_by(|b, a| {
                if a.r == b.r {
                    a.cells.append(&mut b.cells);
                    true
                } else {
                    false
                }
            });
        }
        for r in &mut self.rows {
            if !r.cells.windows(2).all(|w| w[0].col < w[1].col) {
                r.cells.sort_by_key(|c| c.col);
                // Coluna repetida: vale a última, como no Excel.
                r.cells.reverse();
                r.cells.dedup_by_key(|c| c.col);
                r.cells.reverse();
            }
            r.cells.shrink_to_fit();
        }
        self.rows.retain(|r| !r.cells.is_empty());
        self.rows.shrink_to_fit();
        self.formulas.shrink_to_fit();
        self.formula_text.shrink();
        self.texts.shrink();
    }

    /// Maior linha e maior coluna com célula (0 sem células).
    pub fn extent(&self) -> (u32, u32) {
        let r = self.rows.last().map_or(0, |r| r.r);
        let c = self
            .rows
            .iter()
            .filter_map(|r| r.cells.last())
            .map(|c| u32::from(c.col))
            .max()
            .unwrap_or(0);
        (r, c)
    }

    /// Insere `n` linhas antes de `at`, ou exclui `n` a partir de `at`.
    /// (Quem chama garante que nada passa do limite.)
    pub fn shift_rows(&mut self, at: u32, n: u32, delete: bool) {
        if delete {
            let end = at.saturating_add(n);
            self.rows.retain(|r| r.r < at || r.r >= end);
            for r in &mut self.rows {
                if r.r >= end {
                    r.r -= n;
                }
            }
        } else {
            for r in &mut self.rows {
                if r.r >= at {
                    r.r += n;
                }
            }
        }
    }

    /// Como [`Grid::shift_rows`], para colunas.
    pub fn shift_cols(&mut self, at: u32, n: u32, delete: bool) {
        let (at, n) = (at as u16, n.min(u32::from(u16::MAX)) as u16);
        for r in &mut self.rows {
            if delete {
                let end = at.saturating_add(n);
                r.cells.retain(|c| c.col < at || c.col >= end);
                for c in &mut r.cells {
                    if c.col >= end {
                        c.col -= n;
                    }
                }
            } else {
                for c in &mut r.cells {
                    if c.col >= at {
                        c.col += n;
                    }
                }
            }
        }
        self.rows.retain(|r| !r.cells.is_empty());
    }

    pub fn heap_bytes(&self) -> usize {
        let rows = self.rows.capacity() * std::mem::size_of::<Row>();
        let cells: usize = self
            .rows
            .iter()
            .map(|r| r.cells.capacity() * std::mem::size_of::<Cell>())
            .sum();
        rows + cells
            + self.formulas.capacity() * std::mem::size_of::<Formula>()
            + self.formula_text.heap_bytes()
            + self.texts.heap_bytes()
    }

    pub fn cell_count(&self) -> usize {
        self.rows.iter().map(|r| r.cells.len()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(std::mem::size_of::<Cell>(), 16);
        assert_eq!(std::mem::size_of::<Formula>(), 24);
    }

    #[test]
    fn put_keeps_order_and_replaces() {
        let mut g = Grid::default();
        g.put(5, Cell::new(3, 0, Kind::Number, 1));
        g.put(2, Cell::new(9, 0, Kind::Number, 2));
        g.put(5, Cell::new(1, 0, Kind::Number, 3));
        g.put(5, Cell::new(3, 7, Kind::Number, 4));
        assert_eq!(g.rows.iter().map(|r| r.r).collect::<Vec<_>>(), [2, 5]);
        assert_eq!(
            g.rows[1].cells.iter().map(|c| c.col).collect::<Vec<_>>(),
            [1, 3]
        );
        assert_eq!(g.cell(5, 3).map(|c| (c.style, c.payload)), Some((7, 4)));
        assert!(g.cell(5, 2).is_none());
    }

    #[test]
    fn finish_sorts_and_merges_out_of_order_input() {
        let mut g = Grid::default();
        g.rows.push(Row {
            r: 4,
            cells: vec![
                Cell::new(2, 0, Kind::Number, 1),
                Cell::new(1, 0, Kind::Number, 2),
            ],
        });
        g.rows.push(Row {
            r: 1,
            cells: vec![Cell::new(1, 0, Kind::Number, 3)],
        });
        g.rows.push(Row {
            r: 4,
            cells: vec![Cell::new(2, 0, Kind::Number, 9)],
        });
        g.rows.push(Row {
            r: 7,
            cells: vec![],
        });
        g.finish();
        assert_eq!(g.rows.iter().map(|r| r.r).collect::<Vec<_>>(), [1, 4]);
        assert_eq!(g.cell(4, 2).map(|c| c.payload), Some(9));
        assert_eq!(g.cell(4, 1).map(|c| c.payload), Some(2));
    }
}
