//! Estatística: médias, contagens, ordem, dispersão, SUBTOTAL e AGGREGATE.

use std::collections::HashMap;
use std::ops::ControlFlow;

use super::{arity, tri, Criteria};
use crate::formula::ast::Expr;
use crate::formula::eval::{parse_number, Arg, Eval, Range, MAX_ARRAY_CELLS};
use crate::formula::value::{ErrorKind, Value};
use crate::xml::{MAX_COL, MAX_ROW};

pub(super) fn call(ev: &mut Eval, name: &str, args: &[Expr]) -> Option<Value> {
    Some(match name {
        "AVERAGE" => average(ev, args, false),
        "AVERAGEA" => average(ev, args, true),
        "AVERAGEIF" => average_if(ev, args),
        "AVERAGEIFS" => ifs_numbers(ev, args, Agg::Average),
        "MAXIFS" => ifs_numbers(ev, args, Agg::Max),
        "MINIFS" => ifs_numbers(ev, args, Agg::Min),
        "CORREL" => correl(ev, args),
        "COUNT" => count(ev, args),
        "COUNTA" => count_a(ev, args),
        "COUNTBLANK" => count_blank(ev, args),
        "COUNTIF" => count_if(ev, args),
        "COUNTIFS" => count_ifs(ev, args),
        "LARGE" => kth(ev, args, true),
        "SMALL" => kth(ev, args, false),
        "MAX" => extreme(ev, args, false, true),
        "MAXA" => extreme(ev, args, true, true),
        "MIN" => extreme(ev, args, false, false),
        "MINA" => extreme(ev, args, true, false),
        "MEDIAN" => median_fn(ev, args),
        "MODE" | "MODE.SNGL" => mode_fn(ev, args),
        "PERCENTILE" | "PERCENTILE.INC" => percentile_fn(ev, args, false),
        "QUARTILE" | "QUARTILE.INC" => quartile_fn(ev, args),
        "RANK" | "RANK.EQ" => rank(ev, args),
        "STDEV" | "STDEV.S" => dispersion(ev, args, true, true),
        "STDEV.P" | "STDEVP" => dispersion(ev, args, false, true),
        "VAR" | "VAR.S" => dispersion(ev, args, true, false),
        "VAR.P" | "VARP" => dispersion(ev, args, false, false),
        "SUBTOTAL" => subtotal(ev, args),
        "AGGREGATE" => aggregate(ev, args),
        _ => return None,
    })
}

// ---- Cálculos sobre números ----

fn mean(ns: &[f64]) -> f64 {
    ns.iter().sum::<f64>() / ns.len() as f64
}

/// Variância em duas passadas. `None`: poucos valores (`#DIV/0!`).
fn variance(ns: &[f64], sample: bool) -> Option<f64> {
    let n = ns.len();
    if n < if sample { 2 } else { 1 } {
        return None;
    }
    let m = mean(ns);
    let ss: f64 = ns.iter().map(|x| (x - m) * (x - m)).sum();
    Some(ss / (if sample { n - 1 } else { n }) as f64)
}

fn dispersion_value(ns: &[f64], sample: bool, root: bool) -> Value {
    match variance(ns, sample) {
        Some(v) => Value::num(if root { v.sqrt() } else { v }),
        None => Value::Error(ErrorKind::Div0),
    }
}

fn sorted(mut ns: Vec<f64>) -> Vec<f64> {
    ns.sort_by(f64::total_cmp);
    ns
}

fn median(ns: Vec<f64>) -> Value {
    if ns.is_empty() {
        return Value::Error(ErrorKind::Num);
    }
    let s = sorted(ns);
    let n = s.len();
    if n % 2 == 1 {
        Value::num(s[n / 2])
    } else {
        Value::num((s[n / 2 - 1] + s[n / 2]) / 2.0)
    }
}

/// Valor mais frequente (o primeiro a aparecer, em empate); sem repetição, `#N/A`.
fn mode(ns: &[f64]) -> Value {
    let mut seen: HashMap<u64, (usize, usize)> = HashMap::new();
    for (i, x) in ns.iter().enumerate() {
        // `-0` e `0` são o mesmo número.
        seen.entry((x + 0.0).to_bits()).or_insert((0, i)).0 += 1;
    }
    let best = seen
        .iter()
        .filter(|(_, (c, _))| *c >= 2)
        .max_by(|a, b| a.1 .0.cmp(&b.1 .0).then(b.1 .1.cmp(&a.1 .1)));
    match best {
        Some((bits, _)) => Value::num(f64::from_bits(*bits)),
        None => Value::Error(ErrorKind::NA),
    }
}

/// Percentil `k` (0..1). Inclusivo: posição `k(n-1)`; exclusivo: `k(n+1)`.
fn percentile(ns: Vec<f64>, k: f64, exclusive: bool) -> Value {
    let n = ns.len();
    if n == 0 {
        return Value::Error(ErrorKind::Num);
    }
    let s = sorted(ns);
    let pos = if exclusive {
        let p = k * (n as f64 + 1.0);
        if !(1.0..=n as f64).contains(&p) {
            return Value::Error(ErrorKind::Num);
        }
        p - 1.0
    } else {
        if !(0.0..=1.0).contains(&k) {
            return Value::Error(ErrorKind::Num);
        }
        k * (n as f64 - 1.0)
    };
    let lo = pos.floor();
    let i = lo as usize;
    if i + 1 >= n {
        return Value::num(s[n - 1]);
    }
    Value::num(s[i] + (pos - lo) * (s[i + 1] - s[i]))
}

