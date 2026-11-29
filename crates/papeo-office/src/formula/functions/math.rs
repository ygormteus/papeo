//! Matemática e trigonometria.

use std::ops::ControlFlow;

use super::{arity, tri, Criteria};
use crate::formula::ast::Expr;
use crate::formula::eval::{lift1, lift2, number_or_flag, power, Arg, Eval};
use crate::formula::value::{ErrorKind, Value};

pub(super) fn call(ev: &mut Eval, name: &str, args: &[Expr]) -> Option<Value> {
    Some(match name {
        "SUM" => sum(ev, args),
        "SUMIF" => sum_if(ev, args),
        "SUMIFS" => sum_ifs(ev, args),
        "SUMPRODUCT" => sum_product(ev, args),
        "SUMSQ" => sum_sq(ev, args),
        "PRODUCT" => product(ev, args),
        "ABS" => f1(ev, args, |x| Value::num(x.abs())),
        "SIGN" => f1(ev, args, |x| {
            Value::num(if x == 0.0 { 0.0 } else { x.signum() })
        }),
        "INT" => f1(ev, args, |x| Value::num(x.floor())),
        "SQRT" => f1(ev, args, |x| {
            if x < 0.0 {
                num_err()
            } else {
                Value::num(x.sqrt())
            }
        }),
        "EXP" => f1(ev, args, |x| Value::num(x.exp())),
        "LN" => f1(ev, args, |x| {
            if x <= 0.0 {
                num_err()
            } else {
                Value::num(x.ln())
            }
        }),
        "LOG10" => f1(ev, args, |x| {
            if x <= 0.0 {
                num_err()
            } else {
                Value::num(fix15(x.log10()))
            }
        }),
        "LOG" => log(ev, args),
        "PI" => pi(args),
        "SIN" => f1(ev, args, |x| Value::num(x.sin())),
        "COS" => f1(ev, args, |x| Value::num(x.cos())),
        "TAN" => f1(ev, args, |x| Value::num(x.tan())),
        "ASIN" => f1(ev, args, |x| {
            if x.abs() > 1.0 {
                num_err()
            } else {
                Value::num(x.asin())
            }
        }),
        "ACOS" => f1(ev, args, |x| {
            if x.abs() > 1.0 {
                num_err()
            } else {
                Value::num(x.acos())
            }
        }),
        "ATAN" => f1(ev, args, |x| Value::num(x.atan())),
        "SINH" => f1(ev, args, |x| Value::num(x.sinh())),
        "COSH" => f1(ev, args, |x| Value::num(x.cosh())),
        "TANH" => f1(ev, args, |x| Value::num(x.tanh())),
        "ASINH" => f1(ev, args, |x| Value::num(x.asinh())),
        "ACOSH" => f1(ev, args, |x| {
            if x < 1.0 {
                num_err()
            } else {
                Value::num(x.acosh())
            }
        }),
        "ATANH" => f1(ev, args, |x| {
            if x.abs() >= 1.0 {
                num_err()
            } else {
                Value::num(x.atanh())
            }
        }),
        "DEGREES" => f1(ev, args, |x| Value::num(x.to_degrees())),
        "RADIANS" => f1(ev, args, |x| Value::num(x.to_radians())),
        "EVEN" => f1(ev, args, |x| {
            Value::num(x.signum() * (x.abs() / 2.0).ceil() * 2.0 + 0.0)
        }),
        "ODD" => f1(ev, args, odd),
        "FACT" => f1(ev, args, fact),
        "ATAN2" => f2(ev, args, |x, y| {
            if x == 0.0 && y == 0.0 {
                Value::Error(ErrorKind::Div0)
            } else {
                Value::num(y.atan2(x))
            }
        }),
        "POWER" => f2(ev, args, power),
        "MOD" => f2(ev, args, |n, d| {
            if d == 0.0 {
                return Value::Error(ErrorKind::Div0);
            }
            let r = n % d;
            Value::num(if r != 0.0 && (r < 0.0) != (d < 0.0) {
                r + d
            } else {
                r
            })
        }),
        "QUOTIENT" => f2(ev, args, |n, d| {
            if d == 0.0 {
                Value::Error(ErrorKind::Div0)
            } else {
                Value::num(fix15(n / d).trunc() + 0.0)
            }
        }),
        "MROUND" => f2(ev, args, |n, m| {
            if m == 0.0 {
                Value::Number(0.0)
            } else if (n > 0.0 && m < 0.0) || (n < 0.0 && m > 0.0) {
                num_err()
            } else {
                Value::num(fix15(n / m).round() * m + 0.0)
            }
        }),
        "CEILING" => f2(ev, args, |n, s| {
            if s == 0.0 || n == 0.0 {
                Value::Number(0.0)
            } else if n > 0.0 && s < 0.0 {
                num_err()
            } else {
                Value::num(fix15(n / s).ceil() * s + 0.0)
            }
        }),
        "FLOOR" => f2(ev, args, |n, s| {
            if n == 0.0 {
                Value::Number(0.0)
            } else if s == 0.0 {
                Value::Error(ErrorKind::Div0)
            } else if n > 0.0 && s < 0.0 {
                num_err()
            } else {
                Value::num(fix15(n / s).floor() * s + 0.0)
            }
        }),
        "CEILING.MATH" => math_multiple(ev, args, true),
        "FLOOR.MATH" => math_multiple(ev, args, false),
        "COMBIN" => f2(ev, args, combin),
        "ROUND" => f2(ev, args, |x, d| round_value(x, d, Dir::Nearest)),
        "ROUNDUP" => f2(ev, args, |x, d| round_value(x, d, Dir::Up)),
        "ROUNDDOWN" => f2(ev, args, |x, d| round_value(x, d, Dir::Down)),
        "TRUNC" => f2_opt(ev, args, 0.0, |x, d| round_value(x, d, Dir::Down)),
        "GCD" => gcd_lcm(ev, args, false),
        "LCM" => gcd_lcm(ev, args, true),
        "RAND" => rand(ev, args),
        "RANDBETWEEN" => rand_between(ev, args),
        _ => return None,
    })
}

