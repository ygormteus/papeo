//! Funções de matriz dinâmica (spec 45, R2–R5): FILTRO, ÚNICO, CLASSIFICAR,
//! CLASSIFICARPOR, SEQUÊNCIA e o `A2#` (`ANCHORARRAY`).
//!
//! Regras comuns:
//! - O resultado é uma matriz; a célula da fórmula derrama (`calc.rs`).
//! - Texto compara sem diferenciar maiúsculas, caractere a caractere (a
//!   mesma regra de `compare` usada por PROCX e CORRESP). A ordem do Excel
//!   depende do idioma do sistema; aqui é a ordem Unicode (limitação).
//! - Resultado vazio dá `#CALC!` (FILTRO sem `se_vazio`, ÚNICO com
//!   `exatamente_uma_vez` sem nenhum valor único, SEQUÊNCIA com 0).

use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use super::arity;
use crate::formula::ast::Expr;
use crate::formula::eval::{text_cmp, to_bool, Arg, Eval, Range, MAX_ARRAY_CELLS};
use crate::formula::value::{Array, ErrorKind, Value};

pub(super) fn call(ev: &mut Eval, name: &str, args: &[Expr]) -> Option<Value> {
    Some(match name {
        "FILTER" => filter(ev, args),
        "UNIQUE" => unique(ev, args),
        "SORT" => sort(ev, args),
        "SORTBY" => sort_by(ev, args),
        "SEQUENCE" => sequence(ev, args),
        _ => return None,
    })
}

/// `A2#`: a área derramada de A2; sem área, `#REF!` (R5).
pub(super) fn reference(
    ev: &mut Eval,
    name: &str,
    args: &[Expr],
) -> Option<Result<Range, ErrorKind>> {
    if name != "ANCHORARRAY" {
        return None;
    }
    if args.len() != 1 {
        return Some(Err(ErrorKind::Value));
    }
    Some(match ev.reference(&args[0]) {
        Some(Ok(r)) if r.r1 == r.r2 && r.c1 == r.c2 => {
            ev.ctx.spill(r.sheet, r.r1, r.c1).ok_or(ErrorKind::Ref)
        }
        Some(Ok(_)) => Err(ErrorKind::Value),
        Some(Err(k)) => Err(k),
        None => Err(ErrorKind::Value),
    })
}

fn matrix(rows: usize, cols: usize, data: Vec<Value>) -> Value {
    Value::Array(Rc::new(Array::new(rows, cols, data)))
}

/// Argumento como matriz; erro escalar sai como erro.
fn array_arg(ev: &mut Eval, e: &Expr) -> Result<Rc<Array>, ErrorKind> {
    let arg = ev.arg(e);
    if let Arg::Value(Value::Error(k)) = arg {
        return Err(k);
    }
    Ok(ev.array(&arg))
}

/// Número inteiro de um argumento opcional (truncado), com padrão.
fn int_or(ev: &mut Eval, args: &[Expr], i: usize, default: f64) -> Result<f64, ErrorKind> {
    match Eval::opt(args, i) {
        Some(e) => ev.int(e),
        None => Ok(default),
    }
}

fn bool_or(ev: &mut Eval, args: &[Expr], i: usize) -> Result<bool, ErrorKind> {
    match Eval::opt(args, i) {
        Some(e) => ev.boolean(e),
        None => Ok(false),
    }
}

// ---- SEQUÊNCIA ----

fn sequence(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 4);
    let rows = match ev.int(&args[0]) {
        Ok(n) => n,
        Err(k) => return Value::Error(k),
    };
    let cols = match int_or(ev, args, 1, 1.0) {
        Ok(n) => n,
        Err(k) => return Value::Error(k),
    };
    let start = match Eval::opt(args, 2).map(|e| ev.number(e)).transpose() {
        Ok(n) => n.unwrap_or(1.0),
        Err(k) => return Value::Error(k),
    };
    let step = match Eval::opt(args, 3).map(|e| ev.number(e)).transpose() {
        Ok(n) => n.unwrap_or(1.0),
        Err(k) => return Value::Error(k),
    };
    if rows < 0.0 || cols < 0.0 {
        return Value::Error(ErrorKind::Value);
    }
    if rows == 0.0 || cols == 0.0 {
        return Value::Error(ErrorKind::Calc);
    }
    // Acima do teto não aloca: derramada, dá `#DESPEJAR!` (R8); dentro de
    // outra função, fica não calculada (R14).
    // No topo, o teto é o da área derramada (1 milhão): nem aloca o que
    // passaria dele.
    let cap = if ev.is_top() {
        crate::calc::MAX_SPILL_CELLS as f64
    } else {
        MAX_ARRAY_CELLS as f64
    };
    if rows * cols > cap {
        return if ev.is_top() {
            ev.too_big = true;
            Value::Error(ErrorKind::Spill)
        } else {
            ev.unsupported()
        };
    }
    let (rows, cols) = (rows as usize, cols as usize);
    let data = (0..rows * cols)
        .map(|i| Value::num(start + step * i as f64))
        .collect();
    matrix(rows, cols, data)
}