/// Quartil (`q` truncado) como percentil `q/4`.
fn quartile(ns: Vec<f64>, q: f64, exclusive: bool) -> Value {
    let q = q.trunc();
    let (lo, hi) = if exclusive { (1.0, 3.0) } else { (0.0, 4.0) };
    if !(lo..=hi).contains(&q) {
        return Value::Error(ErrorKind::Num);
    }
    percentile(ns, q / 4.0, exclusive)
}

/// `k`-ésimo maior/menor. `None`: `k` fracionário (o arredondamento do Excel
/// não foi conferido).
fn order_stat(ns: Vec<f64>, k: f64, large: bool) -> Option<Value> {
    if k.fract() != 0.0 {
        return None;
    }
    let n = ns.len();
    if n == 0 || k < 1.0 || k > n as f64 {
        return Some(Value::Error(ErrorKind::Num));
    }
    let s = sorted(ns);
    let i = k as usize - 1;
    Some(Value::num(if large { s[n - 1 - i] } else { s[i] }))
}

// ---- Médias, extremos, dispersão ----

fn average(ev: &mut Eval, args: &[Expr], a_mode: bool) -> Value {
    arity!(args, 1, 255);
    let ns = tri!(ev.numbers(args, a_mode));
    if ns.is_empty() {
        return Value::Error(ErrorKind::Div0);
    }
    Value::num(mean(&ns))
}

fn extreme(ev: &mut Eval, args: &[Expr], a_mode: bool, max: bool) -> Value {
    arity!(args, 1, 255);
    let ns = tri!(ev.numbers(args, a_mode));
    let v = ns
        .into_iter()
        .reduce(|a, b| if max { a.max(b) } else { a.min(b) });
    Value::num(v.unwrap_or(0.0))
}

fn median_fn(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 255);
    median(tri!(ev.numbers(args, false)))
}

fn mode_fn(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 255);
    mode(&tri!(ev.numbers(args, false)))
}

fn dispersion(ev: &mut Eval, args: &[Expr], sample: bool, root: bool) -> Value {
    arity!(args, 1, 255);
    let ns = tri!(ev.numbers(args, false));
    dispersion_value(&ns, sample, root)
}

fn kth(ev: &mut Eval, args: &[Expr], large: bool) -> Value {
    arity!(args, 2, 2);
    let ns = tri!(ev.numbers(&args[..1], false));
    let k = tri!(ev.number(&args[1]));
    match order_stat(ns, k, large) {
        Some(v) => v,
        None => ev.unsupported(),
    }
}

fn percentile_fn(ev: &mut Eval, args: &[Expr], exclusive: bool) -> Value {
    arity!(args, 2, 2);
    let ns = tri!(ev.numbers(&args[..1], false));
    let k = tri!(ev.number(&args[1]));
    percentile(ns, k, exclusive)
}

fn quartile_fn(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 2);
    let ns = tri!(ev.numbers(&args[..1], false));
    let q = tri!(ev.number(&args[1]));
    quartile(ns, q, false)
}

/// POSIÇÃO(número; ref; [ordem]). Erros dentro de `ref` ficam sem calcular.
fn rank(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 3);
    let x = tri!(ev.number(&args[0]));
    let arg = ev.arg(&args[1]);
    let list = match &arg {
        Arg::Range(_) | Arg::Value(Value::Array(_)) => arg.clone(),
        Arg::Value(Value::Error(k)) => return Value::Error(*k),
        _ => return Value::Error(ErrorKind::Value),
    };
    let ascending = match Eval::opt(args, 2) {
        Some(e) => tri!(ev.number(e)) != 0.0,
        None => false,
    };
    let g = gather(ev, &[list], false);
    if g.err.is_some() {
        return ev.unsupported();
    }
    if !g.nums.contains(&x) {
        return Value::Error(ErrorKind::NA);
    }
    let ahead = g
        .nums
        .iter()
        .filter(|v| if ascending { **v < x } else { **v > x })
        .count();
    Value::num((ahead + 1) as f64)
}

