//! Funções de informação: ERRO.TIPO, ÉCÉL.VAZIA, ÉERRO, ÉERROS, ÉPAR,
//! ÉFÓRMULA, ÉLÓGICO, É.NÃO.DISP, É.NÃO.TEXTO, ÉNÚM, ÉIMPAR, ÉREF, ÉTEXTO,
//! N, NÃO.DISP, TIPO.

use std::rc::Rc;

use super::{arity, tri};
use crate::formula::ast::Expr;
use crate::formula::eval::{lift1, to_number, Arg, Eval, MAX_ARRAY_CELLS};
use crate::formula::value::{Array, ErrorKind, Value};

pub(super) fn call(ev: &mut Eval, name: &str, args: &[Expr]) -> Option<Value> {
    Some(match name {
        "ISBLANK" => is(ev, args, |v| matches!(v, Value::Empty)),
        "ISERR" => is(
            ev,
            args,
            |v| matches!(v, Value::Error(k) if *k != ErrorKind::NA),
        ),
        "ISERROR" => is(ev, args, |v| matches!(v, Value::Error(_))),
        "ISLOGICAL" => is(ev, args, |v| matches!(v, Value::Bool(_))),
        "ISNA" => is(ev, args, |v| matches!(v, Value::Error(ErrorKind::NA))),
        "ISNONTEXT" => is(ev, args, |v| !matches!(v, Value::Text(_))),
        "ISNUMBER" => is(ev, args, |v| matches!(v, Value::Number(_))),
        "ISTEXT" => is(ev, args, |v| matches!(v, Value::Text(_))),
        "ISEVEN" => parity(ev, args, true),
        "ISODD" => parity(ev, args, false),
        "ISFORMULA" => is_formula(ev, args),
        "ISREF" => is_ref(ev, args),
        "ERROR.TYPE" => error_type(ev, args),
        "N" => n(ev, args),
        "NA" => na(args),
        "TYPE" => type_(ev, args),
        _ => return None,
    })
}

fn na(args: &[Expr]) -> Value {
    arity!(args, 0, 0);
    Value::Error(ErrorKind::NA)
}

/// Testes É*: recebem o valor sem propagar erro; em matriz, elemento a
/// elemento.
fn is(ev: &mut Eval, args: &[Expr], f: fn(&Value) -> bool) -> Value {
    arity!(args, 1, 1);
    let v = ev.eval(&args[0]);
    lift1(&v, &mut |x| Value::Bool(f(x)))
}

/// ÉPAR / ÉIMPAR: truncam; lógico e texto não numérico dão `#VALUE!`.
fn parity(ev: &mut Eval, args: &[Expr], even: bool) -> Value {
    arity!(args, 1, 1);
    let v = ev.eval(&args[0]);
    let loc = ev.locale();
    lift1(&v, &mut |x| match x {
        Value::Bool(_) => Value::Error(ErrorKind::Value),
        _ => match to_number(x, loc) {
            Ok(n) => Value::Bool((n.trunc() % 2.0 == 0.0) == even),
            Err(k) => Value::Error(k),
        },
    })
}

/// ÉFÓRMULA: o argumento precisa ser referência (célula a célula).
fn is_formula(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 1);
    let r = match ev.reference(&args[0]) {
        Some(r) => tri!(r),
        None => match ev.scalar(&args[0]) {
            Value::Error(k) => return Value::Error(k),
            _ => return Value::Error(ErrorKind::Value),
        },
    };
    if (r.rows() as usize).saturating_mul(r.cols() as usize) > MAX_ARRAY_CELLS {
        return ev.unsupported();
    }
    let mut data = Vec::with_capacity((r.rows() * r.cols()) as usize);
    for row in r.r1..=r.r2 {
        for col in r.c1..=r.c2 {
            data.push(Value::Bool(ev.ctx.is_formula(r.sheet, row, col)));
        }
    }
    if data.len() == 1 {
        return data.remove(0);
    }
    Value::Array(Rc::new(Array::new(
        r.rows() as usize,
        r.cols() as usize,
        data,
    )))
}

/// ÉREF: verdadeiro quando o argumento é uma referência válida.
fn is_ref(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 1);
    Value::Bool(matches!(ev.reference(&args[0]), Some(Ok(_))))
}