// ---- FILTRO ----

fn filter(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 3);
    let data = match array_arg(ev, &args[0]) {
        Ok(a) => a,
        Err(k) => return Value::Error(k),
    };
    let include = match array_arg(ev, &args[1]) {
        Ok(a) => a,
        Err(k) => return Value::Error(k),
    };
    // Condição em coluna: filtra linhas; em linha: filtra colunas.
    let by_rows = if include.cols == 1 && include.rows == data.rows {
        true
    } else if include.rows == 1 && include.cols == data.cols {
        false
    } else {
        return Value::Error(ErrorKind::Value);
    };
    let loc = ev.locale();
    let mut keep = Vec::with_capacity(include.data.len());
    for v in &include.data {
        let yes = match v {
            Value::Error(k) => return Value::Error(*k),
            Value::Text(_) => return Value::Error(ErrorKind::Value),
            v => match to_bool(v, loc) {
                Ok(b) => b,
                Err(k) => return Value::Error(k),
            },
        };
        keep.push(yes);
    }
    let n = keep.iter().filter(|k| **k).count();
    if n == 0 {
        return match Eval::opt(args, 2) {
            Some(e) => ev.eval(e),
            None => Value::Error(ErrorKind::Calc),
        };
    }
    if by_rows {
        let mut out = Vec::with_capacity(n * data.cols);
        for (r, _) in keep.iter().enumerate().filter(|(_, k)| **k) {
            out.extend_from_slice(&data.data[r * data.cols..(r + 1) * data.cols]);
        }
        matrix(n, data.cols, out)
    } else {
        let mut out = Vec::with_capacity(n * data.rows);
        for r in 0..data.rows {
            for (c, _) in keep.iter().enumerate().filter(|(_, k)| **k) {
                out.push(data.get(r, c).clone());
            }
        }
        matrix(data.rows, n, out)
    }
}

// ---- ÚNICO ----

/// Valor como chave de igualdade (texto sem diferenciar maiúsculas).
#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    Empty,
    Num(u64),
    Text(String),
    Bool(bool),
    Err(ErrorKind),
}

fn key(v: &Value) -> Key {
    match v {
        Value::Empty => Key::Empty,
        // -0 e 0 são o mesmo número.
        Value::Number(n) => Key::Num(if *n == 0.0 { 0 } else { n.to_bits() }),
        Value::Text(t) => Key::Text(t.to_lowercase()),
        Value::Bool(b) => Key::Bool(*b),
        Value::Error(k) => Key::Err(*k),
        Value::Array(_) => Key::Err(ErrorKind::Value),
    }
}

/// Uma linha (ou coluna) da matriz.
fn line(a: &Array, i: usize, by_col: bool) -> Vec<&Value> {
    if by_col {
        (0..a.rows).map(|r| a.get(r, i)).collect()
    } else {
        a.data[i * a.cols..(i + 1) * a.cols].iter().collect()
    }
}

/// Junta linhas (ou colunas) escolhidas numa matriz.
fn assemble(a: &Array, picks: &[usize], by_col: bool) -> Value {
    if by_col {
        let mut out = Vec::with_capacity(picks.len() * a.rows);
        for r in 0..a.rows {
            for &c in picks {
                out.push(a.get(r, c).clone());
            }
        }
        matrix(a.rows, picks.len(), out)
    } else {
        let mut out = Vec::with_capacity(picks.len() * a.cols);
        for &r in picks {
            out.extend_from_slice(&a.data[r * a.cols..(r + 1) * a.cols]);
        }
        matrix(picks.len(), a.cols, out)
    }
}

