//! Funções lógicas: SE, SES, E, OU, NÃO, XOU, SEERRO, SENÃODISP,
//! VERDADEIRO, FALSO, PARÂMETRO.

use std::ops::ControlFlow;

use super::{arity, tri};
use crate::formula::ast::Expr;
use crate::formula::eval::{compare, to_bool, Eval};
use crate::formula::value::{ErrorKind, Value};

pub(super) fn call(ev: &mut Eval, name: &str, args: &[Expr]) -> Option<Value> {
    Some(match name {
        "IF" => if_(ev, args),
        "IFS" => ifs(ev, args),
        "IFERROR" => if_error(ev, args, false),
        "IFNA" => if_error(ev, args, true),
        "AND" => fold(ev, args, |acc, b| acc && b, true),
        "OR" => fold(ev, args, |acc, b| acc || b, false),
        "XOR" => fold(ev, args, |acc, b| acc ^ b, false),
        "NOT" => not(ev, args),
        "TRUE" => constant(args, true),
        "FALSE" => constant(args, false),
        "SWITCH" => switch(ev, args),
        _ => return None,
    })
}

fn not(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 1);
    Value::Bool(!tri!(ev.boolean(&args[0])))
}

fn constant(args: &[Expr], b: bool) -> Value {
    arity!(args, 0, 0);
    Value::Bool(b)
}

/// Avalia só o ramo escolhido. Ramo omitido (`SE(A1;;1)`) devolve 0 e ramo
/// ausente devolve FALSO, como no Excel.
fn if_(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 3);
    let cond = ev.eval(&args[0]);
    if let Value::Array(_) = cond {
        // Condição matricial pede resultado matricial (o Excel derramaria).
        // Fica para as matrizes dinâmicas.
        return ev.unsupported();
    }
    let pick = if tri!(to_bool(&cond, ev.locale())) {
        1
    } else {
        2
    };
    match args.get(pick) {
        None => Value::Bool(pick == 1),
        Some(Expr::Missing) => Value::Number(0.0),
        Some(e) => ev.eval(e),
    }
}

fn ifs(ev: &mut Eval, args: &[Expr]) -> Value {
    if args.len() < 2 || !args.len().is_multiple_of(2) {
        return Value::Error(ErrorKind::Value);
    }
    for pair in args.chunks(2) {
        if tri!(ev.boolean(&pair[0])) {
            return ev.eval(&pair[1]);
        }
    }
    Value::Error(ErrorKind::NA)
}

fn if_error(ev: &mut Eval, args: &[Expr], only_na: bool) -> Value {
    arity!(args, 2, 2);
    let v = ev.scalar(&args[0]);
    let hit = match v {
        Value::Error(ErrorKind::NA) => true,
        Value::Error(_) => !only_na,
        _ => false,
    };
    if !hit {
        return v;
    }
    match &args[1] {
        Expr::Missing => Value::Number(0.0),
        e => ev.eval(e),
    }
}

/// E, OU, XOU: em faixas, texto e vazio são ignorados; sem nenhum lógico
/// ou número, `#VALUE!`.
fn fold(ev: &mut Eval, args: &[Expr], f: fn(bool, bool) -> bool, init: bool) -> Value {
    arity!(args, 1, 255);
    let loc = ev.locale();
    let mut acc = init;
    let mut seen = false;
    for e in args {
        let arg = ev.arg(e);
        let mut err = None;
        ev.each(&arg, &mut |v, from_ref| {
            let b = match v {
                Value::Bool(b) => *b,
                Value::Number(n) => *n != 0.0,
                Value::Error(k) => {
                    err = Some(*k);
                    return ControlFlow::Break(());
                }
                Value::Text(_) if !from_ref => match to_bool(v, loc) {
                    Ok(b) => b,
                    Err(k) => {
                        err = Some(k);
                        return ControlFlow::Break(());
                    }
                },
                _ => return ControlFlow::Continue(()),
            };
            acc = f(acc, b);
            seen = true;
            ControlFlow::Continue(())
        });
        if let Some(k) = err {
            return Value::Error(k);
        }
    }
    if seen {
        Value::Bool(acc)
    } else {
        Value::Error(ErrorKind::Value)
    }
}

fn switch(ev: &mut Eval, args: &[Expr]) -> Value {
    if args.len() < 3 {
        return Value::Error(ErrorKind::Value);
    }
    let key = ev.scalar(&args[0]);
    if let Value::Error(k) = key {
        return Value::Error(k);
    }
    let rest = &args[1..];
    for pair in rest.as_chunks::<2>().0 {
        let candidate = ev.scalar(&pair[0]);
        if let Value::Error(k) = candidate {
            return Value::Error(k);
        }
        let same_type = std::mem::discriminant(&key) == std::mem::discriminant(&candidate);
        if same_type && compare(&key, &candidate).is_eq() {
            return ev.eval(&pair[1]);
        }
    }
    if rest.len() % 2 == 1 {
        ev.eval(&rest[rest.len() - 1])
    } else {
        Value::Error(ErrorKind::NA)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use crate::formula::value::ErrorKind;

    #[test]
    fn logic() {
        let c = ctx(&[
            ("A1", n(5.0)),
            ("A2", t("x")),
            ("A3", n(0.0)),
            ("B1", err(ErrorKind::Div0)),
        ]);
        assert_num(&eval(&c, "IF(A1>3,1,2)"), 1.0);
        assert_eq!(eval(&c, "IF(A1>9,1)"), b(false));
        assert_num(&eval(&c, "IF(A1>3,,2)"), 0.0);
        assert_num(&eval(&c, "IF(A1>9,1/0,2)"), 2.0);
        assert_num(&eval(&c, "IFERROR(B1,7)"), 7.0);
        assert_eq!(eval(&c, "IFNA(B1,7)"), err(ErrorKind::Div0));
        assert_eq!(eval(&c, "AND(A1,A2,TRUE)"), b(true));
        assert_eq!(eval(&c, "AND(A1:A3)"), b(false));
        assert_eq!(eval(&c, "OR(A2)"), err(ErrorKind::Value));
        assert_eq!(eval(&c, "XOR(TRUE,TRUE,TRUE)"), b(true));
        assert_num(&eval(&c, "IFS(A1<1,1,A1<9,2)"), 2.0);
        assert_eq!(eval(&c, "IFS(A1<1,1)"), err(ErrorKind::NA));
        assert_num(&eval(&c, r#"SWITCH(A2,"y",1,"X",2)"#), 2.0);
        assert_num(&eval(&c, r#"SWITCH(A1,"5",1,9)"#), 9.0);
        assert_eq!(eval(&c, "NOT(A3)"), b(true));
    }
}