fn sum(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 255);
    let ns = tri!(ev.numbers(args, false));
    Value::num(ns.iter().sum())
}

/// SOMASE(intervalo; critério; [intervalo_soma]). O intervalo de soma
/// assume o tamanho do intervalo de critério, a partir do seu canto.
fn sum_if(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 3);
    let Arg::Range(range) = ev.arg(&args[0]) else {
        return Value::Error(ErrorKind::Value);
    };
    let crit = ev.scalar(&args[1]);
    let loc = ev.locale();
    let Some(crit) = Criteria::parse(&crit, loc) else {
        return ev.unsupported();
    };
    let base = match Eval::opt(args, 2) {
        None => range,
        Some(e) => match ev.arg(e) {
            Arg::Range(r) => r,
            _ => return Value::Error(ErrorKind::Value),
        },
    };
    // Posições (relativas) que casam. Critério que aceita vazio precisa
    // olhar todas as posições do trecho usado; senão, só as não vazias.
    let mut hits = Vec::new();
    if crit.matches_empty() {
        // Só soma célula não vazia: percorre as não vazias do intervalo de
        // soma (no formato do de critério) e confere o critério na posição.
        let shape = crate::formula::eval::Range {
            sheet: base.sheet,
            r1: base.r1,
            c1: base.c1,
            r2: (base.r1 + range.rows() - 1).min(crate::xml::MAX_ROW),
            c2: (base.c1 + range.cols() - 1).min(crate::xml::MAX_COL),
        };
        let ctx = ev.ctx;
        ctx.for_each(shape, &mut |row, col, _| {
            let (dr, dc) = (row - shape.r1, col - shape.c1);
            if crit.matches(&ctx.value(range.sheet, range.r1 + dr, range.c1 + dc), loc) {
                hits.push((dr, dc));
            }
            ControlFlow::Continue(())
        });
    } else {
        ev.ctx.for_each(range, &mut |row, col, v| {
            if crit.matches(&v, loc) {
                hits.push((row - range.r1, col - range.c1));
            }
            ControlFlow::Continue(())
        });
    }
    let mut total = 0.0;
    for (dr, dc) in hits {
        let (row, col) = (base.r1 + dr, base.c1 + dc);
        if row > crate::xml::MAX_ROW || col > crate::xml::MAX_COL {
            continue;
        }
        match ev.ctx.value(base.sheet, row, col) {
            Value::Number(x) => total += x,
            Value::Error(k) => return Value::Error(k),
            _ => {}
        }
    }
    Value::num(total)
}