fn error_type(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 1);
    match ev.scalar(&args[0]) {
        Value::Error(k) => Value::Number(k.code()),
        _ => Value::Error(ErrorKind::NA),
    }
}

/// N: número fica, lógico vira 1/0, texto e vazio viram 0, erro propaga.
fn n(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 1);
    match ev.scalar(&args[0]) {
        Value::Number(x) => Value::Number(x),
        Value::Bool(b) => Value::Number(f64::from(u8::from(b))),
        Value::Error(k) => Value::Error(k),
        _ => Value::Number(0.0),
    }
}

/// TIPO: 1 número (e vazio), 2 texto, 4 lógico, 16 erro, 64 matriz.
fn type_(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 1);
    let v = match ev.arg(&args[0]) {
        Arg::Range(r) if r.rows() > 1 || r.cols() > 1 => return Value::Number(64.0),
        Arg::Range(r) => ev.ctx.value(r.sheet, r.r1, r.c1),
        Arg::Value(v) => v,
    };
    Value::Number(match v {
        Value::Empty | Value::Number(_) => 1.0,
        Value::Text(_) => 2.0,
        Value::Bool(_) => 4.0,
        Value::Error(_) => 16.0,
        Value::Array(_) => 64.0,
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use crate::formula::value::{ErrorKind, Value};

    fn sample() -> super::super::testing::Ctx {
        let mut c = ctx(&[
            ("A1", n(1.0)),
            ("A2", t("x")),
            ("A3", b(true)),
            ("A4", err(ErrorKind::NA)),
            ("A5", err(ErrorKind::Div0)),
            ("A6", t("")),
            ("A7", n(4.0)),
        ]);
        c.formulas.push((0, 7, 2));
        c
    }

    #[test]
    fn is_functions() {
        let c = sample();
        assert_eq!(eval(&c, "ISBLANK(B1)"), b(true));
        assert_eq!(eval(&c, "ISBLANK(A1)"), b(false));
        assert_eq!(eval(&c, "ISBLANK(A6)"), b(false));
        assert_eq!(eval(&c, "ISNUMBER(A1)"), b(true));
        assert_eq!(eval(&c, "ISNUMBER(A2)"), b(false));
        assert_eq!(eval(&c, "ISNUMBER(B1)"), b(false));
        assert_eq!(eval(&c, "ISTEXT(A2)"), b(true));
        assert_eq!(eval(&c, "ISTEXT(A1)"), b(false));
        assert_eq!(eval(&c, "ISTEXT(B1)"), b(false));
        assert_eq!(eval(&c, "ISNONTEXT(A1)"), b(true));
        assert_eq!(eval(&c, "ISNONTEXT(A2)"), b(false));
        assert_eq!(eval(&c, "ISNONTEXT(B1)"), b(true));
        assert_eq!(eval(&c, "ISLOGICAL(A3)"), b(true));
        assert_eq!(eval(&c, "ISLOGICAL(A1)"), b(false));
        assert_eq!(eval(&c, "ISNA(A4)"), b(true));
        assert_eq!(eval(&c, "ISNA(A5)"), b(false));
        assert_eq!(eval(&c, "ISERR(A4)"), b(false));
        assert_eq!(eval(&c, "ISERR(A5)"), b(true));
        assert_eq!(eval(&c, "ISERROR(A4)"), b(true));
        assert_eq!(eval(&c, "ISERROR(A5)"), b(true));
        assert_eq!(eval(&c, "ISERROR(A1)"), b(false));
        assert_eq!(eval(&c, "ISERROR(1/0)"), b(true));
        assert_eq!(eval(&c, "ISNUMBER(\"1\")"), b(false));
    }

    #[test]
    fn is_on_arrays() {
        let c = sample();
        let v = eval(&c, "INDEX(ISNUMBER({1,\"a\",3}),1,3)");
        assert_eq!(v, b(true));
        let v = eval(&c, "INDEX(ISNUMBER({1,\"a\",3}),1,2)");
        assert_eq!(v, b(false));
    }

    #[test]
    fn even_odd() {
        let c = sample();
        assert_eq!(eval(&c, "ISEVEN(2)"), b(true));
        assert_eq!(eval(&c, "ISEVEN(3)"), b(false));
        assert_eq!(eval(&c, "ISEVEN(-2)"), b(true));
        assert_eq!(eval(&c, "ISEVEN(-3)"), b(false));
        assert_eq!(eval(&c, "ISEVEN(2.9)"), b(true));
        assert_eq!(eval(&c, "ISODD(2.9)"), b(false));
        assert_eq!(eval(&c, "ISODD(3)"), b(true));
        assert_eq!(eval(&c, "ISODD(-3)"), b(true));
        assert_eq!(eval(&c, "ISEVEN(0)"), b(true));
        assert_eq!(eval(&c, "ISEVEN(\"4\")"), b(true));
        assert_eq!(eval(&c, "ISODD(A7)"), b(false));
        assert_eq!(eval(&c, "ISEVEN(\"abc\")"), err(ErrorKind::Value));
        assert_eq!(eval(&c, "ISEVEN(TRUE)"), err(ErrorKind::Value));
        assert_eq!(eval(&c, "ISEVEN(A4)"), err(ErrorKind::NA));
        assert_eq!(eval(&c, "ISODD(1/0)"), err(ErrorKind::Div0));
    }

    #[test]
    fn formula_and_ref() {
        let c = sample();
        assert_eq!(eval(&c, "ISFORMULA(B7)"), b(true));
        assert_eq!(eval(&c, "ISFORMULA(A1)"), b(false));
        assert_eq!(eval(&c, "ISFORMULA(1)"), err(ErrorKind::Value));
        assert_eq!(eval(&c, "ISREF(A1)"), b(true));
        assert_eq!(eval(&c, "ISREF(A1:B3)"), b(true));
        assert_eq!(eval(&c, "ISREF(1)"), b(false));
        assert_eq!(eval(&c, "ISREF(\"A1\")"), b(false));
        assert_eq!(eval(&c, "ISREF(INDIRECT(\"A1\"))"), b(true));
        assert_eq!(eval(&c, "ISREF(INDIRECT(\"zzz\"))"), b(false));
        assert_eq!(eval(&c, "ISREF(OFFSET(A1,1,0))"), b(true));
    }

    #[test]
    fn n_type_na_error_type() {
        let c = sample();
        assert_num(&eval(&c, "N(A1)"), 1.0);
        assert_num(&eval(&c, "N(A2)"), 0.0);
        assert_num(&eval(&c, "N(A3)"), 1.0);
        assert_num(&eval(&c, "N(B1)"), 0.0);
        assert_num(&eval(&c, "N(FALSE)"), 0.0);
        assert_num(&eval(&c, "N(\"7\")"), 0.0);
        assert_eq!(eval(&c, "N(A4)"), err(ErrorKind::NA));
        assert_eq!(eval(&c, "NA()"), err(ErrorKind::NA));
        assert_num(&eval(&c, "TYPE(A1)"), 1.0);
        assert_num(&eval(&c, "TYPE(A2)"), 2.0);
        assert_num(&eval(&c, "TYPE(A3)"), 4.0);
        assert_num(&eval(&c, "TYPE(A4)"), 16.0);
        assert_num(&eval(&c, "TYPE(A1:A3)"), 64.0);
        assert_num(&eval(&c, "TYPE({1,2})"), 64.0);
        assert_num(&eval(&c, "TYPE(B1)"), 1.0);
        assert_num(&eval(&c, "TYPE(1/0)"), 16.0);
        assert_num(&eval(&c, "ERROR.TYPE(A5)"), 2.0);
        assert_num(&eval(&c, "ERROR.TYPE(A4)"), 7.0);
        assert_num(&eval(&c, "ERROR.TYPE(NA())"), 7.0);
        assert_num(&eval(&c, "ERROR.TYPE(#NULL!)"), 1.0);
        assert_num(&eval(&c, "ERROR.TYPE(#REF!)"), 4.0);
        assert_eq!(eval(&c, "ERROR.TYPE(A1)"), err(ErrorKind::NA));
        assert_eq!(eval(&c, "NA(1)"), Value::Error(ErrorKind::Value));
    }
}