fn unique(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 3);
    let a = match array_arg(ev, &args[0]) {
        Ok(a) => a,
        Err(k) => return Value::Error(k),
    };
    let by_col = match bool_or(ev, args, 1) {
        Ok(b) => b,
        Err(k) => return Value::Error(k),
    };
    let once = match bool_or(ev, args, 2) {
        Ok(b) => b,
        Err(k) => return Value::Error(k),
    };
    let n = if by_col { a.cols } else { a.rows };
    // Primeira ocorrência de cada chave e quantas vezes apareceu.
    let mut seen: HashMap<Vec<Key>, (usize, usize)> = HashMap::with_capacity(n);
    let mut order = Vec::new();
    for i in 0..n {
        let k: Vec<Key> = line(&a, i, by_col).into_iter().map(key).collect();
        match seen.get_mut(&k) {
            Some(e) => e.1 += 1,
            None => {
                seen.insert(k, (i, 1));
                order.push(i);
            }
        }
    }
    let picks: Vec<usize> = if once {
        let counts: HashMap<usize, usize> = seen.values().copied().collect();
        order
            .into_iter()
            .filter(|i| counts.get(i) == Some(&1))
            .collect()
    } else {
        order
    };
    if picks.is_empty() {
        return Value::Error(ErrorKind::Calc);
    }
    assemble(&a, &picks, by_col)
}

// ---- CLASSIFICAR e CLASSIFICARPOR ----

/// Chave de ordenação pré-calculada (número, texto em minúsculas…), para
/// não converter a cada comparação.
enum SortKey {
    Num(f64),
    Text(Rc<str>),
    Bool(bool),
    Err(f64),
    /// Vazio fica no fim nas duas ordens, como na classificação do Excel.
    Empty,
}

fn sort_key(v: &Value) -> SortKey {
    match v {
        Value::Number(n) => SortKey::Num(*n),
        Value::Text(t) => SortKey::Text(t.clone()),
        Value::Bool(b) => SortKey::Bool(*b),
        Value::Error(k) => SortKey::Err(k.code()),
        Value::Empty => SortKey::Empty,
        Value::Array(_) => SortKey::Err(ErrorKind::Value.code()),
    }
}

