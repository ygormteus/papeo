//! Funções financeiras: EFFECT, FV, IPMT, IRR, NOMINAL, NPER, NPV, PMT,
//! PPMT, PV, RATE, SLN. `tipo` 0 = pagamento no fim do período, diferente de
//! 0 = no início.

use std::ops::ControlFlow;

use super::date::{Fail, R};
use crate::formula::ast::Expr;
use crate::formula::eval::Eval;
use crate::formula::value::{ErrorKind, Value};

const NUM: Fail = Fail::K(ErrorKind::Num);
const VALUE: Fail = Fail::K(ErrorKind::Value);

pub(super) fn call(ev: &mut Eval, name: &str, args: &[Expr]) -> Option<Value> {
    let r = match name {
        "EFFECT" => rate_conv(ev, args, true),
        "NOMINAL" => rate_conv(ev, args, false),
        "FV" => fv(ev, args),
        "IPMT" => ipmt(ev, args, false),
        "PPMT" => ipmt(ev, args, true),
        "IRR" => irr(ev, args),
        "NPER" => nper(ev, args),
        "NPV" => npv(ev, args),
        "PMT" => pmt(ev, args),
        "PV" => pv(ev, args),
        "RATE" => rate(ev, args),
        "SLN" => sln(ev, args),
        _ => return None,
    };
    Some(match r {
        Ok(v) => v,
        Err(Fail::K(k)) => Value::Error(k),
        Err(Fail::Unsup) => ev.unsupported(),
    })
}

fn arity(args: &[Expr], min: usize, max: usize) -> R<()> {
    if (min..=max).contains(&args.len()) {
        Ok(())
    } else {
        Err(VALUE)
    }
}

/// Número do argumento `i`, ou `default` se omitido.
fn num_or(ev: &mut Eval, args: &[Expr], i: usize, default: f64) -> R<f64> {
    match Eval::opt(args, i) {
        Some(e) => Ok(ev.number(e)?),
        None => Ok(default),
    }
}

/// Tipo de pagamento: qualquer valor diferente de 0 vale 1.
fn kind(ev: &mut Eval, args: &[Expr], i: usize) -> R<f64> {
    Ok(f64::from(u8::from(num_or(ev, args, i, 0.0)? != 0.0)))
}

/// Resultado numérico; `-0` vira `0`.
fn out(x: f64) -> R<Value> {
    Ok(Value::num(x + 0.0))
}

// ---- Fórmulas ----

fn fv_calc(r: f64, n: f64, pmt: f64, pv: f64, t: f64) -> f64 {
    if r == 0.0 {
        return -(pv + pmt * n);
    }
    let g = (1.0 + r).powf(n);
    -(pv * g + pmt * (1.0 + r * t) * (g - 1.0) / r)
}

fn pv_calc(r: f64, n: f64, pmt: f64, fv: f64, t: f64) -> f64 {
    if r == 0.0 {
        return -(fv + pmt * n);
    }
    let g = (1.0 + r).powf(n);
    -(fv + pmt * (1.0 + r * t) * (g - 1.0) / r) / g
}

fn pmt_calc(r: f64, n: f64, pv: f64, fv: f64, t: f64) -> R<f64> {
    if n == 0.0 {
        // O Excel dá erro, mas não confirmado qual: não arrisca.
        return Err(Fail::Unsup);
    }
    if r == 0.0 {
        return Ok(-(pv + fv) / n);
    }
    let g = (1.0 + r).powf(n);
    Ok(-(pv * g + fv) * r / ((1.0 + r * t) * (g - 1.0)))
}

// ---- Funções ----

fn fv(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 3, 5)?;
    let r = ev.number(&args[0])?;
    let n = ev.number(&args[1])?;
    let pmt = ev.number(&args[2])?;
    let pv = num_or(ev, args, 3, 0.0)?;
    let t = kind(ev, args, 4)?;
    out(fv_calc(r, n, pmt, pv, t))
}