fn num_err() -> Value {
    Value::Error(ErrorKind::Num)
}

/// Arredonda a 15 algarismos significativos (como o Excel exibe e compara),
/// escondendo o erro binário de contas como 2,675*100.
fn fix15(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    format!("{x:.14e}").parse().unwrap_or(x)
}

/// Função de um número, elemento a elemento em matrizes.
fn f1(ev: &mut Eval, args: &[Expr], f: impl Fn(f64) -> Value) -> Value {
    arity!(args, 1, 1);
    let v = ev.eval(&args[0]);
    let loc = ev.locale();
    let unsure = std::cell::Cell::new(false);
    let r = lift1(&v, &mut |x| match number_or_flag(x, loc, &unsure) {
        Ok(n) => f(n),
        Err(k) => Value::Error(k),
    });
    if unsure.get() {
        return ev.unsupported();
    }
    r
}

/// Função de dois números, com expansão de matrizes.
fn f2(ev: &mut Eval, args: &[Expr], f: impl Fn(f64, f64) -> Value) -> Value {
    arity!(args, 2, 2);
    let a = ev.eval(&args[0]);
    let b = ev.eval(&args[1]);
    pair(ev, &a, &b, f)
}

fn pair(ev: &mut Eval, a: &Value, b: &Value, f: impl Fn(f64, f64) -> Value) -> Value {
    if crate::formula::eval::too_big(&[a, b]) {
        return ev.unsupported();
    }
    let loc = ev.locale();
    let unsure = std::cell::Cell::new(false);
    let r = lift2(a, b, &mut |x, y| match (
        number_or_flag(x, loc, &unsure),
        number_or_flag(y, loc, &unsure),
    ) {
        (Ok(p), Ok(q)) => f(p, q),
        (Err(k), _) | (_, Err(k)) => Value::Error(k),
    });
    if unsure.get() {
        return ev.unsupported();
    }
    r
}

/// Segundo argumento opcional (omitido vale `def`).
fn f2_opt(ev: &mut Eval, args: &[Expr], def: f64, f: impl Fn(f64, f64) -> Value) -> Value {
    arity!(args, 1, 2);
    let a = ev.eval(&args[0]);
    let b = match Eval::opt(args, 1) {
        Some(e) => ev.eval(e),
        None => Value::Number(def),
    };
    pair(ev, &a, &b, f)
}

fn pi(args: &[Expr]) -> Value {
    arity!(args, 0, 0);
    Value::Number(std::f64::consts::PI)
}

fn rand(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 0, 0);
    Value::num(ev.ctx.random())
}

fn log(ev: &mut Eval, args: &[Expr]) -> Value {
    f2_opt(ev, args, 10.0, |x, b| {
        if x <= 0.0 || b <= 0.0 {
            num_err()
        } else if b == 1.0 {
            Value::Error(ErrorKind::Div0)
        } else if b == 10.0 {
            Value::num(fix15(x.log10()))
        } else if b == 2.0 {
            Value::num(fix15(x.log2()))
        } else {
            Value::num(fix15(x.ln() / b.ln()))
        }
    })
}

fn odd(x: f64) -> Value {
    let a = x.abs().ceil();
    let a = if a % 2.0 == 0.0 { a + 1.0 } else { a };
    Value::num(if x < 0.0 { -a } else { a })
}

fn fact(x: f64) -> Value {
    let n = x.trunc();
    if !(0.0..=170.0).contains(&n) {
        return num_err();
    }
    let mut r = 1.0;
    let mut i = 2.0;
    while i <= n {
        r *= i;
        i += 1.0;
    }
    Value::num(r)
}

fn combin(n: f64, k: f64) -> Value {
    let (n, k) = (n.trunc(), k.trunc());
    if n < 0.0 || k < 0.0 || n < k {
        return num_err();
    }
    let k = k.min(n - k);
    let mut r = 1.0_f64;
    let mut i = 1.0;
    while i <= k {
        r = (r * (n - k + i) / i).round();
        if !r.is_finite() {
            return num_err();
        }
        i += 1.0;
    }
    Value::num(r)
}

