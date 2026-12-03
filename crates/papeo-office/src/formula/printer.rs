//! Texto de uma fórmula: a forma do arquivo (inglês, `_xlfn.` nas funções
//! novas) e a forma da tela (no idioma do Papeo, R12). Sem o `=` inicial.

use super::ast::{AreaKind, Coord, Expr, Reference, UnOp};
use super::locale::{file_prefix, is_known_function, Locale};
use crate::write::number_xml;
use crate::xml::col_name;

/// Forma gravada no arquivo.
pub fn to_file(e: &Expr) -> String {
    let mut out = String::new();
    print(e, Locale::En, true, &mut out);
    out
}

/// Forma mostrada na barra de fórmula.
pub fn to_display(e: &Expr, loc: Locale) -> String {
    let mut out = String::new();
    print(e, loc, false, &mut out);
    out
}

pub(crate) fn number_text(n: f64, loc: Locale) -> String {
    let s = number_xml(n);
    match loc {
        Locale::En => s,
        Locale::PtBr => s.replace('.', ","),
    }
}

fn print(e: &Expr, loc: Locale, file: bool, out: &mut String) {
    match e {
        Expr::Number(n) => out.push_str(&number_text(*n, loc)),
        Expr::Text(s) => quote(s, '"', out),
        Expr::Bool(b) => out.push_str(loc.bool_name(*b)),
        Expr::Error(k) => out.push_str(loc.error_name(*k)),
        Expr::Ref { sheet, r } => {
            if let Some(s) = sheet {
                sheet_name(s, out);
                out.push('!');
            }
            reference(r, out);
        }
        Expr::Name(n) => out.push_str(n),
        Expr::Call { name, args } => {
            // `A2#` na tela; o arquivo guarda `_xlfn.ANCHORARRAY(A2)` (spec 45, R5).
            if !file && name == "ANCHORARRAY" {
                if let [r @ Expr::Ref {
                    r: Reference::Cell(_),
                    ..
                }] = args.as_slice()
                {
                    print(r, loc, file, out);
                    out.push('#');
                    return;
                }
            }
            if is_known_function(name) {
                if file {
                    out.push_str(file_prefix(name));
                    out.push_str(name);
                } else {
                    out.push_str(loc.function_from_en(name).unwrap_or(name));
                }
            } else {
                out.push_str(name);
            }
            out.push('(');
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push(loc.arg_sep());
                }
                print(a, loc, file, out);
            }
            out.push(')');
        }
        Expr::Unary(op, x) => {
            out.push(match op {
                UnOp::Neg => '-',
                UnOp::Plus => '+',
            });
            print(x, loc, file, out);
        }
        Expr::Binary(op, a, b) => {
            print(a, loc, file, out);
            out.push_str(op.symbol());
            print(b, loc, file, out);
        }
        Expr::Percent(x) => {
            print(x, loc, file, out);
            out.push('%');
        }
        Expr::Paren(x) => {
            out.push('(');
            print(x, loc, file, out);
            out.push(')');
        }
        Expr::Array(rows) => {
            out.push('{');
            for (i, row) in rows.iter().enumerate() {
                if i > 0 {
                    out.push(loc.array_row_sep());
                }
                for (j, x) in row.iter().enumerate() {
                    if j > 0 {
                        out.push(loc.array_col_sep());
                    }
                    print(x, loc, file, out);
                }
            }
            out.push('}');
        }
        Expr::Missing => {}
    }
}

fn quote(s: &str, q: char, out: &mut String) {
    out.push(q);
    for c in s.chars() {
        if c == q {
            out.push(q);
        }
        out.push(c);
    }
    out.push(q);
}

/// Aspas quando o nome não é um identificador simples ou se parece com
/// uma referência (`A1`, `R1C1`).
fn sheet_name(s: &str, out: &mut String) {
    let plain = s
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
        && !s.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        && crate::xml::parse_ref(s).is_none()
        && !looks_like_r1c1(s)
        && Locale::En.parse_bool(s).is_none();
    if plain {
        out.push_str(s);
    } else {
        quote(s, '\'', out);
    }
}

fn looks_like_r1c1(s: &str) -> bool {
    let up = s.to_ascii_uppercase();
    let b = up.as_bytes();
    if b.first() != Some(&b'R') {
        return false;
    }
    let rest = &up[1..];
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let rest = &rest[digits..];
    rest.is_empty() || (rest.starts_with('C') && rest[1..].chars().all(|c| c.is_ascii_digit()))
}

fn coord(c: &Coord, row: bool, col: bool, out: &mut String) {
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

fn reference(r: &Reference, out: &mut String) {
    match r {
        Reference::Cell(c) => coord(c, true, true, out),
        Reference::Area(a, b, kind) => {
            let (row, col) = match kind {
                AreaKind::Cells => (true, true),
                AreaKind::Cols => (false, true),
                AreaKind::Rows => (true, false),
            };
            coord(a, row, col, out);
            out.push(':');
            coord(b, row, col, out);
        }
    }
}