fn pv(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 3, 5)?;
    let r = ev.number(&args[0])?;
    let n = ev.number(&args[1])?;
    let pmt = ev.number(&args[2])?;
    let fv = num_or(ev, args, 3, 0.0)?;
    let t = kind(ev, args, 4)?;
    out(pv_calc(r, n, pmt, fv, t))
}

fn pmt(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 3, 5)?;
    let r = ev.number(&args[0])?;
    let n = ev.number(&args[1])?;
    let pv = ev.number(&args[2])?;
    let fv = num_or(ev, args, 3, 0.0)?;
    let t = kind(ev, args, 4)?;
    out(pmt_calc(r, n, pv, fv, t)?)
}

/// IPMT e PPMT (`principal`).
fn ipmt(ev: &mut Eval, args: &[Expr], principal: bool) -> R<Value> {
    arity(args, 4, 6)?;
    let r = ev.number(&args[0])?;
    let per = ev.number(&args[1])?;
    let n = ev.number(&args[2])?;
    let pv = ev.number(&args[3])?;
    let fv = num_or(ev, args, 4, 0.0)?;
    let t = kind(ev, args, 5)?;
    if per.fract() != 0.0 {
        // Período fracionário: comportamento do Excel não confirmado.
        return Err(Fail::Unsup);
    }
    if per < 1.0 || per > n {
        return Err(NUM);
    }
    let pmt = pmt_calc(r, n, pv, fv, t)?;
    let interest = if per == 1.0 {
        if t > 0.0 {
            0.0
        } else {
            -pv * r
        }
    } else if t > 0.0 {
        (fv_calc(r, per - 2.0, pmt, pv, 1.0) - pmt) * r
    } else {
        fv_calc(r, per - 1.0, pmt, pv, 0.0) * r
    };
    out(if principal { pmt - interest } else { interest })
}

fn nper(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 3, 5)?;
    let r = ev.number(&args[0])?;
    let pmt = ev.number(&args[1])?;
    let pv = ev.number(&args[2])?;
    let fv = num_or(ev, args, 3, 0.0)?;
    let t = kind(ev, args, 4)?;
    if r == 0.0 {
        if pmt == 0.0 {
            return Err(Fail::Unsup);
        }
        return out(-(pv + fv) / pmt);
    }
    let z = pmt * (1.0 + r * t) / r;
    let (a, b) = (z - fv, pv + z);
    if b == 0.0 || a / b <= 0.0 || 1.0 + r <= 0.0 {
        return Err(NUM);
    }
    out((a / b).ln() / (1.0 + r).ln())
}

/// Soma de pv·(1+r)^n + pmt·(1+r·t)·((1+r)^n − 1)/r + fv e sua derivada.
fn rate_fn(r: f64, n: f64, pmt: f64, pv: f64, fv: f64, t: f64) -> (f64, f64) {
    if r == 0.0 {
        return (
            pv + pmt * n + fv,
            pv * n + pmt * (t * n + n * (n - 1.0) / 2.0),
        );
    }
    let g = (1.0 + r).powf(n);
    let dg = n * (1.0 + r).powf(n - 1.0);
    let f = pv * g + pmt * (1.0 + r * t) * (g - 1.0) / r + fv;
    let df = pv * dg + pmt * (t * (g - 1.0) / r + (1.0 + r * t) * (dg * r - (g - 1.0)) / (r * r));
    (f, df)
}

fn rate(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 3, 6)?;
    let n = ev.number(&args[0])?;
    let pmt = ev.number(&args[1])?;
    let pv = ev.number(&args[2])?;
    let fv = num_or(ev, args, 3, 0.0)?;
    let t = kind(ev, args, 4)?;
    let mut r = num_or(ev, args, 5, 0.1)?;
    if n <= 0.0 {
        return Err(NUM);
    }
    for _ in 0..20 {
        if r <= -1.0 {
            return Err(NUM);
        }
        let (f, df) = rate_fn(r, n, pmt, pv, fv, t);
        if df == 0.0 || !df.is_finite() || !f.is_finite() {
            return Err(NUM);
        }
        let next = r - f / df;
        if (next - r).abs() < 1e-7 {
            return out(next);
        }
        r = next;
    }
    Err(NUM)
}

