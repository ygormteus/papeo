//! Funções do Excel por família. Cada arquivo expõe
//! `call(ev, name, args) -> Option<Value>`: `None` quando o nome não é dele.
//! `name` vem em inglês, maiúsculo, sem `_xlfn.`.

mod criteria;
pub(crate) mod date;
mod dynarray;
mod financial;
mod info;
mod logic;
mod lookup;
mod math;
mod stats;
mod text;

#[allow(unused_imports)]
pub(crate) use criteria::{wildcard, Criteria};

use super::ast::Expr;
use super::eval::{Eval, Range};
use super::value::{ErrorKind, Value};

pub(crate) fn call(ev: &mut Eval, name: &str, args: &[Expr]) -> Option<Value> {
    if let Some(v) = math::call(ev, name, args) {
        return Some(v);
    }
    if let Some(v) = stats::call(ev, name, args) {
        return Some(v);
    }
    if let Some(v) = logic::call(ev, name, args) {
        return Some(v);
    }
    if let Some(v) = lookup::call(ev, name, args) {
        return Some(v);
    }
    if let Some(v) = text::call(ev, name, args) {
        return Some(v);
    }
    if let Some(v) = date::call(ev, name, args) {
        return Some(v);
    }
    if let Some(v) = info::call(ev, name, args) {
        return Some(v);
    }
    if let Some(v) = dynarray::call(ev, name, args) {
        return Some(v);
    }
    financial::call(ev, name, args)
}

/// Funções que devolvem referência (DESLOC, ÍNDICE, INDIRETO, `A2#`). `None`
/// quando a chamada não devolve referência.
pub(crate) fn reference(
    ev: &mut Eval,
    name: &str,
    args: &[Expr],
) -> Option<Result<Range, ErrorKind>> {
    lookup::reference(ev, name, args).or_else(|| dynarray::reference(ev, name, args))
}

/// Recalculadas a cada mudança, dependam ou não da célula editada.
pub fn is_volatile(name: &str) -> bool {
    matches!(
        name,
        "NOW" | "TODAY" | "RAND" | "RANDBETWEEN" | "OFFSET" | "INDIRECT" | "CELL" | "INFO"
    )
}

/// Número de argumentos fora de [min, max] dá `#VALUE!` (o Excel recusaria
/// a fórmula na digitação).
pub(crate) fn check_arity(args: &[Expr], min: usize, max: usize) -> Result<(), Value> {
    if (min..=max).contains(&args.len()) {
        Ok(())
    } else {
        Err(Value::Error(ErrorKind::Value))
    }
}

/// `?` para `Result<_, ErrorKind>` dentro de funções que devolvem `Value`.
macro_rules! tri {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(k) => return crate::formula::value::Value::Error(k),
        }
    };
}
pub(crate) use tri;

/// Verifica a aridade e sai com `#VALUE!` fora dela. Como `tri!`, só em
/// funções que devolvem `Value` (não nos braços de `call`).
macro_rules! arity {
    ($args:expr, $min:expr, $max:expr) => {
        if let Err(v) = crate::formula::functions::check_arity($args, $min, $max) {
            return v;
        }
    };
}
pub(crate) use arity;

#[cfg(test)]
pub(crate) mod testing;