/// CORREL: pares em que os dois lados são números.
fn correl(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 2);
    let a = ev.arg(&args[0]);
    let b = ev.arg(&args[1]);
    let (da, db) = (Eval::dims(&a), Eval::dims(&b));
    if da != db {
        // Mesma quantidade com formas diferentes: não conferido.
        return if da.0 * da.1 == db.0 * db.1 {
            ev.unsupported()
        } else {
            Value::Error(ErrorKind::NA)
        };
    }
    let xa = ev.array(&a);
    let ya = ev.array(&b);
    if xa.data.len() != ya.data.len() {
        return Value::Error(ErrorKind::NA);
    }
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    let mut errs: Vec<ErrorKind> = Vec::new();
    for (p, q) in xa.data.iter().zip(&ya.data) {
        for v in [p, q] {
            if let Value::Error(k) = v {
                if !errs.contains(k) {
                    errs.push(*k);
                }
            }
        }
        if let (Value::Number(x), Value::Number(y)) = (p, q) {
            xs.push(*x);
            ys.push(*y);
        }
    }
    match errs.as_slice() {
        [] => {}
        [k] => return Value::Error(*k),
        // Qual erro vence com dois diferentes: não conferido.
        _ => return ev.unsupported(),
    }
    if xs.len() < 2 {
        return Value::Error(ErrorKind::Div0);
    }
    // Valores todos iguais: desvio zero (evita resíduo de ponto flutuante).
    if xs.iter().all(|x| *x == xs[0]) || ys.iter().all(|y| *y == ys[0]) {
        return Value::Error(ErrorKind::Div0);
    }
    let (mx, my) = (mean(&xs), mean(&ys));
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (x, y) in xs.iter().zip(&ys) {
        sxy += (x - mx) * (y - my);
        sxx += (x - mx) * (x - mx);
        syy += (y - my) * (y - my);
    }
    if sxx == 0.0 || syy == 0.0 {
        return Value::Error(ErrorKind::Div0);
    }
    Value::num(sxy / (sxx * syy).sqrt())
}

// ---- Contagens ----

fn count(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 255);
    let loc = ev.locale();
    let mut total = 0usize;
    for e in args {
        if matches!(e, Expr::Missing) {
            total += 1;
            continue;
        }
        let arg = ev.arg(e);
        ev.each(&arg, &mut |v, from_ref| {
            match v {
                Value::Number(_) => total += 1,
                Value::Bool(_) if !from_ref => total += 1,
                Value::Text(s) if !from_ref && parse_number(s, loc).is_some() => total += 1,
                _ => {}
            }
            ControlFlow::Continue(())
        });
    }
    Value::num(total as f64)
}

fn count_a(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 255);
    let mut total = 0usize;
    for e in args {
        if matches!(e, Expr::Missing) {
            total += 1;
            continue;
        }
        let arg = ev.arg(e);
        ev.each(&arg, &mut |v, _| {
            if !matches!(v, Value::Empty) {
                total += 1;
            }
            ControlFlow::Continue(())
        });
    }
    Value::num(total as f64)
}

/// Vazias e texto vazio. Numa faixa, as células fora das visitadas contam.
fn count_blank(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 1);
    match ev.arg(&args[0]) {
        Arg::Range(r) => {
            let total = u64::from(r.rows()) * u64::from(r.cols());
            let mut filled = 0u64;
            ev.ctx.for_each(r, &mut |_, _, v| {
                let blank = match &v {
                    Value::Empty => true,
                    Value::Text(s) => s.is_empty(),
                    _ => false,
                };
                if !blank {
                    filled += 1;
                }
                ControlFlow::Continue(())
            });
            Value::num((total - filled) as f64)
        }
        Arg::Value(Value::Array(a)) => {
            let n = a
                .data
                .iter()
                .filter(|v| match v {
                    Value::Empty => true,
                    Value::Text(s) => s.is_empty(),
                    _ => false,
                })
                .count();
            Value::num(n as f64)
        }
        Arg::Value(Value::Error(k)) => Value::Error(k),
        Arg::Value(_) => Value::Error(ErrorKind::Value),
    }
}

// ---- Funções com critério ----

struct Cond {
    range: Range,
    crit: Criteria,
}

/// Pares (faixa; critério). Faixas de tamanhos diferentes dão `#VALUE!`;
/// critério vazio, não calculada.
fn conditions(ev: &mut Eval, args: &[Expr]) -> Result<Vec<Cond>, Value> {
    let loc = ev.locale();
    let mut conds: Vec<Cond> = Vec::new();
    for pair in args.chunks(2) {
        let range = match ev.arg(&pair[0]) {
            Arg::Range(r) => r,
            Arg::Value(Value::Error(k)) => return Err(Value::Error(k)),
            Arg::Value(_) => return Err(Value::Error(ErrorKind::Value)),
        };
        let crit = ev.scalar(&pair[1]);
        let Some(crit) = Criteria::parse(&crit, loc) else {
            return Err(ev.unsupported());
        };
        conds.push(Cond { range, crit });
    }
    let (rows, cols) = (conds[0].range.rows(), conds[0].range.cols());
    if conds
        .iter()
        .any(|c| c.range.rows() != rows || c.range.cols() != cols)
    {
        return Err(Value::Error(ErrorKind::Value));
    }
    Ok(conds)
}

/// Posições relativas (linha, coluna) em que todas as condições casam.
/// Parte das células não vazias de uma condição que não aceita vazio; se
/// todas aceitam, percorre a faixa inteira (até o limite de matriz).
fn positions(ev: &mut Eval, conds: &[Cond]) -> Result<Vec<(u32, u32)>, Value> {
    let loc = ev.locale();
    let ctx = ev.ctx;
    let seed = conds.iter().position(|c| !c.crit.matches_empty());
    let mut out: Vec<(u32, u32)> = Vec::new();
    match seed {
        Some(i) => {
            let c = &conds[i];
            ctx.for_each(c.range, &mut |row, col, v| {
                if c.crit.matches(&v, loc) {
                    out.push((row - c.range.r1, col - c.range.c1));
                }
                ControlFlow::Continue(())
            });
        }
        None => {
            let (rows, cols) = (conds[0].range.rows(), conds[0].range.cols());
            if (rows as usize).saturating_mul(cols as usize) > MAX_ARRAY_CELLS {
                return Err(ev.unsupported());
            }
            for dr in 0..rows {
                for dc in 0..cols {
                    out.push((dr, dc));
                }
            }
        }
    }
    out.retain(|&(dr, dc)| {
        conds.iter().enumerate().all(|(i, c)| {
            Some(i) == seed
                || c.crit.matches(
                    &ctx.value(c.range.sheet, c.range.r1 + dr, c.range.c1 + dc),
                    loc,
                )
        })
    });
    Ok(out)
}