fn irr(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 1, 2)?;
    let arg = ev.arg(&args[0]);
    let mut vals = Vec::new();
    let mut fail = None;
    ev.each(&arg, &mut |v, _| {
        match v {
            Value::Number(x) => vals.push(*x),
            Value::Error(k) => {
                fail = Some(*k);
                return ControlFlow::Break(());
            }
            _ => {}
        }
        ControlFlow::Continue(())
    });
    if let Some(k) = fail {
        return Err(Fail::K(k));
    }
    let mut r = num_or(ev, args, 1, 0.1)?;
    if !vals.iter().any(|v| *v > 0.0) || !vals.iter().any(|v| *v < 0.0) {
        return Err(NUM);
    }
    for _ in 0..20 {
        if r <= -1.0 {
            return Err(NUM);
        }
        let (mut f, mut df) = (0.0, 0.0);
        for (i, v) in vals.iter().enumerate() {
            let p = (1.0 + r).powi(i as i32);
            f += v / p;
            df -= i as f64 * v / (p * (1.0 + r));
        }
        if df == 0.0 || !df.is_finite() || !f.is_finite() {
            return Err(NUM);
        }
        let next = r - f / df;
        if (next - r).abs() < 1e-7 {
            return out(next);
        }
        r = next;
    }
    Err(NUM)
}

fn npv(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 2, 255)?;
    let r = ev.number(&args[0])?;
    let vals = ev.numbers(&args[1..], false)?;
    if r == -1.0 {
        return Err(Fail::K(ErrorKind::Div0));
    }
    let mut total = 0.0;
    for (i, v) in vals.iter().enumerate() {
        total += v / (1.0 + r).powi(i as i32 + 1);
    }
    out(total)
}

/// EFFECT (`effect`) e NOMINAL.
fn rate_conv(ev: &mut Eval, args: &[Expr], effect: bool) -> R<Value> {
    arity(args, 2, 2)?;
    let r = ev.number(&args[0])?;
    let n = ev.int(&args[1])?;
    if r <= 0.0 || n < 1.0 {
        return Err(NUM);
    }
    out(if effect {
        (1.0 + r / n).powf(n) - 1.0
    } else {
        n * ((1.0 + r).powf(1.0 / n) - 1.0)
    })
}

