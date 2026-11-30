//! Ajuste de referências a inserções e exclusões (spec 35, R10): como o
//! Excel, o que está depois do ponto desloca, o intervalo que o atravessa
//! cresce ou encolhe e o alvo todo excluído vira `#REF!`.
//!
//! Simplificações conhecidas (diferem do Excel só em detalhes):
//! - uma referência com aba que vira `#REF!` perde a aba (o Excel escreveria
//!   `Plan1!#REF!`);
//! - inserção que empurra a ponta final de um intervalo além da última
//!   linha/coluna fixa a ponta no limite; célula ou intervalo todo além do
//!   limite vira `#REF!`;
//! - `A1:A1` resultante de um encolhimento continua `A1:A1` dentro de
//!   fórmulas; em regiões (`adjust_area`) vira `A1`.

use super::ast::{AreaKind, Coord, Expr, Reference};
use super::{parse, to_file, ErrorKind, Locale};
use crate::xml::{col_name, MAX_COL, MAX_ROW};

/// Eixo da operação.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Rows,
    Cols,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Insere `n` linhas/colunas antes de `at` (1-based) na aba `sheet`.
    Insert {
        sheet: String,
        axis: Axis,
        at: u32,
        n: u32,
    },
    /// Exclui `n` linhas/colunas a partir de `at` (inclusive) na aba `sheet`.
    Delete {
        sheet: String,
        axis: Axis,
        at: u32,
        n: u32,
    },
    /// Renomeia a aba (comparação sem caixa, como o Excel).
    Rename { from: String, to: String },
    /// Exclui a aba: referências a ela viram `#REF!`.
    DeleteSheet { sheet: String },
}

/// Inserção ou exclusão num eixo, já sem a aba.
#[derive(Clone, Copy)]
struct Shift {
    insert: bool,
    at: u64,
    n: u64,
    max: u64,
}

impl Shift {
    /// `None` se a operação não mexe nesse eixo (ou é nula).
    fn of(op: &Op, axis: Axis) -> Option<Shift> {
        let (insert, ax, at, n) = match op {
            Op::Insert { axis, at, n, .. } => (true, *axis, *at, *n),
            Op::Delete { axis, at, n, .. } => (false, *axis, *at, *n),
            _ => return None,
        };
        (ax == axis && at >= 1 && n >= 1).then_some(Shift {
            insert,
            at: u64::from(at),
            n: u64::from(n),
            max: u64::from(match axis {
                Axis::Rows => MAX_ROW,
                Axis::Cols => MAX_COL,
            }),
        })
    }

    /// Última linha/coluna excluída.
    fn end(&self) -> u64 {
        self.at + self.n - 1
    }

    /// Posição isolada; `None` se excluída ou empurrada para fora.
    fn point(&self, p: u32) -> Option<u32> {
        let p = u64::from(p);
        let q = if self.insert {
            if p >= self.at {
                p + self.n
            } else {
                p
            }
        } else if p < self.at {
            p
        } else if p <= self.end() {
            return None;
        } else {
            p - self.n
        };
        (q <= self.max).then_some(q as u32)
    }

    /// Intervalo `lo..=hi` (já ordenado); `None` se some por inteiro.
    fn span(&self, lo: u32, hi: u32) -> Option<(u32, u32)> {
        let (lo, hi) = (u64::from(lo), u64::from(hi));
        if self.insert {
            let nlo = if lo >= self.at { lo + self.n } else { lo };
            let nhi = if hi >= self.at { hi + self.n } else { hi };
            if nlo > self.max {
                return None;
            }
            return Some((nlo as u32, nhi.min(self.max) as u32));
        }
        let end = self.end();
        if lo >= self.at && hi <= end {
            return None;
        }
        let nlo = if lo < self.at {
            lo
        } else if lo <= end {
            self.at
        } else {
            lo - self.n
        };
        let nhi = if hi < self.at {
            hi
        } else if hi <= end {
            self.at - 1
        } else {
            hi - self.n
        };
        Some((nlo as u32, nhi as u32))
    }
}