/// Números das posições em `base`; erro numa célula escolhida propaga.
fn gather_at(ev: &Eval, base: Range, hits: &[(u32, u32)]) -> Result<Vec<f64>, ErrorKind> {
    let mut out = Vec::new();
    for &(dr, dc) in hits {
        let (row, col) = (base.r1 + dr, base.c1 + dc);
        if row > MAX_ROW || col > MAX_COL {
            continue;
        }
        match ev.ctx.value(base.sheet, row, col) {
            Value::Number(x) => out.push(x),
            Value::Error(k) => return Err(k),
            _ => {}
        }
    }
    Ok(out)
}

fn count_if(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 2);
    let conds = match conditions(ev, args) {
        Ok(c) => c,
        Err(v) => return v,
    };
    let c = &conds[0];
    let loc = ev.locale();
    let total = u64::from(c.range.rows()) * u64::from(c.range.cols());
    let (mut visited, mut hits) = (0u64, 0u64);
    ev.ctx.for_each(c.range, &mut |_, _, v| {
        visited += 1;
        if c.crit.matches(&v, loc) {
            hits += 1;
        }
        ControlFlow::Continue(())
    });
    // As células não visitadas estão vazias.
    if c.crit.matches_empty() {
        hits += total - visited;
    }
    Value::num(hits as f64)
}

fn count_ifs(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 254);
    if !args.len().is_multiple_of(2) {
        return Value::Error(ErrorKind::Value);
    }
    let conds = match conditions(ev, args) {
        Ok(c) => c,
        Err(v) => return v,
    };
    match positions(ev, &conds) {
        Ok(p) => Value::num(p.len() as f64),
        Err(v) => v,
    }
}

/// MÉDIASE(faixa; critério; [faixa_média]); a faixa de média toma o tamanho
/// da faixa do critério, a partir do seu canto.
fn average_if(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 3);
    let conds = match conditions(ev, &args[..2]) {
        Ok(c) => c,
        Err(v) => return v,
    };
    let base = match Eval::opt(args, 2) {
        None => conds[0].range,
        Some(e) => match ev.arg(e) {
            Arg::Range(r) => r,
            Arg::Value(Value::Error(k)) => return Value::Error(k),
            Arg::Value(_) => return Value::Error(ErrorKind::Value),
        },
    };
    let hits = match positions(ev, &conds) {
        Ok(p) => p,
        Err(v) => return v,
    };
    let ns = tri!(gather_at(ev, base, &hits));
    if ns.is_empty() {
        return Value::Error(ErrorKind::Div0);
    }
    Value::num(mean(&ns))
}

#[derive(Clone, Copy)]
enum Agg {
    Average,
    Max,
    Min,
}

/// MÉDIASES, MÁXIMOSES, MÍNIMOSES(faixa; faixa_critério1; critério1; …).
fn ifs_numbers(ev: &mut Eval, args: &[Expr], agg: Agg) -> Value {
    arity!(args, 3, 255);
    if args.len().is_multiple_of(2) {
        return Value::Error(ErrorKind::Value);
    }
    let base = match ev.arg(&args[0]) {
        Arg::Range(r) => r,
        Arg::Value(Value::Error(k)) => return Value::Error(k),
        Arg::Value(_) => return Value::Error(ErrorKind::Value),
    };
    let conds = match conditions(ev, &args[1..]) {
        Ok(c) => c,
        Err(v) => return v,
    };
    if conds[0].range.rows() != base.rows() || conds[0].range.cols() != base.cols() {
        return Value::Error(ErrorKind::Value);
    }
    let hits = match positions(ev, &conds) {
        Ok(p) => p,
        Err(v) => return v,
    };
    let ns = tri!(gather_at(ev, base, &hits));
    match agg {
        Agg::Average if ns.is_empty() => Value::Error(ErrorKind::Div0),
        Agg::Average => Value::num(mean(&ns)),
        Agg::Max => Value::num(ns.into_iter().reduce(f64::max).unwrap_or(0.0)),
        Agg::Min => Value::num(ns.into_iter().reduce(f64::min).unwrap_or(0.0)),
    }
}

// ---- SUBTOTAL e AGGREGATE ----

/// O que há nas faixas: números, células não vazias e o primeiro erro.
struct Gather {
    nums: Vec<f64>,
    counta: usize,
    err: Option<ErrorKind>,
}