#[derive(Clone, Copy)]
enum Dir {
    Nearest,
    Up,
    Down,
}

/// ARRED / ARREDONDAR.PARA.CIMA / ARREDONDAR.PARA.BAIXO / TRUNCAR.
fn round_value(x: f64, d: f64, dir: Dir) -> Value {
    let d = d.trunc();
    let apply = |s: f64| -> f64 {
        match dir {
            Dir::Nearest => s.round(),
            Dir::Down => s.trunc(),
            Dir::Up => s.signum() * s.abs().ceil(),
        }
    };
    if x == 0.0 {
        return Value::Number(0.0);
    }
    if d >= 0.0 {
        if d > 300.0 {
            return Value::Number(x);
        }
        let scale = 10f64.powi(d as i32);
        let s = x * scale;
        if !s.is_finite() || s.abs() >= 4.5e15 {
            return Value::Number(x);
        }
        Value::num(apply(fix15(s)) / scale + 0.0)
    } else {
        if d < -308.0 {
            return match dir {
                Dir::Up => num_err(),
                _ => Value::Number(0.0),
            };
        }
        let scale = 10f64.powi((-d) as i32);
        Value::num(apply(fix15(x / scale)) * scale + 0.0)
    }
}

/// CEILING.MATH / FLOOR.MATH(núm; [significância]; [modo]).
fn math_multiple(ev: &mut Eval, args: &[Expr], ceiling: bool) -> Value {
    arity!(args, 1, 3);
    let a = ev.eval(&args[0]);
    let s = match Eval::opt(args, 1) {
        Some(e) => ev.eval(e),
        None => Value::Number(1.0),
    };
    let mode = match Eval::opt(args, 2) {
        Some(e) => tri!(ev.number(e)),
        None => 0.0,
    };
    pair(ev, &a, &s, |n, s| {
        let s = s.abs();
        if s == 0.0 || n == 0.0 {
            return Value::Number(0.0);
        }
        let q = fix15(n / s);
        // Para negativos, o modo diferente de 0 inverte o sentido.
        let up = if n >= 0.0 || mode == 0.0 {
            ceiling
        } else {
            !ceiling
        };
        Value::num(if up { q.ceil() } else { q.floor() } * s + 0.0)
    })
}

fn gcd_lcm(ev: &mut Eval, args: &[Expr], lcm: bool) -> Value {
    arity!(args, 1, 255);
    let ns = tri!(ev.numbers(args, false));
    let mut acc: u128 = u128::from(lcm);
    for x in ns {
        let x = x.trunc();
        if !(0.0..9.007_199_254_740_992e15).contains(&x) {
            return num_err();
        }
        let x = x as u128;
        let (mut a, mut b) = (acc, x);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        acc = if !lcm {
            a
        } else if x == 0 || acc == 0 {
            0
        } else {
            match (acc / a).checked_mul(x) {
                Some(v) => v,
                None => return num_err(),
            }
        };
    }
    Value::num(acc as f64)
}

fn rand_between(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 2);
    let lo = tri!(ev.number(&args[0])).ceil();
    let hi = tri!(ev.number(&args[1])).floor();
    if lo > hi {
        return num_err();
    }
    let r = lo + (ev.ctx.random() * (hi - lo + 1.0)).floor();
    Value::num(r.min(hi))
}

fn sum_sq(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 255);
    let ns = tri!(ev.numbers(args, false));
    Value::num(ns.iter().map(|x| x * x).sum())
}

fn product(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 255);
    let ns = tri!(ev.numbers(args, false));
    if ns.is_empty() {
        return Value::Number(0.0);
    }
    Value::num(ns.iter().product())
}