fn sln(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 3, 3)?;
    let cost = ev.number(&args[0])?;
    let salvage = ev.number(&args[1])?;
    let life = ev.number(&args[2])?;
    if life == 0.0 {
        return Err(Fail::K(ErrorKind::Div0));
    }
    out((cost - salvage) / life)
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    fn e(f: &str) -> Value {
        eval(&ctx(&[]), f)
    }

    #[track_caller]
    fn near(v: Value, x: f64, tol: f64) {
        match v {
            Value::Number(y) => assert!((y - x).abs() <= tol, "esperado {x}, veio {y}"),
            other => panic!("esperado {x}, veio {other:?}"),
        }
    }

    #[test]
    fn pmt_pv_fv() {
        near(e("PMT(0.08/12,10,10000)"), -1037.0320893, 1e-6);
        near(e("PMT(0,10,1000)"), -100.0, 1e-9);
        near(e("PMT(0.01,12,1000,0,1)"), -87.9, 0.1);
        near(e("FV(0.06/12,10,-200,-500,1)"), 2581.4033740601, 1e-6);
        near(e("FV(0,10,-100)"), 1000.0, 1e-9);
        near(e("PV(0.08/12,240,500)"), -59777.14585118777, 1e-6);
        near(e("PV(0,10,-100,-50)"), 1050.0, 1e-9);
        assert_eq!(try_eval(&ctx(&[]), "PMT(0.01,0,1000)"), None);
        assert_eq!(e("PMT(0.01,10)"), err(ErrorKind::Value));
        assert_eq!(e("FV(\"x\",10,1)"), err(ErrorKind::Value));
    }

    #[test]
    fn nper_rate() {
        near(
            e("NPER(0.12/12,-100,-1000,10000,1)"),
            59.6738656742946,
            1e-8,
        );
        near(e("NPER(0.01,-100,1000)"), 10.5886, 1e-4);
        near(e("NPER(0,-100,1000)"), 10.0, 1e-9);
        assert_eq!(e("NPER(0.01,-10,1000)"), err(ErrorKind::Num));
        near(e("RATE(48,-200,8000)"), 0.007701472488, 1e-8);
        near(e("RATE(10,0,-100,200)"), 0.0717734625, 1e-8);
        assert_eq!(e("RATE(0,-200,8000)"), err(ErrorKind::Num));
        assert_eq!(e("RATE(10,100,100)"), err(ErrorKind::Num));
    }

    #[test]
    fn ipmt_ppmt() {
        near(e("IPMT(0.1/12,1,36,8000)"), -66.66666667, 1e-6);
        near(e("PPMT(0.1,1,2,2000)"), -952.3809524, 1e-6);
        near(e("PPMT(0.1,2,2,2000)"), -1047.619048, 1e-6);
        near(e("IPMT(0.1,2,2,2000)"), -104.7619048, 1e-6);
        near(e("IPMT(0.1,1,2,2000,0,1)"), 0.0, 1e-12);
        assert_eq!(e("IPMT(0.1,3,2,2000)"), err(ErrorKind::Num));
        assert_eq!(e("PPMT(0.1,0,2,2000)"), err(ErrorKind::Num));
        near(e("IPMT(0,1,10,1000)"), 0.0, 1e-12);
    }

    #[test]
    fn npv_irr() {
        near(e("NPV(0.1,-10000,3000,4200,6800)"), 1188.4434, 1e-3);
        assert_eq!(e("NPV(-1,1,2)"), err(ErrorKind::Div0));
        let c = ctx(&[
            ("A1", n(-70000.0)),
            ("A2", n(12000.0)),
            ("A3", t("x")),
            ("A4", n(15000.0)),
            ("A5", n(18000.0)),
            ("A6", n(21000.0)),
            ("A7", n(26000.0)),
        ]);
        near(
            eval(&c, "NPV(0.1,A1:A7)"),
            eval_npv(
                &[-70000.0, 12000.0, 15000.0, 18000.0, 21000.0, 26000.0],
                0.1,
            ),
            1e-6,
        );
        near(eval(&c, "IRR(A1:A7)"), 0.0866309480365, 1e-7);
        near(eval(&c, "IRR(A1:A6)"), -0.0212448482734, 1e-7);
        near(e("IRR({-100,110})"), 0.1, 1e-7);
        assert_eq!(e("IRR({100,110})"), err(ErrorKind::Num));
        assert_eq!(e("IRR({-100})"), err(ErrorKind::Num));
        let c = ctx(&[("A1", n(-1.0)), ("A2", err(ErrorKind::NA)), ("A3", n(2.0))]);
        assert_eq!(eval(&c, "IRR(A1:A3)"), err(ErrorKind::NA));
    }

    fn eval_npv(v: &[f64], r: f64) -> f64 {
        v.iter()
            .enumerate()
            .map(|(i, x)| x / (1.0 + r).powi(i as i32 + 1))
            .sum()
    }

    #[test]
    fn rates_and_depreciation() {
        near(e("EFFECT(0.0525,4)"), 0.0535426673, 1e-8);
        near(e("NOMINAL(0.053543,4)"), 0.0525000, 1e-6);
        assert_eq!(e("EFFECT(0,4)"), err(ErrorKind::Num));
        assert_eq!(e("EFFECT(0.05,0.5)"), err(ErrorKind::Num));
        assert_eq!(e("NOMINAL(-0.05,4)"), err(ErrorKind::Num));
        near(e("EFFECT(0.0525,4.9)"), 0.0535426673, 1e-8);
        assert_eq!(e("SLN(30000,7500,10)"), n(2250.0));
        assert_eq!(e("SLN(30000,7500,0)"), err(ErrorKind::Div0));
    }
}