fn gather(ev: &mut Eval, args: &[Arg], skip_errors: bool) -> Gather {
    let mut g = Gather {
        nums: Vec::new(),
        counta: 0,
        err: None,
    };
    for a in args {
        ev.each(a, &mut |v, _| {
            match v {
                Value::Empty => {}
                Value::Number(x) => {
                    g.nums.push(*x);
                    g.counta += 1;
                }
                Value::Error(k) => {
                    if !skip_errors {
                        g.counta += 1;
                        g.err.get_or_insert(*k);
                    }
                }
                _ => g.counta += 1,
            }
            ControlFlow::Continue(())
        });
    }
    g
}

/// Alguma célula das faixas é fórmula? (O Excel ignoraria subtotais
/// aninhados, que o motor não distingue.)
fn has_formula(ev: &Eval, args: &[Arg]) -> bool {
    let ctx = ev.ctx;
    let mut found = false;
    for a in args {
        if let Arg::Range(r) = a {
            ctx.for_each(*r, &mut |row, col, _| {
                if ctx.is_formula(r.sheet, row, col) {
                    found = true;
                    return ControlFlow::Break(());
                }
                ControlFlow::Continue(())
            });
        }
        if found {
            break;
        }
    }
    found
}

/// Funções 1–13 em SUBTOTAL/AGGREGATE (mesma numeração de 7 a 11).
fn basic(code: u32, g: &Gather) -> Value {
    match code {
        2 => return Value::num(g.nums.len() as f64),
        3 => return Value::num(g.counta as f64),
        _ => {}
    }
    if let Some(k) = g.err {
        return Value::Error(k);
    }
    let ns = &g.nums;
    match code {
        1 if ns.is_empty() => Value::Error(ErrorKind::Div0),
        1 => Value::num(mean(ns)),
        4 => Value::num(ns.iter().copied().reduce(f64::max).unwrap_or(0.0)),
        5 => Value::num(ns.iter().copied().reduce(f64::min).unwrap_or(0.0)),
        6 if ns.is_empty() => Value::num(0.0),
        6 => Value::num(ns.iter().product()),
        7 => dispersion_value(ns, true, true),
        8 => dispersion_value(ns, false, true),
        9 => Value::num(ns.iter().sum()),
        10 => dispersion_value(ns, true, false),
        11 => dispersion_value(ns, false, false),
        12 => median(ns.clone()),
        13 => mode(ns),
        _ => Value::Error(ErrorKind::Value),
    }
}

/// Referências de SUBTOTAL/AGGREGATE (só faixas; matriz, quando permitida).
fn ref_args(ev: &mut Eval, args: &[Expr], allow_array: bool) -> Result<Vec<Arg>, Value> {
    let mut out = Vec::new();
    for e in args {
        match ev.arg(e) {
            a @ Arg::Range(_) => out.push(a),
            a @ Arg::Value(Value::Array(_)) if allow_array => out.push(a),
            Arg::Value(Value::Error(k)) => return Err(Value::Error(k)),
            Arg::Value(_) => {
                // Escalar direto: tratamento do Excel não conferido.
                return Err(if allow_array {
                    ev.unsupported()
                } else {
                    Value::Error(ErrorKind::Value)
                });
            }
        }
    }
    Ok(out)
}

fn subtotal(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 255);
    let f = tri!(ev.int(&args[0]));
    if !((1.0..=11.0).contains(&f) || (101.0..=111.0).contains(&f)) {
        return Value::Error(ErrorKind::Value);
    }
    let refs = match ref_args(ev, &args[1..], false) {
        Ok(r) => r,
        Err(v) => return v,
    };
    // 101–111 ignoram linhas ocultas, que o motor não conhece.
    if f > 100.0 {
        return ev.unsupported();
    }
    if has_formula(ev, &refs) {
        return ev.unsupported();
    }
    let g = gather(ev, &refs, false);
    basic(f as u32, &g)
}