/// MATRIZSOMARPRODUTO: matrizes de mesma dimensão; o que não é número
/// conta 0 e erros propagam.
fn sum_product(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 255);
    let list: Vec<Arg> = args.iter().map(|e| ev.arg(e)).collect();
    let dims = Eval::dims(&list[0]);
    if list.iter().any(|a| Eval::dims(a) != dims) {
        return Value::Error(ErrorKind::Value);
    }
    let arrays: Vec<_> = list.iter().map(|a| ev.array(a)).collect();
    // Faixas inteiras de abas diferentes podem ser cortadas de modos distintos.
    if arrays
        .iter()
        .any(|a| (a.rows, a.cols) != (arrays[0].rows, arrays[0].cols))
    {
        return ev.unsupported();
    }
    for a in &arrays {
        if let Some(Value::Error(k)) = a.data.iter().find(|v| v.is_error()) {
            return Value::Error(*k);
        }
    }
    let mut total = 0.0;
    for i in 0..arrays[0].data.len() {
        let mut p = 1.0;
        for a in &arrays {
            p *= match &a.data[i] {
                Value::Number(x) => *x,
                _ => 0.0,
            };
        }
        total += p;
    }
    Value::num(total)
}

/// SOMASES(soma; intervalo1; critério1; ...).
fn sum_ifs(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 3, 255);
    if args.len().is_multiple_of(2) {
        return Value::Error(ErrorKind::Value);
    }
    let sum = match ev.arg(&args[0]) {
        Arg::Range(r) => r,
        Arg::Value(Value::Error(k)) => return Value::Error(k),
        _ => return Value::Error(ErrorKind::Value),
    };
    let loc = ev.locale();
    let mut conds = Vec::new();
    for pair in args[1..].chunks(2) {
        let range = match ev.arg(&pair[0]) {
            Arg::Range(r) => r,
            Arg::Value(Value::Error(k)) => return Value::Error(k),
            _ => return Value::Error(ErrorKind::Value),
        };
        if (range.rows(), range.cols()) != (sum.rows(), sum.cols()) {
            return Value::Error(ErrorKind::Value);
        }
        let crit = ev.scalar(&pair[1]);
        let Some(crit) = Criteria::parse(&crit, loc) else {
            return ev.unsupported();
        };
        conds.push((range, crit));
    }
    let ctx = ev.ctx;
    // Posições relativas candidatas: as que casam com um critério que não
    // aceita vazio (só células não vazias); sem ele, as células da soma.
    let mut cands = Vec::new();
    match conds.iter().find(|(_, c)| !c.matches_empty()) {
        Some((range, crit)) => ctx.for_each(*range, &mut |row, col, v| {
            if crit.matches(&v, loc) {
                cands.push((row - range.r1, col - range.c1));
            }
            ControlFlow::Continue(())
        }),
        None => ctx.for_each(sum, &mut |row, col, _| {
            cands.push((row - sum.r1, col - sum.c1));
            ControlFlow::Continue(())
        }),
    }
    let mut total = 0.0;
    for (dr, dc) in cands {
        let all = conds
            .iter()
            .all(|(r, c)| c.matches(&ctx.value(r.sheet, r.r1 + dr, r.c1 + dc), loc));
        if !all {
            continue;
        }
        match ctx.value(sum.sheet, sum.r1 + dr, sum.c1 + dc) {
            Value::Number(x) => total += x,
            Value::Error(k) => return Value::Error(k),
            _ => {}
        }
    }
    Value::num(total)
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use crate::formula::value::{ErrorKind, Value};

    #[test]
    fn sum_rules() {
        let c = ctx(&[
            ("A1", n(1.0)),
            ("A2", t("2")),
            ("A3", b(true)),
            ("A4", n(4.0)),
        ]);
        // Em faixa, texto e lógico são ignorados; direto, convertidos.
        assert_num(&eval(&c, "SUM(A1:A4)"), 5.0);
        assert_num(&eval(&c, r#"SUM(A1,"2",TRUE)"#), 4.0);
        assert_eq!(eval(&c, r#"SUM("x")"#), err(ErrorKind::Value));
        assert_num(&eval(&c, "SUM(A:A)"), 5.0);
        assert_num(&eval(&c, "SUM(Sheet2!A1:B9)"), 0.0);
    }

    fn num(f: &str, x: f64) {
        assert_num(&eval(&ctx(&[]), f), x);
    }

    fn bad(f: &str, k: ErrorKind) {
        assert_eq!(eval(&ctx(&[]), f), err(k), "{f}");
    }

    #[test]
    fn scalars() {
        num("ABS(-3.5)", 3.5);
        num("SIGN(-9)", -1.0);
        num("SIGN(0)", 0.0);
        num("INT(-1.5)", -2.0);
        num("INT(8.9)", 8.0);
        num("SQRT(16)", 4.0);
        bad("SQRT(-1)", ErrorKind::Num);
        num("EXP(0)", 1.0);
        num("LN(1)", 0.0);
        bad("LN(0)", ErrorKind::Num);
        num("LOG10(1000)", 3.0);
        num("LOG(8,2)", 3.0);
        num("LOG(100)", 2.0);
        bad("LOG(5,1)", ErrorKind::Div0);
        bad("LOG(-1)", ErrorKind::Num);
        num("PI()", std::f64::consts::PI);
        num("DEGREES(PI())", 180.0);
        num("RADIANS(180)", std::f64::consts::PI);
        num("SIN(0)", 0.0);
        num("COS(0)", 1.0);
        num("TAN(0)", 0.0);
        num("ASIN(1)", std::f64::consts::FRAC_PI_2);
        bad("ASIN(2)", ErrorKind::Num);
        num("ACOS(1)", 0.0);
        bad("ACOS(-2)", ErrorKind::Num);
        num("ATAN(1)", std::f64::consts::FRAC_PI_4);
        num("ATAN2(1,1)", std::f64::consts::FRAC_PI_4);
        num("ATAN2(-1,0)", std::f64::consts::PI);
        bad("ATAN2(0,0)", ErrorKind::Div0);
        num("SINH(0)", 0.0);
        num("COSH(0)", 1.0);
        num("TANH(0)", 0.0);
        num("ASINH(0)", 0.0);
        num("ACOSH(1)", 0.0);
        bad("ACOSH(0.5)", ErrorKind::Num);
        num("ATANH(0)", 0.0);
        bad("ATANH(1)", ErrorKind::Num);
        bad(r#"ABS("x")"#, ErrorKind::Value);
        num(r#"ABS("-2")"#, 2.0);
        bad("ABS(1,2)", ErrorKind::Value);
    }

    #[test]
    fn rounding() {
        num("ROUND(2.675,2)", 2.68);
        num("ROUND(1.005,2)", 1.01);
        num("ROUND(-2.5,0)", -3.0);
        num("ROUND(2.5,0)", 3.0);
        num("ROUND(1234.567,-2)", 1200.0);
        num("ROUND(-1250,-2)", -1300.0);
        num("ROUND(9.87654,3.9)", 9.877);
        num("ROUNDUP(3.2,0)", 4.0);
        num("ROUNDUP(-3.2,0)", -4.0);
        num("ROUNDUP(76.9,-1)", 80.0);
        num("ROUNDUP(0.1+0.2,1)", 0.3);
        num("ROUNDDOWN(3.99,0)", 3.0);
        num("ROUNDDOWN(-3.99,1)", -3.9);
        num("ROUNDDOWN(1555,-2)", 1500.0);
        num("TRUNC(8.9)", 8.0);
        num("TRUNC(-8.9)", -8.0);
        num("TRUNC(9.87654,3)", 9.876);
        num("TRUNC(1234,-2)", 1200.0);
        num("MROUND(10,3)", 9.0);
        num("MROUND(-10,-3)", -9.0);
        num("MROUND(1.3,0.2)", 1.4);
        num("MROUND(5,0)", 0.0);
        bad("MROUND(5,-2)", ErrorKind::Num);
        num("EVEN(1.5)", 2.0);
        num("EVEN(3)", 4.0);
        num("EVEN(2)", 2.0);
        num("EVEN(-1)", -2.0);
        num("EVEN(0)", 0.0);
        num("ODD(1.5)", 3.0);
        num("ODD(3)", 3.0);
        num("ODD(2)", 3.0);
        num("ODD(-1)", -1.0);
        num("ODD(-2)", -3.0);
        num("ODD(0)", 1.0);
    }

    #[test]
    fn multiples_and_division() {
        num("MOD(3,2)", 1.0);
        num("MOD(-3,2)", 1.0);
        num("MOD(3,-2)", -1.0);
        num("MOD(-3,-2)", -1.0);
        num("MOD(4.5,2)", 0.5);
        bad("MOD(5,0)", ErrorKind::Div0);
        num("QUOTIENT(5,2)", 2.0);
        num("QUOTIENT(-5,2)", -2.0);
        bad("QUOTIENT(5,0)", ErrorKind::Div0);
        num("CEILING(2.5,1)", 3.0);
        num("CEILING(-2.5,-2)", -4.0);
        num("CEILING(-2.5,2)", -2.0);
        num("CEILING(1.5,0.1)", 1.5);
        num("CEILING(0.3,0.1)", 0.3);
        num("CEILING(5,0)", 0.0);
        bad("CEILING(2.5,-1)", ErrorKind::Num);
        num("FLOOR(3.7,2)", 2.0);
        num("FLOOR(-2.5,-2)", -2.0);
        num("FLOOR(-2.5,2)", -4.0);
        num("FLOOR(0.6,0.2)", 0.6);
        bad("FLOOR(3.7,-2)", ErrorKind::Num);
        bad("FLOOR(3.7,0)", ErrorKind::Div0);
        num("FLOOR(0,0)", 0.0);
        num("CEILING.MATH(24.3,5)", 25.0);
        num("CEILING.MATH(6.7)", 7.0);
        num("CEILING.MATH(-8.1,2)", -8.0);
        num("CEILING.MATH(-5.5,2,-1)", -6.0);
        num("CEILING.MATH(5,-2)", 6.0);
        num("FLOOR.MATH(24.3,5)", 20.0);
        num("FLOOR.MATH(6.7)", 6.0);
        num("FLOOR.MATH(-8.1,2)", -10.0);
        num("FLOOR.MATH(-5.5,2,-1)", -4.0);
        num("FLOOR.MATH(5,0)", 0.0);
    }

    #[test]
    fn combinatorics() {
        num("FACT(5)", 120.0);
        num("FACT(0)", 1.0);
        num("FACT(5.9)", 120.0);
        bad("FACT(-1)", ErrorKind::Num);
        bad("FACT(171)", ErrorKind::Num);
        num("FACT(170)", 7.257415615307994e306);
        num("COMBIN(8,2)", 28.0);
        num("COMBIN(8.9,2.9)", 28.0);
        num("COMBIN(52,5)", 2_598_960.0);
        bad("COMBIN(2,8)", ErrorKind::Num);
        bad("COMBIN(-1,0)", ErrorKind::Num);
        num("GCD(24,36)", 12.0);
        num("GCD(5,0)", 5.0);
        num("GCD(0,0)", 0.0);
        num("GCD(7,13,21)", 1.0);
        bad("GCD(-1,2)", ErrorKind::Num);
        num("LCM(4,6)", 12.0);
        num("LCM(5,2,3)", 30.0);
        num("LCM(0,3)", 0.0);
        bad("LCM(-1,2)", ErrorKind::Num);
        num("POWER(2,10)", 1024.0);
        bad("POWER(0,0)", ErrorKind::Num);
        bad("POWER(0,-1)", ErrorKind::Div0);
    }

    #[test]
    fn random() {
        let c = ctx(&[]);
        for _ in 0..50 {
            let Value::Number(x) = eval(&c, "RAND()") else {
                panic!("RAND")
            };
            assert!((0.0..1.0).contains(&x));
            let Value::Number(y) = eval(&c, "RANDBETWEEN(3,5)") else {
                panic!("RANDBETWEEN")
            };
            assert!([3.0, 4.0, 5.0].contains(&y));
        }
        bad("RANDBETWEEN(5,3)", ErrorKind::Num);
        num("RANDBETWEEN(7,7)", 7.0);
        bad("RAND(1)", ErrorKind::Value);
    }

    #[test]
    fn aggregates() {
        let c = ctx(&[
            ("A1", n(1.0)),
            ("A2", n(2.0)),
            ("A3", n(3.0)),
            ("B1", n(4.0)),
            ("B2", t("x")),
            ("B3", n(6.0)),
            ("C1", n(1.0)),
            ("C2", n(2.0)),
            ("D1", err(ErrorKind::NA)),
        ]);
        assert_num(&eval(&c, "SUMSQ(A1:A3)"), 14.0);
        assert_num(&eval(&c, r#"SUMSQ(A1:A3,"2")"#), 18.0);
        assert_num(&eval(&c, "PRODUCT(A1:A3,2)"), 12.0);
        assert_num(&eval(&c, "PRODUCT(E1:E3)"), 0.0);
        assert_eq!(eval(&c, "PRODUCT(D1,A1)"), err(ErrorKind::NA));
        assert_num(&eval(&c, "SUMPRODUCT(A1:A3,B1:B3)"), 22.0);
        assert_num(&eval(&c, "SUMPRODUCT(A1:A3)"), 6.0);
        assert_num(&eval(&c, "SUMPRODUCT(A1:A3*2)"), 12.0);
        assert_num(&eval(&c, "SUMPRODUCT(ABS(A1:A3-2))"), 2.0);
        assert_num(&eval(&c, "SUMPRODUCT((A1:A3>1)*A1:A3)"), 5.0);
        assert_num(&eval(&c, "SUMPRODUCT({1,2,3},{4,5,6})"), 32.0);
        assert_eq!(eval(&c, "SUMPRODUCT(A1:A3,C1:C2)"), err(ErrorKind::Value));
        assert_eq!(eval(&c, "SUMPRODUCT(D1:D2,C1:C2)"), err(ErrorKind::NA));
    }

    #[test]
    fn sum_ifs() {
        let c = ctx(&[
            ("A1", t("a")),
            ("A2", t("b")),
            ("A3", t("a")),
            ("A4", t("a")),
            ("B1", n(1.0)),
            ("B2", n(5.0)),
            ("B3", n(10.0)),
            ("B4", n(20.0)),
            ("C1", n(1.0)),
            ("C2", n(1.0)),
            ("C3", n(2.0)),
            ("C4", n(2.0)),
            ("D1", n(100.0)),
            ("D2", n(200.0)),
            ("D3", n(300.0)),
            ("D4", err(ErrorKind::NA)),
        ]);
        assert_num(&eval(&c, r#"SUMIFS(B1:B4,A1:A4,"a")"#), 31.0);
        assert_num(&eval(&c, r#"SUMIFS(B1:B4,A1:A4,"a",C1:C4,2)"#), 30.0);
        assert_num(&eval(&c, r#"SUMIFS(B1:B4,A1:A4,"a",C1:C4,">1")"#), 30.0);
        assert_num(&eval(&c, r#"SUMIFS(B1:B4,A1:A4,"z")"#), 0.0);
        assert_num(&eval(&c, r#"SUMIFS(B:B,A:A,"a")"#), 31.0);
        assert_num(&eval(&c, r#"SUMIFS(B1:B4,E1:E4,"")"#), 36.0);
        assert_eq!(
            eval(&c, r#"SUMIFS(B1:B4,A1:A3,"a")"#),
            err(ErrorKind::Value)
        );
        assert_eq!(eval(&c, r#"SUMIFS(D1:D4,A1:A4,"a")"#), err(ErrorKind::NA));
        assert_num(&eval(&c, r#"SUMIFS(D1:D4,A1:A4,"b")"#), 200.0);
        assert_eq!(eval(&c, "SUMIFS(B1:B4,A1:A4)"), err(ErrorKind::Value));
    }

    #[test]
    fn sum_if() {
        let c = ctx(&[
            ("A1", t("a")),
            ("A2", t("b")),
            ("A3", t("a")),
            ("B1", n(1.0)),
            ("B2", n(2.0)),
            ("B3", n(3.0)),
            ("B4", n(9.0)),
        ]);
        assert_num(&eval(&c, r#"SUMIF(A1:A4,"a",B1:B4)"#), 4.0);
        assert_num(&eval(&c, r#"SUMIF(A1:A4,"",B1:B4)"#), 9.0);
        assert_num(&eval(&c, r#"SUMIF(B1:B4,">1")"#), 14.0);
        assert_num(&eval(&c, r#"SUMIF(A1:A4,"a",B1)"#), 4.0);
    }
}