/// Número < texto < lógico < erro; vazio sempre por último.
fn cmp_keys(a: &SortKey, b: &SortKey, desc: bool) -> Ordering {
    let rank = |k: &SortKey| match k {
        SortKey::Num(_) => 0,
        SortKey::Text(_) => 1,
        SortKey::Bool(_) => 2,
        SortKey::Err(_) => 3,
        SortKey::Empty => 4,
    };
    let o = match (a, b) {
        (SortKey::Empty, SortKey::Empty) => return Ordering::Equal,
        (SortKey::Empty, _) => return Ordering::Greater,
        (_, SortKey::Empty) => return Ordering::Less,
        (SortKey::Num(x), SortKey::Num(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (SortKey::Text(x), SortKey::Text(y)) => text_cmp(x, y),
        (SortKey::Bool(x), SortKey::Bool(y)) => x.cmp(y),
        (SortKey::Err(x), SortKey::Err(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        _ => rank(a).cmp(&rank(b)),
    };
    if desc {
        o.reverse()
    } else {
        o
    }
}

/// Ordena os índices `0..n` por várias chaves (estável).
fn order_by(n: usize, keys: &[(Vec<SortKey>, bool)]) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..n).collect();
    idx.sort_by(|&i, &j| {
        for (k, desc) in keys {
            let o = cmp_keys(&k[i], &k[j], *desc);
            if o != Ordering::Equal {
                return o;
            }
        }
        Ordering::Equal
    });
    idx
}

/// Ordem 1 (crescente) ou -1 (decrescente); outro valor, `#VALOR!`.
fn order_value(v: &Value, ev: &Eval) -> Result<bool, ErrorKind> {
    let n = crate::formula::eval::to_number(v, ev.locale())?.trunc();
    match n as i64 {
        1 => Ok(false),
        -1 => Ok(true),
        _ => Err(ErrorKind::Value),
    }
}

/// Valores de um argumento opcional que pode ser matriz (`{1,2}`).
fn values_or(
    ev: &mut Eval,
    args: &[Expr],
    i: usize,
    default: f64,
) -> Result<Vec<Value>, ErrorKind> {
    match Eval::opt(args, i) {
        None => Ok(vec![Value::Number(default)]),
        Some(e) => Ok(array_arg(ev, e)?.data.clone()),
    }
}

fn sort(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 4);
    let a = match array_arg(ev, &args[0]) {
        Ok(a) => a,
        Err(k) => return Value::Error(k),
    };
    let by_col = match bool_or(ev, args, 3) {
        Ok(b) => b,
        Err(k) => return Value::Error(k),
    };
    let indexes = match values_or(ev, args, 1, 1.0) {
        Ok(v) => v,
        Err(k) => return Value::Error(k),
    };
    let orders = match values_or(ev, args, 2, 1.0) {
        Ok(v) => v,
        Err(k) => return Value::Error(k),
    };
    // Uma ordem vale para todos os índices; senão, uma por índice.
    if orders.len() != 1 && orders.len() != indexes.len() {
        return Value::Error(ErrorKind::Value);
    }
    let (n, width) = if by_col {
        (a.cols, a.rows)
    } else {
        (a.rows, a.cols)
    };
    let loc = ev.locale();
    let mut keys = Vec::with_capacity(indexes.len());
    for (j, iv) in indexes.iter().enumerate() {
        let i = match crate::formula::eval::to_number(iv, loc) {
            Ok(x) => x.trunc(),
            Err(k) => return Value::Error(k),
        };
        if i < 1.0 || i > width as f64 {
            return Value::Error(ErrorKind::Value);
        }
        let desc = match order_value(&orders[if orders.len() == 1 { 0 } else { j }], ev) {
            Ok(d) => d,
            Err(k) => return Value::Error(k),
        };
        let i = i as usize - 1;
        let k: Vec<SortKey> = (0..n)
            .map(|x| sort_key(if by_col { a.get(i, x) } else { a.get(x, i) }))
            .collect();
        keys.push((k, desc));
    }
    let picks = order_by(n, &keys);
    assemble(&a, &picks, by_col)
}

fn sort_by(ev: &mut Eval, args: &[Expr]) -> Value {
    if args.len() < 2 {
        return Value::Error(ErrorKind::Value);
    }
    let a = match array_arg(ev, &args[0]) {
        Ok(a) => a,
        Err(k) => return Value::Error(k),
    };
    // Pares (por_matriz, ordem): todos em coluna (linhas) ou todos em linha
    // (colunas), do tamanho da matriz.
    let mut by_col: Option<bool> = None;
    let mut keys = Vec::new();
    let mut i = 1;
    while i < args.len() {
        let by = match array_arg(ev, &args[i]) {
            Ok(b) => b,
            Err(k) => return Value::Error(k),
        };
        let col = if by.cols == 1 && by.rows == a.rows && by_col != Some(true) {
            false
        } else if by.rows == 1 && by.cols == a.cols && by_col != Some(false) {
            true
        } else {
            return Value::Error(ErrorKind::Value);
        };
        by_col = Some(col);
        let desc = match Eval::opt(args, i + 1) {
            None => false,
            Some(e) => {
                let v = ev.scalar(e);
                match order_value(&v, ev) {
                    Ok(d) => d,
                    Err(k) => return Value::Error(k),
                }
            }
        };
        keys.push((by.data.iter().map(sort_key).collect::<Vec<_>>(), desc));
        i += 2;
    }
    let col = by_col.unwrap_or(false);
    let n = if col { a.cols } else { a.rows };
    let picks = order_by(n, &keys);
    assemble(&a, &picks, col)
}

#[cfg(test)]
mod tests {
    use crate::formula::functions::testing::{b, ctx, err, n, t, Ctx};
    use crate::formula::value::{ErrorKind, Value};
    use crate::formula::{parse, Eval, Locale};

    /// Resultado da fórmula como matriz (linhas de valores).
    fn spill(c: &Ctx, f: &str) -> Vec<Vec<Value>> {
        let e = parse(f, c.loc).unwrap_or_else(|e| panic!("{f}: {e:?}"));
        match Eval::new(c, 0, 1000, 26).formula_spill(&e) {
            Some(Value::Array(a)) => (0..a.rows)
                .map(|r| (0..a.cols).map(|c| a.get(r, c).clone()).collect())
                .collect(),
            Some(v) => vec![vec![v]],
            None => panic!("{f}: não calculada"),
        }
    }

    fn sample() -> Ctx {
        // A: nome, B: valor, C: região
        ctx(&[
            ("A1", t("Ana")),
            ("B1", n(5.0)),
            ("C1", t("Sul")),
            ("A2", t("bia")),
            ("B2", n(12.0)),
            ("C2", t("Norte")),
            ("A3", t("Caio")),
            ("B3", n(7.0)),
            ("C3", t("sul")),
            ("A4", t("Ana")),
            ("B4", n(3.0)),
            ("C4", t("Leste")),
        ])
    }

    #[test]
    fn sequence_forms() {
        let c = ctx(&[]);
        assert_eq!(
            spill(&c, "SEQUENCE(3)"),
            vec![vec![n(1.0)], vec![n(2.0)], vec![n(3.0)]]
        );
        assert_eq!(
            spill(&c, "SEQUENCE(2,3)"),
            vec![vec![n(1.0), n(2.0), n(3.0)], vec![n(4.0), n(5.0), n(6.0)]]
        );
        assert_eq!(
            spill(&c, "SEQUENCE(1,3,10,-5)"),
            vec![vec![n(10.0), n(5.0), n(0.0)]]
        );
        assert_eq!(
            spill(&c, "SEQUENCE(2,,0)"),
            vec![vec![n(0.0)], vec![n(1.0)]]
        );
        assert_eq!(
            spill(&c, "SEQUENCE(2.9,1.5)"),
            vec![vec![n(1.0)], vec![n(2.0)]]
        );
        assert_eq!(spill(&c, "SEQUENCE(1)"), vec![vec![n(1.0)]]);
        assert_eq!(spill(&c, "SEQUENCE(-1)"), vec![vec![err(ErrorKind::Value)]]);
        assert_eq!(
            spill(&c, "SEQUENCE(2,-1)"),
            vec![vec![err(ErrorKind::Value)]]
        );
        assert_eq!(spill(&c, "SEQUENCE(0)"), vec![vec![err(ErrorKind::Calc)]]);
        assert_eq!(
            spill(&c, "SEQUENCE(\"x\")"),
            vec![vec![err(ErrorKind::Value)]]
        );
        // Grande demais para derramar: `#DESPEJAR!` sem alocar (R8).
        assert_eq!(
            spill(&c, "SEQUENCE(1000000,1000)"),
            vec![vec![err(ErrorKind::Spill)]]
        );
        assert_eq!(spill(&c, "SUM(SEQUENCE(100))"), vec![vec![n(5050.0)]]);
    }

    #[test]
    fn filter_forms() {
        let c = sample();
        assert_eq!(
            spill(&c, "FILTER(A1:B4,B1:B4>5)"),
            vec![vec![t("bia"), n(12.0)], vec![t("Caio"), n(7.0)]]
        );
        // Texto compara sem diferenciar maiúsculas.
        assert_eq!(
            spill(&c, "FILTER(A1:A4,C1:C4=\"SUL\")"),
            vec![vec![t("Ana")], vec![t("Caio")]]
        );
        // Duas condições multiplicadas (E).
        assert_eq!(
            spill(&c, "FILTER(A1:A4,(B1:B4>4)*(C1:C4=\"sul\"))"),
            vec![vec![t("Ana")], vec![t("Caio")]]
        );
        // Condição em linha filtra colunas.
        assert_eq!(
            spill(&c, "FILTER(A1:C1,{1,0,1})"),
            vec![vec![t("Ana"), t("Sul")]]
        );
        // Nada encontrado (R3).
        assert_eq!(
            spill(&c, "FILTER(A1:A4,B1:B4>100)"),
            vec![vec![err(ErrorKind::Calc)]]
        );
        assert_eq!(
            spill(&c, "FILTER(A1:A4,B1:B4>100,\"nenhum\")"),
            vec![vec![t("nenhum")]]
        );
        // Formas incompatíveis e condição com texto (R4).
        assert_eq!(
            spill(&c, "FILTER(A1:A4,B1:B3>1)"),
            vec![vec![err(ErrorKind::Value)]]
        );
        assert_eq!(
            spill(&c, "FILTER(A1:A4,A1:A4)"),
            vec![vec![err(ErrorKind::Value)]]
        );
        // Erro na condição propaga.
        assert_eq!(
            spill(&c, "FILTER(A1:A2,{1;#N/A})"),
            vec![vec![err(ErrorKind::NA)]]
        );
    }

    #[test]
    fn unique_forms() {
        let c = sample();
        assert_eq!(
            spill(&c, "UNIQUE(A1:A4)"),
            vec![vec![t("Ana")], vec![t("bia")], vec![t("Caio")]]
        );
        assert_eq!(
            spill(&c, "UNIQUE(C1:C4)"),
            vec![vec![t("Sul")], vec![t("Norte")], vec![t("Leste")]]
        );
        assert_eq!(
            spill(&c, "UNIQUE(A1:A4,,TRUE)"),
            vec![vec![t("bia")], vec![t("Caio")]]
        );
        assert_eq!(
            spill(&c, "UNIQUE({1,2,1,3},TRUE)"),
            vec![vec![n(1.0), n(2.0), n(3.0)]]
        );
        assert_eq!(
            spill(&c, "UNIQUE({1,1;2,2;1,1})"),
            vec![vec![n(1.0), n(1.0)], vec![n(2.0), n(2.0)]]
        );
        assert_eq!(
            spill(&c, "UNIQUE({1;1},FALSE,TRUE)"),
            vec![vec![err(ErrorKind::Calc)]]
        );
    }

    #[test]
    fn sort_forms() {
        let c = sample();
        assert_eq!(
            spill(&c, "SORT(B1:B4)"),
            vec![vec![n(3.0)], vec![n(5.0)], vec![n(7.0)], vec![n(12.0)]]
        );
        assert_eq!(
            spill(&c, "SORT(A1:B4,2,-1)"),
            vec![
                vec![t("bia"), n(12.0)],
                vec![t("Caio"), n(7.0)],
                vec![t("Ana"), n(5.0)],
                vec![t("Ana"), n(3.0)]
            ]
        );
        // Texto sem diferenciar maiúsculas; estável.
        assert_eq!(
            spill(&c, "SORT(A1:B4)"),
            vec![
                vec![t("Ana"), n(5.0)],
                vec![t("Ana"), n(3.0)],
                vec![t("bia"), n(12.0)],
                vec![t("Caio"), n(7.0)]
            ]
        );
        // Duas chaves.
        assert_eq!(
            spill(&c, "SORT(A1:B4,{1,2},{1,1})"),
            vec![
                vec![t("Ana"), n(3.0)],
                vec![t("Ana"), n(5.0)],
                vec![t("bia"), n(12.0)],
                vec![t("Caio"), n(7.0)]
            ]
        );
        // Por coluna.
        assert_eq!(
            spill(&c, "SORT({3,1,2},1,1,TRUE)"),
            vec![vec![n(1.0), n(2.0), n(3.0)]]
        );
        // Número < texto < lógico.
        assert_eq!(
            spill(&c, "SORT({TRUE;\"a\";2})"),
            vec![vec![n(2.0)], vec![t("a")], vec![b(true)]]
        );
        assert_eq!(
            spill(&c, "SORT(B1:B4,3)"),
            vec![vec![err(ErrorKind::Value)]]
        );
        assert_eq!(
            spill(&c, "SORT(B1:B4,0)"),
            vec![vec![err(ErrorKind::Value)]]
        );
        assert_eq!(
            spill(&c, "SORT(B1:B4,1,2)"),
            vec![vec![err(ErrorKind::Value)]]
        );
    }

    #[test]
    fn sort_by_forms() {
        let c = sample();
        assert_eq!(
            spill(&c, "SORTBY(A1:A4,B1:B4)"),
            vec![
                vec![t("Ana")],
                vec![t("Ana")],
                vec![t("Caio")],
                vec![t("bia")]
            ]
        );
        assert_eq!(
            spill(&c, "SORTBY(A1:A4,C1:C4,1,B1:B4,-1)"),
            vec![
                vec![t("Ana")],
                vec![t("bia")],
                vec![t("Caio")],
                vec![t("Ana")]
            ]
        );
        assert_eq!(
            spill(&c, "SORTBY({\"a\",\"b\",\"c\"},{3,1,2})"),
            vec![vec![t("b"), t("c"), t("a")]]
        );
        assert_eq!(
            spill(&c, "SORTBY(A1:A4,B1:B3)"),
            vec![vec![err(ErrorKind::Value)]]
        );
        assert_eq!(
            spill(&c, "SORTBY(A1:A4,B1:B4,0)"),
            vec![vec![err(ErrorKind::Value)]]
        );
    }

    #[test]
    fn portuguese_names_evaluate() {
        let mut c = sample();
        c.loc = Locale::PtBr;
        assert_eq!(spill(&c, "ÚNICO(A1:A4)"), spill(&c, "UNICO(A1:A4)"),);
        assert_eq!(spill(&c, "SEQUENCIA(2)"), vec![vec![n(1.0)], vec![n(2.0)]]);
        assert_eq!(
            spill(&c, "CLASSIFICARPOR(A1:A2;B1:B2;-1)"),
            vec![vec![t("bia")], vec![t("Ana")]]
        );
        assert_eq!(
            spill(&c, "FILTRO(A1:A4;B1:B4>10;\"\")"),
            vec![vec![t("bia")]]
        );
        assert_eq!(
            spill(&c, "CLASSIFICAR({2;1})"),
            vec![vec![n(1.0)], vec![n(2.0)]]
        );
    }
}