fn aggregate(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 3, 255);
    let f = tri!(ev.int(&args[0]));
    let opt = tri!(ev.int(&args[1]));
    if !(1.0..=19.0).contains(&f) || !(0.0..=7.0).contains(&opt) {
        return Value::Error(ErrorKind::Value);
    }
    let (f, opt) = (f as u32, opt as u32);
    let with_k = f >= 14;
    if with_k && args.len() != 4 {
        return Value::Error(ErrorKind::Value);
    }
    let refs = match ref_args(ev, &args[2..if with_k { 3 } else { args.len() }], with_k) {
        Ok(r) => r,
        Err(v) => return v,
    };
    // Opções 1, 3, 5, 7 ignoram linhas ocultas, que o motor não conhece.
    if matches!(opt, 1 | 3 | 5 | 7) {
        return ev.unsupported();
    }
    // Opções 0–3 ignoram subtotais aninhados.
    if opt <= 3 && has_formula(ev, &refs) {
        return ev.unsupported();
    }
    let g = gather(ev, &refs, matches!(opt, 2 | 3 | 6 | 7));
    if !with_k {
        return basic(f, &g);
    }
    if let Some(k) = g.err {
        return Value::Error(k);
    }
    let k = tri!(ev.number(&args[3]));
    match f {
        14 | 15 => match order_stat(g.nums, k, f == 14) {
            Some(v) => v,
            None => ev.unsupported(),
        },
        16 => percentile(g.nums, k, false),
        17 => quartile(g.nums, k, false),
        18 => percentile(g.nums, k, true),
        _ => quartile(g.nums, k, true),
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use crate::formula::value::ErrorKind;

    fn nums(vals: &[f64]) -> super::super::testing::Ctx {
        let names: Vec<String> = (1..=vals.len()).map(|i| format!("A{i}")).collect();
        let cells: Vec<(&str, _)> = names
            .iter()
            .zip(vals)
            .map(|(a, v)| (a.as_str(), n(*v)))
            .collect();
        ctx(&cells)
    }

    fn one_to_ten() -> super::super::testing::Ctx {
        nums(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0])
    }

    #[test]
    fn average_and_extremes() {
        let c = ctx(&[
            ("A1", n(1.0)),
            ("A2", t("x")),
            ("A3", b(true)),
            ("A4", n(5.0)),
        ]);
        assert_num(&eval(&c, "AVERAGE(A1:A4)"), 3.0);
        assert_num(&eval(&c, "AVERAGEA(A1:A4)"), 7.0 / 4.0);
        assert_num(&eval(&c, r#"AVERAGE(A1,"3",TRUE)"#), 5.0 / 3.0);
        assert_eq!(eval(&c, r#"AVERAGE("x")"#), err(ErrorKind::Value));
        assert_eq!(eval(&c, "AVERAGE(B1:B3)"), err(ErrorKind::Div0));
        assert_num(&eval(&c, "MAX(A1:A4)"), 5.0);
        assert_num(&eval(&c, "MIN(A1:A4)"), 1.0);
        assert_num(&eval(&c, "MAXA(A1:A4)"), 5.0);
        assert_num(&eval(&c, "MINA(A1:A4)"), 0.0);
        assert_num(&eval(&c, "MAX(B1:B3)"), 0.0);
        assert_num(&eval(&c, "MIN(B1:B3)"), 0.0);
        assert_num(&eval(&c, "MAX(B1:B3,-4)"), -4.0);
        let e = ctx(&[("A1", err(ErrorKind::NA))]);
        assert_eq!(eval(&e, "MAX(A1:A2)"), err(ErrorKind::NA));
    }

    #[test]
    fn counts() {
        let c = ctx(&[
            ("A1", n(1.0)),
            ("A2", t("x")),
            ("A3", b(true)),
            ("A4", err(ErrorKind::NA)),
            ("A5", t("")),
            ("A7", n(7.0)),
        ]);
        assert_num(&eval(&c, "COUNT(A1:A7)"), 2.0);
        assert_num(&eval(&c, r#"COUNT(1,"2","x",TRUE)"#), 3.0);
        assert_num(&eval(&c, "COUNTA(A1:A7)"), 6.0);
        assert_num(&eval(&c, "COUNTBLANK(A1:A7)"), 2.0);
        assert_num(&eval(&c, "COUNTBLANK(A:A)"), 1_048_576.0 - 5.0);
        assert_num(&eval(&c, "COUNTA(A:A)"), 6.0);
        assert_eq!(eval(&c, "COUNTBLANK(5)"), err(ErrorKind::Value));
    }

    #[test]
    fn count_if_family() {
        let c = ctx(&[
            ("A1", t("a")),
            ("A2", t("b")),
            ("A3", t("a")),
            ("B1", n(1.0)),
            ("B2", n(2.0)),
            ("B3", n(3.0)),
            ("B4", n(9.0)),
        ]);
        assert_num(&eval(&c, r#"COUNTIF(A1:A4,"a")"#), 2.0);
        assert_num(&eval(&c, r#"COUNTIF(A1:A5,"")"#), 2.0);
        assert_num(&eval(&c, r#"COUNTIF(A:A,"")"#), 1_048_576.0 - 3.0);
        assert_num(&eval(&c, r#"COUNTIF(B1:B4,">1")"#), 3.0);
        assert_num(&eval(&c, r#"COUNTIF(A1:A4,"<>a")"#), 2.0);
        assert_num(&eval(&c, r#"COUNTIFS(A1:A4,"a",B1:B4,">1")"#), 1.0);
        assert_num(&eval(&c, r#"COUNTIFS(A1:A4,"a",B1:B4,"<>")"#), 2.0);
        assert_num(&eval(&c, r#"COUNTIFS(A1:A4,"",B1:B4,"")"#), 0.0);
        assert_eq!(
            eval(&c, r#"COUNTIFS(A1:A4,"a",B1:B3,">1")"#),
            err(ErrorKind::Value)
        );
        // Critério de célula vazia: não calculada.
        assert!(try_eval(&c, "COUNTIF(A1:A4,Z1)").is_none());
    }

    #[test]
    fn average_max_min_ifs() {
        let c = ctx(&[
            ("A1", t("a")),
            ("A2", t("b")),
            ("A3", t("a")),
            ("B1", n(1.0)),
            ("B2", n(2.0)),
            ("B3", n(3.0)),
            ("B4", n(9.0)),
        ]);
        assert_num(&eval(&c, r#"AVERAGEIF(A1:A4,"a",B1:B4)"#), 2.0);
        assert_num(&eval(&c, r#"AVERAGEIF(B1:B4,">1")"#), 14.0 / 3.0);
        assert_num(&eval(&c, r#"AVERAGEIF(A1:A4,"",B1:B4)"#), 9.0);
        assert_eq!(
            eval(&c, r#"AVERAGEIF(A1:A4,"z",B1:B4)"#),
            err(ErrorKind::Div0)
        );
        assert_num(&eval(&c, r#"AVERAGEIFS(B1:B4,A1:A4,"a",B1:B4,">1")"#), 3.0);
        assert_num(&eval(&c, r#"MAXIFS(B1:B4,A1:A4,"a")"#), 3.0);
        assert_num(&eval(&c, r#"MINIFS(B1:B4,A1:A4,"a")"#), 1.0);
        assert_num(&eval(&c, r#"MAXIFS(B1:B4,A1:A4,"z")"#), 0.0);
        assert_num(&eval(&c, r#"MINIFS(B1:B4,A1:A4,"z")"#), 0.0);
        assert_eq!(
            eval(&c, r#"MAXIFS(B1:B3,A1:A4,"a")"#),
            err(ErrorKind::Value)
        );
    }

    #[test]
    fn order_statistics() {
        let c = one_to_ten();
        assert_num(&eval(&c, "LARGE(A1:A10,1)"), 10.0);
        assert_num(&eval(&c, "LARGE(A1:A10,3)"), 8.0);
        assert_num(&eval(&c, "SMALL(A1:A10,2)"), 2.0);
        assert_eq!(eval(&c, "LARGE(A1:A10,0)"), err(ErrorKind::Num));
        assert_eq!(eval(&c, "SMALL(A1:A10,11)"), err(ErrorKind::Num));
        assert_eq!(eval(&c, "LARGE(B1:B3,1)"), err(ErrorKind::Num));
        assert_num(&eval(&c, "MEDIAN(A1:A10)"), 5.5);
        assert_num(&eval(&c, "MEDIAN(A1:A9)"), 5.0);
        assert_eq!(eval(&c, "MEDIAN(B1:B3)"), err(ErrorKind::Num));
        assert_num(&eval(&c, "PERCENTILE(A1:A10,0.25)"), 3.25);
        assert_num(&eval(&c, "PERCENTILE.INC(A1:A10,1)"), 10.0);
        assert_num(&eval(&c, "PERCENTILE(A1:A10,0)"), 1.0);
        assert_eq!(eval(&c, "PERCENTILE(A1:A10,1.1)"), err(ErrorKind::Num));
        assert_num(&eval(&c, "QUARTILE(A1:A10,1)"), 3.25);
        assert_num(&eval(&c, "QUARTILE.INC(A1:A10,3)"), 7.75);
        assert_num(&eval(&c, "QUARTILE(A1:A10,4)"), 10.0);
        assert_num(&eval(&c, "QUARTILE(A1:A10,1.9)"), 3.25);
        assert_eq!(eval(&c, "QUARTILE(A1:A10,5)"), err(ErrorKind::Num));
        // k fracionário: arredondamento não conferido.
        assert!(try_eval(&c, "LARGE(A1:A10,1.5)").is_none());
    }

    #[test]
    fn mode_and_rank() {
        let c = nums(&[1.0, 2.0, 3.0, 3.0, 2.0]);
        assert_num(&eval(&c, "MODE(A1:A5)"), 2.0);
        assert_num(&eval(&c, "MODE.SNGL(A1:A5)"), 2.0);
        let d = nums(&[1.0, 2.0, 3.0]);
        assert_eq!(eval(&d, "MODE(A1:A3)"), err(ErrorKind::NA));
        assert_num(&eval(&c, "RANK(3,A1:A5)"), 1.0);
        assert_num(&eval(&c, "RANK.EQ(2,A1:A5)"), 3.0);
        assert_num(&eval(&c, "RANK(3,A1:A5,1)"), 4.0);
        assert_num(&eval(&c, "RANK(1,A1:A5,1)"), 1.0);
        assert_eq!(eval(&c, "RANK(9,A1:A5)"), err(ErrorKind::NA));
        assert_eq!(eval(&c, "RANK(1,5)"), err(ErrorKind::Value));
    }

    #[test]
    fn deviation_and_variance() {
        let c = one_to_ten();
        assert_num(&eval(&c, "VAR(A1:A10)"), 9.166_666_666_666_666);
        assert_num(&eval(&c, "VAR.S(A1:A10)"), 9.166_666_666_666_666);
        assert_num(&eval(&c, "VAR.P(A1:A10)"), 8.25);
        assert_num(&eval(&c, "VARP(A1:A10)"), 8.25);
        assert_num(&eval(&c, "STDEV(A1:A10)"), 3.027_650_354_097_491_7);
        assert_num(&eval(&c, "STDEV.S(A1:A10)"), 3.027_650_354_097_491_7);
        assert_num(&eval(&c, "STDEV.P(A1:A10)"), 2.872_281_323_269_014_3);
        assert_num(&eval(&c, "STDEVP(A1:A10)"), 2.872_281_323_269_014_3);
        assert_eq!(eval(&c, "STDEV(A1)"), err(ErrorKind::Div0));
        assert_eq!(eval(&c, "VAR.S(B1:B3)"), err(ErrorKind::Div0));
        assert_num(&eval(&c, "STDEVP(A1)"), 0.0);
        assert_eq!(eval(&c, "VAR.P(B1:B3)"), err(ErrorKind::Div0));
    }

    #[test]
    fn correl() {
        let c = ctx(&[
            ("A1", n(1.0)),
            ("A2", n(2.0)),
            ("A3", n(3.0)),
            ("A4", n(4.0)),
            ("A5", n(5.0)),
            ("B1", n(2.0)),
            ("B2", n(1.0)),
            ("B3", n(4.0)),
            ("B4", n(3.0)),
            ("B5", n(5.0)),
            ("C1", n(5.0)),
            ("C2", n(4.0)),
            ("C3", n(3.0)),
            ("C4", n(2.0)),
            ("C5", n(1.0)),
            ("D1", n(7.0)),
            ("D2", n(7.0)),
            ("D3", n(7.0)),
            ("D4", n(7.0)),
            ("D5", n(7.0)),
        ]);
        assert_num(&eval(&c, "CORREL(A1:A5,B1:B5)"), 0.8);
        assert_num(&eval(&c, "CORREL(A1:A5,C1:C5)"), -1.0);
        assert_num(&eval(&c, "CORREL(A1:A5,A1:A5)"), 1.0);
        assert_eq!(eval(&c, "CORREL(A1:A5,D1:D5)"), err(ErrorKind::Div0));
        assert_eq!(eval(&c, "CORREL(A1:A5,B1:B4)"), err(ErrorKind::NA));
        assert_eq!(eval(&c, "CORREL(F1:F5,G1:G5)"), err(ErrorKind::Div0));
    }

    #[test]
    fn subtotal() {
        let mut c = ctx(&[
            ("A1", n(1.0)),
            ("A2", n(2.0)),
            ("A3", t("x")),
            ("A4", n(6.0)),
        ]);
        assert_num(&eval(&c, "SUBTOTAL(9,A1:A4)"), 9.0);
        assert_num(&eval(&c, "SUBTOTAL(1,A1:A4)"), 3.0);
        assert_num(&eval(&c, "SUBTOTAL(2,A1:A4)"), 3.0);
        assert_num(&eval(&c, "SUBTOTAL(3,A1:A4)"), 4.0);
        assert_num(&eval(&c, "SUBTOTAL(4,A1:A4)"), 6.0);
        assert_num(&eval(&c, "SUBTOTAL(5,A1:A4)"), 1.0);
        assert_num(&eval(&c, "SUBTOTAL(6,A1:A4)"), 12.0);
        assert_num(&eval(&c, "SUBTOTAL(11,A1:A2)"), 0.25);
        assert_eq!(eval(&c, "SUBTOTAL(12,A1:A4)"), err(ErrorKind::Value));
        assert_eq!(eval(&c, "SUBTOTAL(9,5)"), err(ErrorKind::Value));
        assert!(try_eval(&c, "SUBTOTAL(109,A1:A4)").is_none());
        c.formulas.push((0, 2, 1));
        assert!(try_eval(&c, "SUBTOTAL(9,A1:A4)").is_none());
    }

    #[test]
    fn aggregate() {
        let mut c = ctx(&[
            ("A1", n(1.0)),
            ("A2", err(ErrorKind::Div0)),
            ("A3", n(3.0)),
            ("A4", n(8.0)),
        ]);
        assert_eq!(eval(&c, "AGGREGATE(9,4,A1:A4)"), err(ErrorKind::Div0));
        assert_num(&eval(&c, "AGGREGATE(9,6,A1:A4)"), 12.0);
        assert_num(&eval(&c, "AGGREGATE(4,6,A1:A4)"), 8.0);
        assert_num(&eval(&c, "AGGREGATE(14,6,A1:A4,2)"), 3.0);
        assert_num(&eval(&c, "AGGREGATE(15,6,A1:A4,1)"), 1.0);
        assert_num(&eval(&c, "AGGREGATE(12,6,A1:A4)"), 3.0);
        assert_num(&eval(&c, "AGGREGATE(3,6,A1:A4)"), 3.0);
        assert_num(&eval(&c, "AGGREGATE(3,4,A1:A4)"), 4.0);
        assert_num(&eval(&c, "AGGREGATE(16,6,A1:A4,0.5)"), 3.0);
        assert_eq!(eval(&c, "AGGREGATE(14,4,A1:A4,1)"), err(ErrorKind::Div0));
        assert_eq!(eval(&c, "AGGREGATE(20,6,A1:A4)"), err(ErrorKind::Value));
        assert_eq!(eval(&c, "AGGREGATE(9,8,A1:A4)"), err(ErrorKind::Value));
        // Opção que ignora linhas ocultas: não calculada.
        assert!(try_eval(&c, "AGGREGATE(9,5,A1:A4)").is_none());
        assert!(try_eval(&c, "AGGREGATE(9,7,A1:A4)").is_none());
        c.formulas.push((0, 4, 1));
        assert!(try_eval(&c, "AGGREGATE(9,6,A1:A4)").is_some());
        assert!(try_eval(&c, "AGGREGATE(9,2,A1:A4)").is_none());
        let d = nums(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]);
        assert_num(&eval(&d, "AGGREGATE(18,4,A1:A10,0.25)"), 2.75);
        assert_num(&eval(&d, "AGGREGATE(17,4,A1:A10,1)"), 3.25);
        assert_num(&eval(&d, "AGGREGATE(19,4,A1:A10,1)"), 2.75);
    }
}
