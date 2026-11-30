//! Árvore de uma fórmula.

use super::ErrorKind;
use crate::xml::{MAX_COL, MAX_ROW};

/// Coordenada de uma referência, com as marcas `$`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Coord {
    pub row: u32,
    pub col: u32,
    pub row_abs: bool,
    pub col_abs: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AreaKind {
    /// `A1:B2`
    Cells,
    /// `A:C` (linhas 1..fim)
    Cols,
    /// `1:3` (colunas 1..fim)
    Rows,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reference {
    Cell(Coord),
    Area(Coord, Coord, AreaKind),
}

impl Reference {
    /// Canto superior esquerdo e inferior direito, já normalizados.
    pub fn bounds(&self) -> ((u32, u32), (u32, u32)) {
        match *self {
            Reference::Cell(c) => ((c.row, c.col), (c.row, c.col)),
            Reference::Area(a, b, kind) => {
                let (r1, r2) = match kind {
                    AreaKind::Cols => (1, MAX_ROW),
                    _ => (a.row.min(b.row), a.row.max(b.row)),
                };
                let (c1, c2) = match kind {
                    AreaKind::Rows => (1, MAX_COL),
                    _ => (a.col.min(b.col), a.col.max(b.col)),
                };
                ((r1, c1), (r2, c2))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Plus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Concat,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl BinOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Pow => "^",
            BinOp::Concat => "&",
            BinOp::Eq => "=",
            BinOp::Ne => "<>",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
        }
    }

    pub fn precedence(self) -> u8 {
        match self {
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 1,
            BinOp::Concat => 2,
            BinOp::Add | BinOp::Sub => 3,
            BinOp::Mul | BinOp::Div => 4,
            BinOp::Pow => 5,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Number(f64),
    Text(String),
    Bool(bool),
    Error(ErrorKind),
    /// Referência, com a aba quando escrita (`Plan1!A1`).
    Ref {
        sheet: Option<String>,
        r: Reference,
    },
    /// Nome definido.
    Name(String),
    /// Função; `name` em inglês e maiúsculo, sem `_xlfn.` quando conhecida.
    Call {
        name: String,
        args: Vec<Expr>,
    },
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Percent(Box<Expr>),
    /// Parênteses escritos (mantidos para reescrever igual).
    Paren(Box<Expr>),
    Array(Vec<Vec<Expr>>),
    /// Argumento omitido (`SE(A1;;2)`).
    Missing,
}

impl Expr {
    /// Visita todas as referências (para o grafo de dependências).
    pub fn for_each_ref(&self, f: &mut dyn FnMut(Option<&str>, &Reference)) {
        match self {
            Expr::Ref { sheet, r } => f(sheet.as_deref(), r),
            Expr::Call { args, .. } => args.iter().for_each(|a| a.for_each_ref(f)),
            Expr::Unary(_, e) | Expr::Percent(e) | Expr::Paren(e) => e.for_each_ref(f),
            Expr::Binary(_, a, b) => {
                a.for_each_ref(f);
                b.for_each_ref(f);
            }
            Expr::Array(rows) => rows.iter().flatten().for_each(|e| e.for_each_ref(f)),
            _ => {}
        }
    }

    /// Visita as funções chamadas.
    pub fn for_each_call(&self, f: &mut dyn FnMut(&str)) {
        match self {
            Expr::Call { name, args } => {
                f(name);
                args.iter().for_each(|a| a.for_each_call(f));
            }
            Expr::Unary(_, e) | Expr::Percent(e) | Expr::Paren(e) => e.for_each_call(f),
            Expr::Binary(_, a, b) => {
                a.for_each_call(f);
                b.for_each_call(f);
            }
            Expr::Array(rows) => rows.iter().flatten().for_each(|e| e.for_each_call(f)),
            _ => {}
        }
    }

    /// Copia a fórmula deslocada (fórmula compartilhada, colar). Referências
    /// relativas que saem da planilha viram `#REF!`.
    pub fn offset(&self, drow: i64, dcol: i64) -> Expr {
        let shift = |c: Coord| -> Option<Coord> {
            let row = if c.row_abs {
                i64::from(c.row)
            } else {
                i64::from(c.row) + drow
            };
            let col = if c.col_abs {
                i64::from(c.col)
            } else {
                i64::from(c.col) + dcol
            };
            ((1..=i64::from(MAX_ROW)).contains(&row) && (1..=i64::from(MAX_COL)).contains(&col))
                .then_some(Coord {
                    row: row as u32,
                    col: col as u32,
                    ..c
                })
        };
        match self {
            Expr::Ref { sheet, r } => {
                let moved = match *r {
                    Reference::Cell(c) => shift(c).map(Reference::Cell),
                    Reference::Area(a, b, kind) => {
                        // Linhas inteiras não mudam de coluna; colunas inteiras, de linha.
                        let fix = |c: Coord| match kind {
                            AreaKind::Cols => shift(Coord {
                                row: 1,
                                row_abs: true,
                                ..c
                            })
                            .map(|n| Coord {
                                row: c.row,
                                row_abs: c.row_abs,
                                ..n
                            }),
                            AreaKind::Rows => shift(Coord {
                                col: 1,
                                col_abs: true,
                                ..c
                            })
                            .map(|n| Coord {
                                col: c.col,
                                col_abs: c.col_abs,
                                ..n
                            }),
                            AreaKind::Cells => shift(c),
                        };
                        match (fix(a), fix(b)) {
                            (Some(a), Some(b)) => Some(Reference::Area(a, b, kind)),
                            _ => None,
                        }
                    }
                };
                match moved {
                    Some(r) => Expr::Ref {
                        sheet: sheet.clone(),
                        r,
                    },
                    None => Expr::Error(ErrorKind::Ref),
                }
            }
            Expr::Call { name, args } => Expr::Call {
                name: name.clone(),
                args: args.iter().map(|a| a.offset(drow, dcol)).collect(),
            },
            Expr::Unary(op, e) => Expr::Unary(*op, Box::new(e.offset(drow, dcol))),
            Expr::Percent(e) => Expr::Percent(Box::new(e.offset(drow, dcol))),
            Expr::Paren(e) => Expr::Paren(Box::new(e.offset(drow, dcol))),
            Expr::Binary(op, a, b) => Expr::Binary(
                *op,
                Box::new(a.offset(drow, dcol)),
                Box::new(b.offset(drow, dcol)),
            ),
            Expr::Array(rows) => Expr::Array(
                rows.iter()
                    .map(|r| r.iter().map(|e| e.offset(drow, dcol)).collect())
                    .collect(),
            ),
            other => other.clone(),
        }
    }
}
