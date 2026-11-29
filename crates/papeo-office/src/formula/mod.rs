//! Fórmulas (spec 35 etapa 2): análise em inglês e português (R12),
//! impressão, avaliação e funções (R13, R14).

pub mod adjust;
pub(crate) mod ast;
pub(crate) mod eval;
pub(crate) mod functions;
pub(crate) mod locale;
mod parser;
mod printer;
pub(crate) mod value;

pub use ast::{AreaKind, BinOp, Coord, Expr, Reference, UnOp};
pub use eval::{Arg, Context, Eval, Range};
pub use locale::Locale;
pub use parser::{parse, ParseError};
pub use printer::{to_display, to_file};
pub use value::{Array, ErrorKind, Value};

/// Fórmula do arquivo (`SUM(A1,B1)`) como a pessoa vê (`SOMA(A1;B1)`).
/// `None` quando o motor não entende o texto: mostra-se como está.
pub fn file_to_display(file: &str, loc: Locale) -> Option<String> {
    parse(file, Locale::En).ok().map(|e| to_display(&e, loc))
}

/// Fórmula digitada (sem o `=`) na forma do arquivo.
pub fn display_to_file(text: &str, loc: Locale) -> Result<String, ParseError> {
    parse(text, loc).map(|e| to_file(&e))
}

#[cfg(test)]
mod tests;