fn same_sheet(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// Posição de uma linha/coluna isolada (`r` de linha/célula; âncoras de
/// desenho em base 0 o chamador converte). `None`: excluída.
pub fn adjust_index(i: u32, axis: Axis, op: &Op) -> Option<u32> {
    match Shift::of(op, axis) {
        Some(s) => s.point(i),
        None => Some(i),
    }
}

/// Resultado do ajuste de uma referência.
enum Adj {
    Same,
    Changed(Reference),
    Gone,
}

fn adjust_ref(r: &Reference, rows: Option<Shift>, cols: Option<Shift>) -> Adj {
    if rows.is_none() && cols.is_none() {
        return Adj::Same;
    }
    let out = match *r {
        Reference::Cell(c) => {
            let row = match rows {
                Some(s) => s.point(c.row),
                None => Some(c.row),
            };
            let col = match cols {
                Some(s) => s.point(c.col),
                None => Some(c.col),
            };
            match (row, col) {
                (Some(row), Some(col)) => Reference::Cell(Coord { row, col, ..c }),
                _ => return Adj::Gone,
            }
        }
        Reference::Area(a, b, kind) => {
            // `A:C` não muda com linhas; `1:3` não muda com colunas.
            let rows = rows.filter(|_| kind != AreaKind::Cols);
            let cols = cols.filter(|_| kind != AreaKind::Rows);
            let (mut a, mut b) = (a, b);
            if let Some(s) = rows {
                let Some((lo, hi)) = s.span(a.row.min(b.row), a.row.max(b.row)) else {
                    return Adj::Gone;
                };
                // Mantém a ordem escrita (`B5:A1` continua invertido).
                if a.row <= b.row {
                    (a.row, b.row) = (lo, hi);
                } else {
                    (a.row, b.row) = (hi, lo);
                }
            }
            if let Some(s) = cols {
                let Some((lo, hi)) = s.span(a.col.min(b.col), a.col.max(b.col)) else {
                    return Adj::Gone;
                };
                if a.col <= b.col {
                    (a.col, b.col) = (lo, hi);
                } else {
                    (a.col, b.col) = (hi, lo);
                }
            }
            Reference::Area(a, b, kind)
        }
    };
    if out == *r {
        Adj::Same
    } else {
        Adj::Changed(out)
    }
}

/// Ajusta a árvore de uma fórmula que mora na aba `home` (referência sem
/// aba = aba `home`). `None` se nada mudou (o chamador mantém o texto
/// original byte a byte).
pub fn adjust(e: &Expr, home: &str, op: &Op) -> Option<Expr> {
    match op {
        Op::Insert { sheet, .. } | Op::Delete { sheet, .. } => {
            let rows = Shift::of(op, Axis::Rows);
            let cols = Shift::of(op, Axis::Cols);
            walk(e, &|sh, r| {
                if !same_sheet(sh.unwrap_or(home), sheet) {
                    return Adj::Same;
                }
                adjust_ref(r, rows, cols)
            })
        }
        Op::Rename { from, to } => rename(e, from, to),
        Op::DeleteSheet { sheet } => walk(e, &|sh, _| match sh {
            Some(s) if same_sheet(s, sheet) => Adj::Gone,
            _ => Adj::Same,
        }),
    }
}

/// Percorre a árvore devolvendo a cópia com as referências trocadas, ou
/// `None` se nenhuma mudou.
fn walk(e: &Expr, f: &dyn Fn(Option<&str>, &Reference) -> Adj) -> Option<Expr> {
    match e {
        Expr::Ref { sheet, r } => match f(sheet.as_deref(), r) {
            Adj::Same => None,
            Adj::Changed(r) => Some(Expr::Ref {
                sheet: sheet.clone(),
                r,
            }),
            Adj::Gone => Some(Expr::Error(ErrorKind::Ref)),
        },
        Expr::Call { name, args } => walk_all(args, f).map(|args| Expr::Call {
            name: name.clone(),
            args,
        }),
        Expr::Unary(op, x) => walk(x, f).map(|x| Expr::Unary(*op, Box::new(x))),
        Expr::Percent(x) => walk(x, f).map(|x| Expr::Percent(Box::new(x))),
        Expr::Paren(x) => walk(x, f).map(|x| Expr::Paren(Box::new(x))),
        Expr::Binary(op, a, b) => {
            let (na, nb) = (walk(a, f), walk(b, f));
            if na.is_none() && nb.is_none() {
                return None;
            }
            Some(Expr::Binary(
                *op,
                Box::new(na.unwrap_or_else(|| (**a).clone())),
                Box::new(nb.unwrap_or_else(|| (**b).clone())),
            ))
        }
        Expr::Array(rows) => {
            let mut changed = false;
            let out: Vec<Vec<Expr>> = rows
                .iter()
                .map(|row| {
                    walk_all(row, f).map_or_else(
                        || row.clone(),
                        |r| {
                            changed = true;
                            r
                        },
                    )
                })
                .collect();
            changed.then_some(Expr::Array(out))
        }
        _ => None,
    }
}

fn walk_all(items: &[Expr], f: &dyn Fn(Option<&str>, &Reference) -> Adj) -> Option<Vec<Expr>> {
    let mut changed = false;
    let out: Vec<Expr> = items
        .iter()
        .map(|x| {
            walk(x, f).map_or_else(
                || x.clone(),
                |n| {
                    changed = true;
                    n
                },
            )
        })
        .collect();
    changed.then_some(out)
}

/// Troca a aba das referências (só as que a escrevem; sem aba continuam sem).
fn rename(e: &Expr, from: &str, to: &str) -> Option<Expr> {
    match e {
        Expr::Ref { sheet: Some(s), r } if same_sheet(s, from) && s != to => Some(Expr::Ref {
            sheet: Some(to.to_string()),
            r: *r,
        }),
        Expr::Call { name, args } => rename_all(args, from, to).map(|args| Expr::Call {
            name: name.clone(),
            args,
        }),
        Expr::Unary(op, x) => rename(x, from, to).map(|x| Expr::Unary(*op, Box::new(x))),
        Expr::Percent(x) => rename(x, from, to).map(|x| Expr::Percent(Box::new(x))),
        Expr::Paren(x) => rename(x, from, to).map(|x| Expr::Paren(Box::new(x))),
        Expr::Binary(op, a, b) => {
            let (na, nb) = (rename(a, from, to), rename(b, from, to));
            if na.is_none() && nb.is_none() {
                return None;
            }
            Some(Expr::Binary(
                *op,
                Box::new(na.unwrap_or_else(|| (**a).clone())),
                Box::new(nb.unwrap_or_else(|| (**b).clone())),
            ))
        }
        Expr::Array(rows) => {
            let mut changed = false;
            let out: Vec<Vec<Expr>> = rows
                .iter()
                .map(|row| {
                    rename_all(row, from, to).map_or_else(
                        || row.clone(),
                        |r| {
                            changed = true;
                            r
                        },
                    )
                })
                .collect();
            changed.then_some(Expr::Array(out))
        }
        _ => None,
    }
}

fn rename_all(items: &[Expr], from: &str, to: &str) -> Option<Vec<Expr>> {
    let mut changed = false;
    let out: Vec<Expr> = items
        .iter()
        .map(|x| {
            rename(x, from, to).map_or_else(
                || x.clone(),
                |n| {
                    changed = true;
                    n
                },
            )
        })
        .collect();
    changed.then_some(out)
}

/// Ajusta o texto de fórmula na forma do arquivo (sem `=`). `Ok(None)`: não
/// muda; `Err(())`: o analisador não entende o texto (o chamador avisa, R11).
#[allow(clippy::result_unit_err)]
pub fn adjust_text(text: &str, home: &str, op: &Op) -> Result<Option<String>, ()> {
    let e = parse(text, Locale::En).map_err(|_| ())?;
    Ok(adjust(&e, home, op).map(|n| to_file(&n)))
}

/// Uma ponta de região escrita como texto.
enum Part {
    Cell(Coord),
    Col(u32, bool),
    Row(u32, bool),
}

fn parse_part(s: &str) -> Option<Part> {
    let (col_abs, s) = match s.strip_prefix('$') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let letters = s.bytes().take_while(u8::is_ascii_alphabetic).count();
    let (l, rest) = s.split_at(letters);
    let (row_abs, digits) = match rest.strip_prefix('$') {
        Some(r) => (true, r),
        None => (false, rest),
    };
    if l.is_empty() && col_abs {
        // `$1` (linha absoluta): o `$` que li era da linha.
        let row: u32 = rest.parse().ok().filter(|r| (1..=MAX_ROW).contains(r))?;
        return Some(Part::Row(row, true));
    }
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let col = if l.is_empty() {
        None
    } else {
        let (_, c) = crate::xml::parse_ref(&format!("{l}1"))?;
        Some(c)
    };
    match (col, digits.is_empty()) {
        (Some(c), true) if !row_abs => Some(Part::Col(c, col_abs)),
        (Some(c), false) => {
            let row: u32 = digits.parse().ok().filter(|r| (1..=MAX_ROW).contains(r))?;
            Some(Part::Cell(Coord {
                row,
                col: c,
                row_abs,
                col_abs,
            }))
        }
        (None, false) if !col_abs && !row_abs => {
            let row: u32 = digits.parse().ok().filter(|r| (1..=MAX_ROW).contains(r))?;
            Some(Part::Row(row, false))
        }
        _ => None,
    }
}

fn parse_area(area: &str) -> Option<Reference> {
    let part = |s: &str| parse_part(s.trim());
    match area.split_once(':') {
        None => match part(area)? {
            Part::Cell(c) => Some(Reference::Cell(c)),
            _ => None,
        },
        Some((x, y)) => Some(match (part(x)?, part(y)?) {
            (Part::Cell(a), Part::Cell(b)) => Reference::Area(a, b, AreaKind::Cells),
            (Part::Col(a, aa), Part::Col(b, ba)) => Reference::Area(
                Coord {
                    row: 1,
                    col: a,
                    row_abs: false,
                    col_abs: aa,
                },
                Coord {
                    row: MAX_ROW,
                    col: b,
                    row_abs: false,
                    col_abs: ba,
                },
                AreaKind::Cols,
            ),
            (Part::Row(a, aa), Part::Row(b, ba)) => Reference::Area(
                Coord {
                    row: a,
                    col: 1,
                    row_abs: aa,
                    col_abs: false,
                },
                Coord {
                    row: b,
                    col: MAX_COL,
                    row_abs: ba,
                    col_abs: false,
                },
                AreaKind::Rows,
            ),
            _ => return None,
        }),
    }
}

fn push_coord(c: &Coord, row: bool, col: bool, out: &mut String) {
    if col {
        if c.col_abs {
            out.push('$');
        }
        out.push_str(&col_name(c.col));
    }
    if row {
        if c.row_abs {
            out.push('$');
        }
        out.push_str(&c.row.to_string());
    }
}

fn print_area(r: &Reference, collapse: bool) -> String {
    let mut out = String::new();
    match r {
        Reference::Cell(c) => push_coord(c, true, true, &mut out),
        Reference::Area(a, b, kind) => {
            if collapse && *kind == AreaKind::Cells && (a.row, a.col) == (b.row, b.col) {
                push_coord(a, true, true, &mut out);
                return out;
            }
            let (row, col) = match kind {
                AreaKind::Cells => (true, true),
                AreaKind::Cols => (false, true),
                AreaKind::Rows => (true, false),
            };
            push_coord(a, row, col, &mut out);
            out.push(':');
            push_coord(b, row, col, &mut out);
        }
    }
    out
}

/// Ajusta um intervalo de região sem aba (`A1`, `A1:C3`, `A:A`, `1:3`) como
/// em `sqref`, `ref` de mescla, `autoFilter`, hyperlink, comentário. `None`:
/// a região foi toda excluída (o chamador a remove). Só para a aba da
/// operação (o chamador decide se a aba bate). `$` preservados. Texto que
/// não é uma região conhecida volta como veio; `A1:A3` encolhido a uma
/// célula vira `A1`.
pub fn adjust_area(area: &str, op: &Op) -> Option<String> {
    let rows = Shift::of(op, Axis::Rows);
    let cols = Shift::of(op, Axis::Cols);
    let Some(r) = parse_area(area) else {
        return Some(area.to_string());
    };
    match adjust_ref(&r, rows, cols) {
        Adj::Same => Some(area.to_string()),
        Adj::Changed(n) => Some(print_area(&n, true)),
        Adj::Gone => None,
    }
}

/// `sqref` com várias regiões separadas por espaço; regiões excluídas somem;
/// `None` se todas sumirem. Sem mudança, devolve o texto original.
pub fn adjust_sqref(sqref: &str, op: &Op) -> Option<String> {
    let parts: Vec<&str> = sqref.split_whitespace().collect();
    if parts.is_empty() {
        return Some(sqref.to_string());
    }
    let out: Vec<String> = parts.iter().filter_map(|p| adjust_area(p, op)).collect();
    if out.is_empty() {
        return None;
    }
    if out.len() == parts.len() && out.iter().zip(&parts).all(|(a, b)| a == b) {
        return Some(sqref.to_string());
    }
    Some(out.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ins(sheet: &str, axis: Axis, at: u32, n: u32) -> Op {
        Op::Insert {
            sheet: sheet.into(),
            axis,
            at,
            n,
        }
    }

    fn del(sheet: &str, axis: Axis, at: u32, n: u32) -> Op {
        Op::Delete {
            sheet: sheet.into(),
            axis,
            at,
            n,
        }
    }

    fn txt(text: &str, home: &str, op: &Op) -> Option<String> {
        adjust_text(text, home, op).expect("fórmula válida")
    }

    fn check(cases: &[(&str, &str, Op, Option<&str>)]) {
        for (text, home, op, want) in cases {
            assert_eq!(
                txt(text, home, op).as_deref(),
                *want,
                "{text} em {home} com {op:?}"
            );
        }
    }

    #[test]
    fn insere_linhas() {
        let r = Axis::Rows;
        check(&[
            ("SUM(A1:A10)", "P", ins("P", r, 5, 2), Some("SUM(A1:A12)")),
            ("SUM(A1:A10)", "P", ins("P", r, 1, 2), Some("SUM(A3:A12)")),
            ("SUM(A1:A10)", "P", ins("P", r, 10, 1), Some("SUM(A1:A11)")),
            ("SUM(A1:A10)", "P", ins("P", r, 11, 3), None),
            ("A5", "P", ins("P", r, 5, 1), Some("A6")),
            ("A5", "P", ins("P", r, 6, 1), None),
            ("$A$5+B$7", "P", ins("P", r, 1, 1), Some("$A$6+B$8")),
            ("A:A", "P", ins("P", r, 2, 3), None),
            ("1:3", "P", ins("P", r, 2, 1), Some("1:4")),
            ("SUM(2:3)", "P", ins("P", r, 1, 2), Some("SUM(4:5)")),
        ]);
    }

    #[test]
    fn insere_colunas() {
        let c = Axis::Cols;
        check(&[
            (
                "$B$2*Plan2!B2",
                "Plan1",
                ins("Plan1", c, 1, 1),
                Some("$C$2*Plan2!B2"),
            ),
            ("A:C", "P", ins("P", c, 2, 1), Some("A:D")),
            ("1:3", "P", ins("P", c, 1, 5), None),
            ("A1:C3", "P", ins("P", c, 4, 1), None),
            ("A1:C3", "P", ins("P", c, 3, 2), Some("A1:E3")),
        ]);
    }

    #[test]
    fn exclui_linhas() {
        let r = Axis::Rows;
        check(&[
            ("SUM(A1:A10)", "P", del("P", r, 3, 2), Some("SUM(A1:A8)")),
            ("SUM(A1:A10)", "P", del("P", r, 1, 10), Some("SUM(#REF!)")),
            ("SUM(A1:A10)", "P", del("P", r, 1, 3), Some("SUM(A1:A7)")),
            ("SUM(A1:A10)", "P", del("P", r, 8, 5), Some("SUM(A1:A7)")),
            ("SUM(A3:A5)", "P", del("P", r, 1, 1), Some("SUM(A2:A4)")),
            ("SUM(A3:A5)", "P", del("P", r, 4, 9), Some("SUM(A3:A3)")),
            ("A5", "P", del("P", r, 5, 1), Some("#REF!")),
            ("A5", "P", del("P", r, 6, 1), None),
            ("A5+1", "P", del("P", r, 1, 1), Some("A4+1")),
            ("A:A", "P", del("P", r, 1, 2), None),
            ("1:3", "P", del("P", r, 2, 1), Some("1:2")),
            ("2:3", "P", del("P", r, 1, 9), Some("#REF!")),
        ]);
    }

    #[test]
    fn exclui_colunas() {
        let c = Axis::Cols;
        check(&[
            ("A1:D1", "P", del("P", c, 2, 2), Some("A1:B1")),
            ("C3", "P", del("P", c, 2, 1), Some("B3")),
            ("B3", "P", del("P", c, 2, 1), Some("#REF!")),
            ("B:D", "P", del("P", c, 1, 1), Some("A:C")),
            ("1:3", "P", del("P", c, 1, 1), None),
        ]);
    }

    #[test]
    fn referencia_sem_aba_depende_da_aba_da_formula() {
        let op = ins("Plan1", Axis::Rows, 1, 1);
        check(&[
            ("A1", "Plan1", op.clone(), Some("A2")),
            ("A1", "Plan2", op.clone(), None),
            ("Plan1!A1", "Plan2", op.clone(), Some("Plan1!A2")),
            ("plan1!A1", "Plan2", op.clone(), Some("plan1!A2")),
            ("Plan2!A1", "Plan1", op.clone(), None),
            ("Plan1!A1+A1", "Plan2", op.clone(), Some("Plan1!A2+A1")),
        ]);
    }

    #[test]
    fn aba_com_aspas() {
        let op = ins("Minha aba", Axis::Rows, 1, 1);
        check(&[("'Minha aba'!A1", "P", op, Some("'Minha aba'!A2"))]);
    }

    #[test]
    fn renomeia_aba() {
        let ren = |a: &str, b: &str| Op::Rename {
            from: a.into(),
            to: b.into(),
        };
        check(&[
            (
                "'Minha aba'!A1:B2",
                "P",
                ren("Minha aba", "Dados"),
                Some("Dados!A1:B2"),
            ),
            (
                "Dados!A1:B2",
                "P",
                ren("Dados", "Minha aba"),
                Some("'Minha aba'!A1:B2"),
            ),
            ("dados!A1", "P", ren("DADOS", "X"), Some("X!A1")),
            ("A1", "Dados", ren("Dados", "X"), None),
            ("Outra!A1", "P", ren("Dados", "X"), None),
            ("Dados!A1", "P", ren("Dados", "Dados"), None),
            (
                "SUM(Dados!A1:A2)+IF(1,Dados!B1,0)",
                "P",
                ren("Dados", "N"),
                Some("SUM(N!A1:A2)+IF(1,N!B1,0)"),
            ),
        ]);
    }

    #[test]
    fn exclui_aba() {
        let op = Op::DeleteSheet {
            sheet: "Dados".into(),
        };
        check(&[
            ("Dados!A1+1", "P", op.clone(), Some("#REF!+1")),
            ("SUM(dados!A1:B2)", "P", op.clone(), Some("SUM(#REF!)")),
            ("A1", "P", op.clone(), None),
            ("Outra!A1", "P", op.clone(), None),
            // A fórmula mora na aba excluída: some junto, nada a ajustar.
            ("A1", "Dados", op, None),
        ]);
    }

    #[test]
    fn percorre_toda_a_arvore() {
        let op = ins("P", Axis::Rows, 1, 1);
        check(&[
            (
                "IF(A1>0,-(B2%),{1,2;3,4}+SUM(C3:D4))",
                "P",
                op,
                Some("IF(A2>0,-(B3%),{1,2;3,4}+SUM(C4:D5))"),
            ),
            (
                "SUM(A1,,B1)",
                "P",
                ins("P", Axis::Rows, 1, 1),
                Some("SUM(A2,,B2)"),
            ),
        ]);
    }

    #[test]
    fn nomes_textos_e_numeros_nao_mudam() {
        let op = ins("P", Axis::Rows, 1, 5);
        check(&[
            ("Total*2", "P", op.clone(), None),
            ("\"A1\"&1", "P", op.clone(), None),
            ("INDIRECT(\"A1\")", "P", op.clone(), None),
            ("TRUE", "P", op, None),
        ]);
    }

    #[test]
    fn insercao_alem_do_limite() {
        let r = Axis::Rows;
        let last = format!("A{MAX_ROW}");
        assert_eq!(
            txt(&last, "P", &ins("P", r, 1, 1)).as_deref(),
            Some("#REF!")
        );
        assert_eq!(txt("A1:A1048576", "P", &ins("P", r, 5, 3)).as_deref(), None);
        assert_eq!(
            txt("SUM(A1:A1048570)", "P", &ins("P", r, 5, 100)).as_deref(),
            Some("SUM(A1:A1048576)")
        );
        assert_eq!(
            txt("A1048570:A1048575", "P", &ins("P", r, 1, 100)).as_deref(),
            Some("#REF!")
        );
        // Quantidades gigantes não estouram.
        assert_eq!(
            txt("A5", "P", &ins("P", r, 1, u32::MAX)).as_deref(),
            Some("#REF!")
        );
        assert_eq!(txt("A5", "P", &del("P", r, 6, u32::MAX)).as_deref(), None);
        assert_eq!(
            txt("A5:A9", "P", &del("P", r, 6, u32::MAX)).as_deref(),
            Some("A5:A5")
        );
        assert_eq!(
            txt("A5", "P", &del("P", r, 1, u32::MAX)).as_deref(),
            Some("#REF!")
        );
    }

    #[test]
    fn intervalo_invertido_mantem_a_ordem() {
        let r = Axis::Rows;
        assert_eq!(
            txt("B5:A1", "P", &ins("P", r, 3, 2)).as_deref(),
            Some("B7:A1")
        );
        assert_eq!(
            txt("B5:A1", "P", &del("P", r, 2, 2)).as_deref(),
            Some("B3:A1")
        );
    }

    #[test]
    fn operacao_nula_ou_invalida_nao_muda() {
        assert_eq!(txt("A1", "P", &ins("P", Axis::Rows, 1, 0)), None);
        assert_eq!(txt("A1", "P", &ins("P", Axis::Rows, 0, 1)), None);
        assert_eq!(txt("A1", "P", &del("P", Axis::Cols, 1, 0)), None);
    }

    #[test]
    fn texto_nao_analisavel_da_erro() {
        let op = ins("P", Axis::Rows, 1, 1);
        assert_eq!(adjust_text("SUM(", "P", &op), Err(()));
        assert_eq!(adjust_text("[1]Sheet1!A1", "P", &op), Err(()));
    }

    #[test]
    fn adjust_devolve_none_sem_mudanca() {
        let e = parse("A1+B2", Locale::En).unwrap();
        assert_eq!(adjust(&e, "P", &ins("Q", Axis::Rows, 1, 1)), None);
        let e = parse("A1+B2", Locale::En).unwrap();
        let n = adjust(&e, "P", &ins("P", Axis::Rows, 2, 1)).unwrap();
        assert_eq!(to_file(&n), "A1+B3");
    }

    #[test]
    fn indice_isolado() {
        let r = Axis::Rows;
        assert_eq!(adjust_index(5, r, &ins("P", r, 5, 2)), Some(7));
        assert_eq!(adjust_index(4, r, &ins("P", r, 5, 2)), Some(4));
        assert_eq!(adjust_index(5, r, &del("P", r, 5, 2)), None);
        assert_eq!(adjust_index(6, r, &del("P", r, 5, 2)), None);
        assert_eq!(adjust_index(7, r, &del("P", r, 5, 2)), Some(5));
        assert_eq!(adjust_index(7, Axis::Cols, &del("P", r, 5, 2)), Some(7));
        assert_eq!(adjust_index(MAX_ROW, r, &ins("P", r, 1, 1)), None);
        assert_eq!(
            adjust_index(3, r, &Op::DeleteSheet { sheet: "P".into() }),
            Some(3)
        );
    }

    #[test]
    fn regioes() {
        let r = Axis::Rows;
        let c = Axis::Cols;
        assert_eq!(
            adjust_area("A1:C3", &ins("P", r, 2, 1)).as_deref(),
            Some("A1:C4")
        );
        assert_eq!(
            adjust_area("$A$1:$C$3", &ins("P", c, 1, 1)).as_deref(),
            Some("$B$1:$D$3")
        );
        assert_eq!(
            adjust_area("A:A", &ins("P", r, 1, 1)).as_deref(),
            Some("A:A")
        );
        assert_eq!(
            adjust_area("A:A", &ins("P", c, 1, 1)).as_deref(),
            Some("B:B")
        );
        assert_eq!(
            adjust_area("$A:$C", &del("P", c, 2, 1)).as_deref(),
            Some("$A:$B")
        );
        assert_eq!(
            adjust_area("1:3", &ins("P", r, 2, 1)).as_deref(),
            Some("1:4")
        );
        assert_eq!(
            adjust_area("$2:$3", &ins("P", r, 1, 1)).as_deref(),
            Some("$3:$4")
        );
        assert_eq!(adjust_area("A5", &ins("P", r, 5, 1)).as_deref(), Some("A6"));
        assert_eq!(adjust_area("A5", &del("P", r, 5, 1)), None);
        assert_eq!(
            adjust_area("A1:A3", &del("P", r, 2, 2)).as_deref(),
            Some("A1")
        );
        assert_eq!(adjust_area("A1:A3", &del("P", r, 1, 3)), None);
        assert_eq!(adjust_area("B:B", &del("P", c, 2, 1)), None);
        // Fora do alcance da operação, igual ao escrito (inclusive `A1:A1`).
        assert_eq!(
            adjust_area("A1:A1", &ins("P", r, 5, 1)).as_deref(),
            Some("A1:A1")
        );
        assert_eq!(
            adjust_area("a1:b2", &ins("P", r, 5, 1)).as_deref(),
            Some("a1:b2")
        );
        // Renomear/excluir aba não mexe em regiões.
        let ren = Op::Rename {
            from: "P".into(),
            to: "Q".into(),
        };
        assert_eq!(adjust_area("A1:B2", &ren).as_deref(), Some("A1:B2"));
        // Lixo volta como veio.
        assert_eq!(
            adjust_area("foo", &ins("P", r, 1, 1)).as_deref(),
            Some("foo")
        );
        assert_eq!(
            adjust_area("A:3", &ins("P", r, 1, 1)).as_deref(),
            Some("A:3")
        );
    }

    #[test]
    fn sqref_com_varias_regioes() {
        let r = Axis::Rows;
        assert_eq!(
            adjust_sqref("A1:B2 D5 F10:F20", &del("P", r, 4, 3)).as_deref(),
            Some("A1:B2 F7:F17")
        );
        assert_eq!(adjust_sqref("D5 D6", &del("P", r, 5, 2)), None);
        assert_eq!(
            adjust_sqref("A1  B2", &ins("P", r, 9, 1)).as_deref(),
            Some("A1  B2")
        );
        assert_eq!(
            adjust_sqref("A1 B2", &ins("P", r, 2, 1)).as_deref(),
            Some("A1 B3")
        );
    }
}
