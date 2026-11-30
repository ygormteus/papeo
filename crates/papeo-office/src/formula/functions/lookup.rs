//! Funções: procura e referência. ENDEREÇO, ESCOLHER, COL, COLS, PROCH,
//! ÍNDICE, INDIRETO, PROC, CORRESP, DESLOC, LIN, LINS, TRANSPOR, PROCV,
//! PROCX, CORRESPX.

use std::cmp::Ordering;
use std::rc::Rc;

use super::{arity, tri, wildcard};
use crate::formula::ast::{Coord, Expr, Reference};
use crate::formula::eval::{compare, Arg, Context, Eval, Range, MAX_ARRAY_CELLS};
use crate::formula::locale::Locale;
use crate::formula::parse;
use crate::formula::value::{Array, ErrorKind, Value};
use crate::xml::{col_name, parse_ref, MAX_COL, MAX_ROW};

pub(super) fn call(ev: &mut Eval, name: &str, args: &[Expr]) -> Option<Value> {
    Some(match name {
        "ADDRESS" => address(ev, args),
        "CHOOSE" => choose(ev, args),
        "COLUMN" => row_col(ev, args, false),
        "COLUMNS" => rows_cols(ev, args, false),
        "ROW" => row_col(ev, args, true),
        "ROWS" => rows_cols(ev, args, true),
        "HLOOKUP" => v_h_lookup(ev, args, false),
        "VLOOKUP" => v_h_lookup(ev, args, true),
        "INDEX" => index(ev, args),
        "LOOKUP" => lookup(ev, args),
        "MATCH" => match_(ev, args),
        "TRANSPOSE" => transpose(ev, args),
        "XLOOKUP" => xlookup(ev, args),
        "XMATCH" => xmatch(ev, args),
        _ => return None,
    })
}

/// Funções que devolvem referência: DESLOC, INDIRETO, ÍNDICE (com
/// referência no primeiro argumento) e ESCOLHER (quando o escolhido é
/// referência).
pub(super) fn reference(
    ev: &mut Eval,
    name: &str,
    args: &[Expr],
) -> Option<Result<Range, ErrorKind>> {
    match name {
        "OFFSET" => Some(offset(ev, args)),
        "INDIRECT" => Some(indirect(ev, args)),
        "INDEX" => index_ref(ev, args),
        "CHOOSE" => choose_ref(ev, args),
        _ => None,
    }
}

// ---- Auxiliares ----

/// Vazio devolvido por uma procura vira 0, como numa célula do Excel.
fn filled(v: Value) -> Value {
    match v {
        Value::Empty => Value::Number(0.0),
        v => v,
    }
}

/// Valor procurado: erro propaga e vazio vale 0.
fn needle(ev: &mut Eval, e: &Expr) -> Result<Value, ErrorKind> {
    match ev.scalar(e) {
        Value::Error(k) => Err(k),
        Value::Empty => Ok(Value::Number(0.0)),
        v => Ok(v),
    }
}

/// Grupo de tipo para casar valores: só valores do mesmo grupo se comparam.
fn kind(v: &Value) -> Option<u8> {
    match v {
        Value::Number(_) => Some(0),
        Value::Text(_) => Some(1),
        Value::Bool(_) => Some(2),
        _ => None,
    }
}

fn lower(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).collect()
}

enum Src {
    Rng(Range),
    Arr(Rc<Array>),
}

/// Matriz de procura. Em faixa, só o trecho usado da aba é percorrido
/// (`sr` × `sc` a partir do canto); o resto é vazio.
struct Table<'c> {
    ctx: &'c dyn Context,
    src: Src,
    rows: usize,
    cols: usize,
    sr: usize,
    sc: usize,
}

impl<'c> Table<'c> {
    fn new(ev: &mut Eval<'c>, e: &Expr) -> Result<Table<'c>, ErrorKind> {
        match ev.arg(e) {
            Arg::Range(r) => {
                let (sr, sc) = match ev.clip(r) {
                    Some(c) => ((c.r2 - r.r1 + 1) as usize, (c.c2 - r.c1 + 1) as usize),
                    None => (0, 0),
                };
                Ok(Table {
                    ctx: ev.ctx,
                    src: Src::Rng(r),
                    rows: r.rows() as usize,
                    cols: r.cols() as usize,
                    sr,
                    sc,
                })
            }
            Arg::Value(Value::Error(k)) => Err(k),
            Arg::Value(Value::Array(a)) => Ok(Table::of(ev.ctx, a)),
            Arg::Value(v) => Ok(Table::of(ev.ctx, Rc::new(Array::new(1, 1, vec![v])))),
        }
    }

    fn of(ctx: &'c dyn Context, a: Rc<Array>) -> Table<'c> {
        Table {
            ctx,
            rows: a.rows,
            cols: a.cols,
            sr: a.rows,
            sc: a.cols,
            src: Src::Arr(a),
        }
    }

    fn get(&self, r: usize, c: usize) -> Value {
        if r >= self.sr || c >= self.sc {
            return Value::Empty;
        }
        match &self.src {
            Src::Rng(x) => self.ctx.value(x.sheet, x.r1 + r as u32, x.c1 + c as u32),
            Src::Arr(a) => a.get(r, c).clone(),
        }
    }
}

/// Uma linha ou coluna da matriz, percorrida por posição.
struct Vector<'t, 'c> {
    t: &'t Table<'c>,
    row_wise: bool,
    line: usize,
    /// Comprimento total e trecho que pode ter valores.
    n: usize,
    scan: usize,
}

impl<'t, 'c> Vector<'t, 'c> {
    fn new(t: &'t Table<'c>, row_wise: bool, line: usize) -> Vector<'t, 'c> {
        let (n, s) = if row_wise {
            (t.cols, t.sc)
        } else {
            (t.rows, t.sr)
        };
        Vector {
            t,
            row_wise,
            line,
            n,
            scan: n.min(s),
        }
    }

    /// A matriz inteira quando é uma única linha ou coluna.
    fn one_d(t: &'t Table<'c>) -> Option<Vector<'t, 'c>> {
        (t.rows == 1 || t.cols == 1).then(|| Vector::new(t, t.rows == 1, 0))
    }

    fn at(&self, i: usize) -> Value {
        if self.row_wise {
            self.t.get(self.line, i)
        } else {
            self.t.get(i, self.line)
        }
    }
}

/// Primeira (ou última) posição igual ao procurado; com `wild`, texto com
/// curingas. Tipos diferentes não casam.
fn find_exact(v: &Vector, x: &Value, wild: bool, rev: bool) -> Option<usize> {
    let kx = kind(x)?;
    let pat = match (wild, x) {
        (true, Value::Text(s)) => Some(lower(s)),
        _ => None,
    };
    let test = |i: usize| -> bool {
        let e = v.at(i);
        if kind(&e) != Some(kx) {
            return false;
        }
        match (&pat, &e) {
            (Some(p), Value::Text(s)) => wildcard(p, &lower(s)),
            _ => compare(&e, x) == Ordering::Equal,
        }
    };
    if rev {
        (0..v.scan).rev().find(|&i| test(i))
    } else {
        (0..v.scan).find(|&i| test(i))
    }
}

/// Busca binária: última posição cujo valor vem antes ou é igual ao
/// procurado (crescente: <=; decrescente: >=). Células de outro tipo ou
/// vazias são puladas para a vizinha comparável.
fn last_before(v: &Vector, x: &Value, asc: bool) -> Option<usize> {
    let kx = kind(x)?;
    let (mut lo, mut hi) = (0i64, v.scan as i64 - 1);
    let mut res = None;
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let mut j = mid;
        let mut found = None;
        while j >= lo {
            let e = v.at(j as usize);
            if kind(&e) == Some(kx) {
                found = Some(e);
                break;
            }
            j -= 1;
        }
        match found {
            None => lo = mid + 1,
            Some(e) => {
                let ord = compare(&e, x);
                let before = if asc {
                    ord != Ordering::Greater
                } else {
                    ord != Ordering::Less
                };
                if before {
                    res = Some(j as usize);
                    lo = mid + 1;
                } else {
                    hi = j - 1;
                }
            }
        }
    }
    res
}

/// Próxima posição, a partir de `start`, com valor do mesmo tipo.
fn next_comparable(v: &Vector, start: usize, kx: u8) -> Option<usize> {
    (start..v.scan).find(|&i| kind(&v.at(i)) == Some(kx))
}

/// Vizinho mais próximo na busca linear: `mode` -1 é o maior valor menor
/// que o procurado; 1, o menor maior. Empates ficam com o primeiro visitado.
fn nearest(v: &Vector, x: &Value, mode: i64, rev: bool) -> Option<usize> {
    let kx = kind(x)?;
    let mut best: Option<(usize, Value)> = None;
    let order: Box<dyn Iterator<Item = usize>> = if rev {
        Box::new((0..v.scan).rev())
    } else {
        Box::new(0..v.scan)
    };
    for i in order {
        let e = v.at(i);
        if kind(&e) != Some(kx) {
            continue;
        }
        let want = if mode < 0 {
            Ordering::Less
        } else {
            Ordering::Greater
        };
        if compare(&e, x) != want {
            continue;
        }
        let better = match &best {
            None => true,
            Some((_, b)) => compare(&e, b) == want.reverse(),
        };
        if better {
            best = Some((i, e));
        }
    }
    best.map(|(i, _)| i)
}

// ---- Referências ----

fn clamp_i(f: f64) -> i64 {
    f.clamp(-4e9, 4e9) as i64
}

fn offset(ev: &mut Eval, args: &[Expr]) -> Result<Range, ErrorKind> {
    if !(3..=5).contains(&args.len()) {
        return Err(ErrorKind::Value);
    }
    let base = match ev.reference(&args[0]) {
        Some(r) => r?,
        None => {
            return Err(match ev.scalar(&args[0]) {
                Value::Error(k) => k,
                _ => ErrorKind::Value,
            })
        }
    };
    let dr = clamp_i(ev.int(&args[1])?);
    let dc = clamp_i(ev.int(&args[2])?);
    let h = match Eval::opt(args, 3) {
        Some(e) => clamp_i(ev.int(e)?),
        None => i64::from(base.rows()),
    };
    let w = match Eval::opt(args, 4) {
        Some(e) => clamp_i(ev.int(e)?),
        None => i64::from(base.cols()),
    };
    if h < 0 || w < 0 {
        // Altura ou largura negativa: comportamento não confirmado.
        ev.unsupported();
        return Err(ErrorKind::Name);
    }
    if h == 0 || w == 0 {
        return Err(ErrorKind::Ref);
    }
    let r1 = i64::from(base.r1) + dr;
    let c1 = i64::from(base.c1) + dc;
    let (r2, c2) = (r1 + h - 1, c1 + w - 1);
    if r1 < 1 || c1 < 1 || r2 > i64::from(MAX_ROW) || c2 > i64::from(MAX_COL) {
        return Err(ErrorKind::Ref);
    }
    Ok(Range {
        sheet: base.sheet,
        r1: r1 as u32,
        c1: c1 as u32,
        r2: r2 as u32,
        c2: c2 as u32,
    })
}

/// Referência com todas as marcas `$`: as coordenadas escritas são as reais.
fn absolute(r: Reference) -> Reference {
    let abs = |c: Coord| Coord {
        row_abs: true,
        col_abs: true,
        ..c
    };
    match r {
        Reference::Cell(c) => Reference::Cell(abs(c)),
        Reference::Area(a, b, k) => Reference::Area(abs(a), abs(b), k),
    }
}

fn indirect(ev: &mut Eval, args: &[Expr]) -> Result<Range, ErrorKind> {
    if !(1..=2).contains(&args.len()) {
        return Err(ErrorKind::Value);
    }
    let text = ev.text(&args[0])?;
    let a1 = match args.get(1) {
        None => true,
        // Argumento vazio vale FALSO.
        Some(Expr::Missing) => false,
        Some(e) => ev.boolean(e)?,
    };
    if !a1 {
        // Estilo L1C1 no texto: não reproduzido.
        ev.unsupported();
        return Err(ErrorKind::Name);
    }
    let e = parse(&text, Locale::En).map_err(|_| ErrorKind::Ref)?;
    let def;
    let e = match &e {
        Expr::Name(n) => {
            def = ev.ctx.name(n, ev.sheet).ok_or(ErrorKind::Ref)?;
            &*def
        }
        e => e,
    };
    match e {
        Expr::Ref { sheet, r } => ev.resolve(sheet.as_deref(), &absolute(*r)),
        _ => Err(ErrorKind::Ref),
    }
}

/// Seleção de ÍNDICE: (linha inicial, final, coluna inicial, final), a
/// partir de 0.
fn index_sel(
    ev: &mut Eval,
    args: &[Expr],
    rows: usize,
    cols: usize,
) -> Result<(usize, usize, usize, usize), ErrorKind> {
    let row_arg = match Eval::opt(args, 1) {
        Some(e) => Some(ev.int(e)?),
        None => None,
    };
    let col_arg = match Eval::opt(args, 2) {
        Some(e) => Some(ev.int(e)?),
        None => None,
    };
    if let Some(e) = Eval::opt(args, 3) {
        let area = ev.int(e)?;
        if area < 1.0 {
            return Err(ErrorKind::Value);
        }
        if area > 1.0 {
            // Várias áreas: o motor só tem referências de uma área.
            ev.unsupported();
            return Err(ErrorKind::Name);
        }
    }
    // Argumento omitido vale 0 (linha/coluna inteira); num vetor linha, o
    // índice único é a coluna.
    let (r, c) = match col_arg {
        Some(c) => (row_arg.unwrap_or(0.0), c),
        None if rows == 1 => (0.0, row_arg.unwrap_or(0.0)),
        None => (row_arg.unwrap_or(0.0), 0.0),
    };
    if r < 0.0 || c < 0.0 {
        return Err(ErrorKind::Value);
    }
    if r > rows as f64 || c > cols as f64 {
        return Err(ErrorKind::Ref);
    }
    let (r, c) = (r as usize, c as usize);
    let (r1, r2) = if r == 0 {
        (0, rows - 1)
    } else {
        (r - 1, r - 1)
    };
    let (c1, c2) = if c == 0 {
        (0, cols - 1)
    } else {
        (c - 1, c - 1)
    };
    Ok((r1, r2, c1, c2))
}

fn index_ref(ev: &mut Eval, args: &[Expr]) -> Option<Result<Range, ErrorKind>> {
    if !(2..=4).contains(&args.len()) {
        return None;
    }
    let base = match ev.reference(&args[0])? {
        Ok(r) => r,
        Err(k) => return Some(Err(k)),
    };
    let sel = index_sel(ev, args, base.rows() as usize, base.cols() as usize);
    Some(sel.map(|(r1, r2, c1, c2)| Range {
        sheet: base.sheet,
        r1: base.r1 + r1 as u32,
        r2: base.r1 + r2 as u32,
        c1: base.c1 + c1 as u32,
        c2: base.c1 + c2 as u32,
    }))
}

/// ÍNDICE sobre matriz (constante ou calculada).
fn index(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 4);
    let arg = ev.arg(&args[0]);
    if let Arg::Value(Value::Error(k)) = arg {
        return Value::Error(k);
    }
    let (rows, cols) = Eval::dims(&arg);
    let (r1, r2, c1, c2) = tri!(index_sel(ev, args, rows, cols));
    if r1 == r2 && c1 == c2 {
        return filled(ev.at(&arg, r1, c1));
    }
    let mut data = Vec::with_capacity((r2 - r1 + 1) * (c2 - c1 + 1));
    for r in r1..=r2 {
        for c in c1..=c2 {
            data.push(filled(ev.at(&arg, r, c)));
        }
    }
    Value::Array(Rc::new(Array::new(r2 - r1 + 1, c2 - c1 + 1, data)))
}

fn choose_index(ev: &mut Eval, args: &[Expr]) -> Result<usize, ErrorKind> {
    let i = ev.int(&args[0])?;
    if i < 1.0 || i >= args.len() as f64 {
        return Err(ErrorKind::Value);
    }
    Ok(i as usize)
}

fn choose(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 254);
    let i = tri!(choose_index(ev, args));
    ev.eval(&args[i])
}

fn choose_ref(ev: &mut Eval, args: &[Expr]) -> Option<Result<Range, ErrorKind>> {
    if args.len() < 2 {
        return None;
    }
    let i = choose_index(ev, args).ok()?;
    ev.reference(&args[i])
}

// ---- LIN, COL, LINS, COLS ----

fn row_col(ev: &mut Eval, args: &[Expr], is_row: bool) -> Value {
    arity!(args, 0, 1);
    let Some(e) = Eval::opt(args, 0) else {
        return Value::Number(f64::from(if is_row { ev.row } else { ev.col }));
    };
    let r = match ev.reference(e) {
        Some(r) => tri!(r),
        None => {
            return match ev.scalar(e) {
                Value::Error(k) => Value::Error(k),
                _ => Value::Error(ErrorKind::Value),
            }
        }
    };
    let (lo, n) = if is_row {
        (r.r1, r.rows())
    } else {
        (r.c1, r.cols())
    };
    if n == 1 {
        return Value::Number(f64::from(lo));
    }
    if n as usize > MAX_ARRAY_CELLS {
        return ev.unsupported();
    }
    let data = (0..n).map(|i| Value::Number(f64::from(lo + i))).collect();
    let (rows, cols) = if is_row {
        (n as usize, 1)
    } else {
        (1, n as usize)
    };
    Value::Array(Rc::new(Array::new(rows, cols, data)))
}

fn rows_cols(ev: &mut Eval, args: &[Expr], is_row: bool) -> Value {
    arity!(args, 1, 1);
    let arg = ev.arg(&args[0]);
    if let Arg::Value(Value::Error(k)) = arg {
        return Value::Error(k);
    }
    let (r, c) = Eval::dims(&arg);
    Value::Number((if is_row { r } else { c }) as f64)
}

// ---- ENDEREÇO ----

/// Nome de aba como vai no endereço: entre apóstrofos quando precisa.
fn sheet_prefix(name: &str) -> String {
    fn r1c1_like(s: &str) -> bool {
        let s = s.to_lowercase();
        let mut it = s.chars().peekable();
        let mut saw = false;
        for letter in ['r', 'c'] {
            if it.peek() == Some(&letter) {
                it.next();
                saw = true;
                while it.peek().is_some_and(char::is_ascii_digit) {
                    it.next();
                }
            }
        }
        saw && it.next().is_none()
    }
    let plain = !name.is_empty()
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !name.chars().next().is_some_and(|c| c.is_ascii_digit())
        && parse_ref(name).is_none()
        && !r1c1_like(name);
    if plain {
        format!("{name}!")
    } else {
        format!("'{}'!", name.replace('\'', "''"))
    }
}

fn address(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 5);
    let row = tri!(ev.int(&args[0]));
    let col = tri!(ev.int(&args[1]));
    let abs = match Eval::opt(args, 2) {
        Some(e) => tri!(ev.int(e)),
        None => 1.0,
    };
    let a1 = match Eval::opt(args, 3) {
        Some(e) => tri!(ev.boolean(e)),
        None => true,
    };
    let sheet = match Eval::opt(args, 4) {
        Some(e) => Some(tri!(ev.text(e))),
        None => None,
    };
    if !(1.0..=f64::from(MAX_ROW)).contains(&row)
        || !(1.0..=f64::from(MAX_COL)).contains(&col)
        || !(1.0..=4.0).contains(&abs)
    {
        return Value::Error(ErrorKind::Value);
    }
    let (row, col, abs) = (row as u32, col as u32, abs as u8);
    let text = if a1 {
        let c = col_name(col);
        let (ca, ra) = match abs {
            1 => ("$", "$"),
            2 => ("", "$"),
            3 => ("$", ""),
            _ => ("", ""),
        };
        format!("{ca}{c}{ra}{row}")
    } else {
        let r = if abs == 1 || abs == 2 {
            format!("R{row}")
        } else {
            format!("R[{row}]")
        };
        let c = if abs == 1 || abs == 3 {
            format!("C{col}")
        } else {
            format!("C[{col}]")
        };
        format!("{r}{c}")
    };
    match sheet {
        Some(s) => Value::text(format!("{}{text}", sheet_prefix(&s))),
        None => Value::text(text),
    }
}

// ---- PROCV, PROCH, PROC, CORRESP ----

/// PROCV / PROCH. Aproximado (padrão): busca binária; exato: curingas em
/// texto.
fn v_h_lookup(ev: &mut Eval, args: &[Expr], vertical: bool) -> Value {
    arity!(args, 3, 4);
    let x = tri!(needle(ev, &args[0]));
    let t = tri!(Table::new(ev, &args[1]));
    let idx = tri!(ev.int(&args[2]));
    // Argumento vazio vale FALSO.
    let approx = match args.get(3) {
        None => true,
        Some(Expr::Missing) => false,
        Some(e) => tri!(ev.boolean(e)),
    };
    let extent = if vertical { t.cols } else { t.rows };
    if idx < 1.0 {
        return Value::Error(ErrorKind::Value);
    }
    if idx > extent as f64 {
        return Value::Error(ErrorKind::Ref);
    }
    let v = Vector::new(&t, !vertical, 0);
    let pos = if approx {
        last_before(&v, &x, true)
    } else {
        find_exact(&v, &x, true, false)
    };
    let Some(i) = pos else {
        return Value::Error(ErrorKind::NA);
    };
    let k = idx as usize - 1;
    filled(if vertical { t.get(i, k) } else { t.get(k, i) })
}

/// CORRESP(valor; matriz; [tipo]).
fn match_(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 3);
    let x = tri!(needle(ev, &args[0]));
    let t = tri!(Table::new(ev, &args[1]));
    let kind_arg = match args.get(2) {
        None => 1.0,
        Some(Expr::Missing) => 0.0,
        Some(e) => tri!(ev.number(e)),
    };
    let Some(v) = Vector::one_d(&t) else {
        return Value::Error(ErrorKind::NA);
    };
    let pos = if kind_arg == 0.0 {
        find_exact(&v, &x, true, false)
    } else {
        last_before(&v, &x, kind_arg > 0.0)
    };
    pos.map_or(Value::Error(ErrorKind::NA), |i| {
        Value::Number((i + 1) as f64)
    })
}

/// PROC: forma vetorial (com vetor de resultado) e matricial.
fn lookup(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 3);
    let x = tri!(needle(ev, &args[0]));
    let t = tri!(Table::new(ev, &args[1]));
    if args.len() == 3 {
        let res = tri!(Table::new(ev, &args[2]));
        let (Some(v), Some(rv)) = (Vector::one_d(&t), Vector::one_d(&res)) else {
            // Vetor de procura com mais de uma dimensão: não reproduzido.
            return ev.unsupported();
        };
        return match last_before(&v, &x, true) {
            Some(i) if i < rv.n => filled(rv.at(i)),
            _ => Value::Error(ErrorKind::NA),
        };
    }
    // Matriz mais larga que alta: procura na primeira linha e devolve a
    // última; senão, primeira coluna e última coluna.
    let wide = t.cols > t.rows;
    let v = Vector::new(&t, wide, 0);
    match last_before(&v, &x, true) {
        Some(i) => filled(if wide {
            t.get(t.rows - 1, i)
        } else {
            t.get(i, t.cols - 1)
        }),
        None => Value::Error(ErrorKind::NA),
    }
}

fn transpose(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 1);
    let arg = ev.arg(&args[0]);
    if let Arg::Value(Value::Error(k)) = arg {
        return Value::Error(k);
    }
    let a = ev.array(&arg);
    let mut data = Vec::with_capacity(a.data.len());
    for r in 0..a.cols {
        for c in 0..a.rows {
            data.push(a.get(c, r).clone());
        }
    }
    Value::Array(Rc::new(Array::new(a.cols, a.rows, data)))
}

// ---- PROCX, CORRESPX ----

/// Posição em XLOOKUP/XMATCH. `mode`: 0 exato, -1 exato ou menor, 1 exato
/// ou maior, 2 curingas. `search`: 1 e -1 linear, 2 e -2 binária.
fn x_position(ev: &mut Eval, v: &Vector, x: &Value, mode: i64, search: i64) -> Option<usize> {
    let kx = kind(x)?;
    if search.abs() == 1 {
        let rev = search < 0;
        if let Some(i) = find_exact(v, x, mode == 2, rev) {
            return Some(i);
        }
        return if mode == -1 || mode == 1 {
            nearest(v, x, mode, rev)
        } else {
            None
        };
    }
    if mode == 2 {
        // Curingas com busca binária: não reproduzido.
        ev.unsupported();
        return None;
    }
    let asc = search == 2;
    let prev = last_before(v, x, asc);
    if let Some(i) = prev {
        if compare(&v.at(i), x) == Ordering::Equal {
            return Some(i);
        }
    }
    let next = || next_comparable(v, prev.map_or(0, |i| i + 1), kx);
    match (mode, asc) {
        (-1, true) | (1, false) => prev,
        (1, true) | (-1, false) => next(),
        _ => None,
    }
}

/// Lê os modos de PROCX/CORRESPX.
fn x_modes(ev: &mut Eval, args: &[Expr], mode_at: usize) -> Result<(i64, i64), ErrorKind> {
    let mode = match Eval::opt(args, mode_at) {
        Some(e) => ev.int(e)? as i64,
        None => 0,
    };
    let search = match Eval::opt(args, mode_at + 1) {
        Some(e) => ev.int(e)? as i64,
        None => 1,
    };
    if !(-1..=2).contains(&mode) || !matches!(search, 1 | -1 | 2 | -2) {
        return Err(ErrorKind::Value);
    }
    Ok((mode, search))
}

fn xmatch(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 4);
    let x = tri!(needle(ev, &args[0]));
    let t = tri!(Table::new(ev, &args[1]));
    let (mode, search) = tri!(x_modes(ev, args, 2));
    let Some(v) = Vector::one_d(&t) else {
        return Value::Error(ErrorKind::Value);
    };
    match x_position(ev, &v, &x, mode, search) {
        Some(i) => Value::Number((i + 1) as f64),
        None => Value::Error(ErrorKind::NA),
    }
}

fn xlookup(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 3, 6);
    let x = tri!(needle(ev, &args[0]));
    let t = tri!(Table::new(ev, &args[1]));
    let ret = tri!(Table::new(ev, &args[2]));
    let (mode, search) = tri!(x_modes(ev, args, 4));
    let Some(v) = Vector::one_d(&t) else {
        return Value::Error(ErrorKind::Value);
    };
    // Procura em coluna devolve linhas do retorno; em linha, colunas.
    let by_row = t.cols == 1;
    if (by_row && ret.rows != v.n) || (!by_row && ret.cols != v.n) {
        return Value::Error(ErrorKind::Value);
    }
    let Some(i) = x_position(ev, &v, &x, mode, search) else {
        return match Eval::opt(args, 3) {
            Some(e) => ev.eval(e),
            None => Value::Error(ErrorKind::NA),
        };
    };
    let (rows, cols) = if by_row { (1, ret.cols) } else { (ret.rows, 1) };
    let mut data = Vec::with_capacity(rows * cols);
    for k in 0..rows.max(cols) {
        data.push(filled(if by_row { ret.get(i, k) } else { ret.get(k, i) }));
    }
    if data.len() == 1 {
        return data.remove(0);
    }
    Value::Array(Rc::new(Array::new(rows, cols, data)))
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use crate::formula::value::{ErrorKind, Value};

    /// A1:A5 = 10,20,30,40,50; B1:B5 = a..e; C1:C3 = 1..3; D1:F1 = 5,15,25
    fn sample() -> Ctx {
        ctx(&[
            ("A1", n(10.0)),
            ("A2", n(20.0)),
            ("A3", n(30.0)),
            ("A4", n(40.0)),
            ("A5", n(50.0)),
            ("B1", t("a")),
            ("B2", t("b")),
            ("B3", t("c")),
            ("B4", t("d")),
            ("B5", t("e")),
            ("C1", n(1.0)),
            ("C2", n(2.0)),
            ("C3", n(3.0)),
            ("D1", n(5.0)),
            ("E1", n(15.0)),
            ("F1", n(25.0)),
            ("H1", t("Apple")),
            ("H2", t("banana")),
            ("H3", t("Cherry")),
            ("I1", n(1.0)),
            ("I2", n(2.0)),
            ("I3", n(3.0)),
            ("Sheet2!A1", n(99.0)),
            ("Sheet2!B2", t("z")),
        ])
    }

    fn na() -> Value {
        err(ErrorKind::NA)
    }

    #[test]
    fn match_types() {
        let c = sample();
        assert_num(&eval(&c, "MATCH(30,A1:A5,0)"), 3.0);
        assert_eq!(eval(&c, "MATCH(35,A1:A5,0)"), na());
        assert_num(&eval(&c, "MATCH(35,A1:A5,1)"), 3.0);
        assert_num(&eval(&c, "MATCH(35,A1:A5)"), 3.0);
        assert_num(&eval(&c, "MATCH(50,A1:A5,1)"), 5.0);
        assert_num(&eval(&c, "MATCH(1000,A1:A5,1)"), 5.0);
        assert_eq!(eval(&c, "MATCH(5,A1:A5,1)"), na());
        assert_num(&eval(&c, "MATCH(\"C\",B1:B5,0)"), 3.0);
        assert_num(&eval(&c, "MATCH(\"c\",B1:B5,1)"), 3.0);
        assert_eq!(eval(&c, "MATCH(\"30\",A1:A5,0)"), na());
        assert_num(&eval(&c, "MATCH(15,D1:F1,0)"), 2.0);
        assert_num(&eval(&c, "MATCH(20,{50,40,30,20,10},-1)"), 4.0);
        assert_num(&eval(&c, "MATCH(35,{50,40,30,20,10},-1)"), 2.0);
        assert_num(&eval(&c, "MATCH(\"b*\",H1:H3,0)"), 2.0);
        assert_num(&eval(&c, "MATCH(\"?herry\",H1:H3,0)"), 3.0);
        assert_num(&eval(&c, "MATCH(\"BANANA\",H1:H3,0)"), 2.0);
        assert_eq!(eval(&c, "MATCH(1,A1:C5,0)"), na());
        assert_eq!(eval(&c, "MATCH(1/0,A1:A5,0)"), err(ErrorKind::Div0));
    }

    #[test]
    fn match_with_whole_column_and_blanks() {
        let c = sample();
        assert_num(&eval(&c, "MATCH(40,A:A,0)"), 4.0);
        assert_num(&eval(&c, "MATCH(45,A:A,1)"), 4.0);
        // Vazias no fim e texto misturado não atrapalham a busca binária.
        assert_num(&eval(&c, "MATCH(35,A1:A100,1)"), 3.0);
        assert_num(&eval(&c, "MATCH(35,{10,20,30,\"x\",\"y\"},1)"), 3.0);
        assert_eq!(eval(&c, "MATCH(\"x\",A:A,0)"), na());
    }

    #[test]
    fn vlookup_hlookup() {
        let c = sample();
        assert_eq!(eval(&c, "VLOOKUP(30,A1:B5,2,FALSE)"), t("c"));
        assert_eq!(eval(&c, "VLOOKUP(35,A1:B5,2)"), t("c"));
        assert_eq!(eval(&c, "VLOOKUP(35,A1:B5,2,TRUE)"), t("c"));
        assert_eq!(eval(&c, "VLOOKUP(35,A1:B5,2,FALSE)"), na());
        assert_eq!(eval(&c, "VLOOKUP(5,A1:B5,2)"), na());
        assert_eq!(eval(&c, "VLOOKUP(30,A1:B5,2,)"), t("c"));
        assert_eq!(eval(&c, "VLOOKUP(30,A1:B5,0,FALSE)"), err(ErrorKind::Value));
        assert_eq!(eval(&c, "VLOOKUP(30,A1:B5,3,FALSE)"), err(ErrorKind::Ref));
        assert_eq!(eval(&c, "VLOOKUP(\"CHERRY\",H1:I3,2,FALSE)"), n(3.0));
        assert_eq!(eval(&c, "VLOOKUP(\"ch*\",H1:I3,2,FALSE)"), n(3.0));
        assert_eq!(eval(&c, "VLOOKUP(2,{1,\"a\";2,\"b\";3,\"c\"},2,0)"), t("b"));
        assert_eq!(eval(&c, "VLOOKUP(30,A:B,2,0)"), t("c"));
        assert_eq!(eval(&c, "VLOOKUP(40,A1:C5,3,0)"), n(0.0));
        assert_eq!(eval(&c, "VLOOKUP(1/0,A1:B5,2,0)"), err(ErrorKind::Div0));
        assert_eq!(eval(&c, "HLOOKUP(15,D1:F1,1,FALSE)"), n(15.0));
        assert_eq!(eval(&c, "HLOOKUP(20,D1:F1,1)"), n(15.0));
        assert_eq!(
            eval(&c, "HLOOKUP(3,{1,2,3;\"a\",\"b\",\"c\"},2,FALSE)"),
            t("c")
        );
        assert_eq!(
            eval(&c, "HLOOKUP(3,{1,2,3;\"a\",\"b\",\"c\"},3,FALSE)"),
            err(ErrorKind::Ref)
        );
        assert_eq!(
            eval(&c, "HLOOKUP(4,{1,2,3;\"a\",\"b\",\"c\"},2,FALSE)"),
            na()
        );
    }

    #[test]
    fn lookup_forms() {
        let c = sample();
        assert_eq!(eval(&c, "LOOKUP(35,A1:A5,B1:B5)"), t("c"));
        assert_eq!(eval(&c, "LOOKUP(50,A1:A5,B1:B5)"), t("e"));
        assert_eq!(eval(&c, "LOOKUP(5,A1:A5,B1:B5)"), na());
        assert_eq!(eval(&c, "LOOKUP(2,{1,2,3},{\"x\",\"y\",\"z\"})"), t("y"));
        assert_eq!(eval(&c, "LOOKUP(2.5,{1,2,3},{\"x\",\"y\",\"z\"})"), t("y"));
        assert_eq!(eval(&c, "LOOKUP(20,A1:B5)"), t("b"));
        assert_eq!(eval(&c, "LOOKUP(6,D1:F1)"), n(5.0));
        assert_eq!(eval(&c, "LOOKUP(3,{1,2,3;4,5,6})"), n(6.0));
        assert_eq!(eval(&c, "LOOKUP(2,{1,2,3},{\"x\",\"y\"})"), t("y"));
        assert_eq!(eval(&c, "LOOKUP(3,{1,2,3},{\"x\",\"y\"})"), na());
    }

    #[test]
    fn xlookup_xmatch() {
        let c = sample();
        assert_eq!(eval(&c, "XLOOKUP(30,A1:A5,B1:B5)"), t("c"));
        assert_eq!(eval(&c, "XLOOKUP(35,A1:A5,B1:B5)"), na());
        assert_eq!(eval(&c, "XLOOKUP(35,A1:A5,B1:B5,\"no\")"), t("no"));
        assert_eq!(eval(&c, "XLOOKUP(35,A1:A5,B1:B5,,-1)"), t("c"));
        assert_eq!(eval(&c, "XLOOKUP(35,A1:A5,B1:B5,,1)"), t("d"));
        assert_eq!(eval(&c, "XLOOKUP(5,A1:A5,B1:B5,,-1)"), na());
        assert_eq!(eval(&c, "XLOOKUP(\"b*\",H1:H3,I1:I3,,2)"), n(2.0));
        assert_eq!(eval(&c, "XLOOKUP(\"B*\",H1:H3,I1:I3,,0)"), na());
        assert_eq!(
            eval(&c, "XLOOKUP(1,{1,2,1},{\"p\",\"q\",\"r\"},,0,-1)"),
            t("r")
        );
        assert_eq!(eval(&c, "XLOOKUP(1,{1,2,1},{\"p\",\"q\",\"r\"})"), t("p"));
        assert_eq!(eval(&c, "XLOOKUP(30,A1:A5,B1:B5,,0,2)"), t("c"));
        assert_eq!(eval(&c, "XLOOKUP(35,A1:A5,B1:B5,,-1,2)"), t("c"));
        assert_eq!(eval(&c, "XLOOKUP(35,A1:A5,B1:B5,,1,2)"), t("d"));
        assert_eq!(
            eval(&c, "XLOOKUP(35,{50,40,30,20,10},{1,2,3,4,5},,-1,-2)"),
            n(3.0)
        );
        assert_eq!(
            eval(&c, "XLOOKUP(35,{50,40,30,20,10},{1,2,3,4,5},,1,-2)"),
            n(2.0)
        );
        assert_eq!(eval(&c, "XLOOKUP(15,D1:F1,A1:C1)"), t("a"));
        assert_eq!(eval(&c, "XLOOKUP(30,A1:A5,B1:B4)"), err(ErrorKind::Value));
        assert_eq!(
            eval(&c, "XLOOKUP(30,A1:A5,B1:B5,,5)"),
            err(ErrorKind::Value)
        );
        assert_eq!(
            eval(&c, "XLOOKUP(30,A1:A5,B1:B5,,0,3)"),
            err(ErrorKind::Value)
        );
        assert_num(&eval(&c, "XMATCH(30,A1:A5)"), 3.0);
        assert_eq!(eval(&c, "XMATCH(35,A1:A5)"), na());
        assert_num(&eval(&c, "XMATCH(35,A1:A5,-1)"), 3.0);
        assert_num(&eval(&c, "XMATCH(35,A1:A5,1)"), 4.0);
        assert_num(&eval(&c, "XMATCH(\"c*\",H1:H3,2)"), 3.0);
        assert_num(&eval(&c, "XMATCH(1,{1,2,1},0,-1)"), 3.0);
        assert_num(&eval(&c, "XMATCH(40,A1:A5,0,2)"), 4.0);
        assert_eq!(eval(&c, "XMATCH(40,A1:C5)"), err(ErrorKind::Value));
    }

    #[test]
    fn xlookup_returns_rows_and_columns() {
        let c = sample();
        // Retorno 2D com procura em coluna: linha inteira.
        let v = eval(&c, "INDEX(XLOOKUP(30,A1:A5,A1:C5),1,1)");
        assert_eq!(v, n(30.0));
        let v = eval(&c, "INDEX(XLOOKUP(30,A1:A5,A1:C5),1,2)");
        assert_eq!(v, t("c"));
        assert_eq!(eval(&c, "COLUMNS(XLOOKUP(30,A1:A5,A1:C5))"), n(3.0));
        assert_eq!(eval(&c, "ROWS(XLOOKUP(30,A1:A5,A1:C5))"), n(1.0));
    }

    #[test]
    fn index_forms() {
        let c = sample();
        assert_eq!(eval(&c, "INDEX(A1:B5,3,2)"), t("c"));
        assert_eq!(eval(&c, "INDEX(A1:A5,4)"), n(40.0));
        assert_eq!(eval(&c, "INDEX(D1:F1,2)"), n(15.0));
        assert_eq!(eval(&c, "INDEX(D1:F1,1,3)"), n(25.0));
        assert_eq!(eval(&c, "INDEX(D1:F1,,3)"), n(25.0));
        assert_eq!(eval(&c, "INDEX(A1:A5,6)"), err(ErrorKind::Ref));
        assert_eq!(eval(&c, "INDEX(A1:B5,1,3)"), err(ErrorKind::Ref));
        assert_eq!(eval(&c, "INDEX(A1:B5,-1,1)"), err(ErrorKind::Value));
        assert_eq!(eval(&c, "SUM(INDEX(A1:C5,0,1))"), n(150.0));
        assert_eq!(eval(&c, "SUM(INDEX(A1:C5,2,0))"), n(22.0));
        assert_eq!(eval(&c, "SUM(INDEX(A1:C5,2))"), n(22.0));
        assert_eq!(eval(&c, "INDEX({1,2;3,4},2,1)"), n(3.0));
        assert_eq!(eval(&c, "INDEX({1,2,3},2)"), n(2.0));
        assert_eq!(eval(&c, "INDEX({1,2;3,4},3,1)"), err(ErrorKind::Ref));
        assert_eq!(eval(&c, "INDEX(A1:A5,2,1,1)"), n(20.0));
        assert_eq!(eval(&c, "ROW(INDEX(A1:A5,3))"), n(3.0));
        assert_eq!(eval(&c, "INDEX(A1:A5,MATCH(40,A1:A5,0))"), n(40.0));
        assert!(try_eval(&c, "INDEX(A1:A5,2,1,2)").is_none());
    }

    #[test]
    fn offset_forms() {
        let c = sample();
        assert_eq!(eval(&c, "OFFSET(A1,2,1)"), t("c"));
        assert_eq!(eval(&c, "SUM(OFFSET(A1,1,0,3,1))"), n(90.0));
        assert_eq!(eval(&c, "SUM(OFFSET(A1:A2,1,0))"), n(50.0));
        assert_eq!(eval(&c, "OFFSET(A1,-1,0)"), err(ErrorKind::Ref));
        assert_eq!(eval(&c, "OFFSET(A1,0,-1)"), err(ErrorKind::Ref));
        assert_eq!(eval(&c, "OFFSET(A1,0,0,0,1)"), err(ErrorKind::Ref));
        assert_eq!(eval(&c, "OFFSET(A1,0,16384)"), err(ErrorKind::Ref));
        assert_eq!(eval(&c, "OFFSET(A1,,1)"), t("a"));
        assert_eq!(eval(&c, "OFFSET(5,1,1)"), err(ErrorKind::Value));
        assert_eq!(eval(&c, "ROWS(OFFSET(A1,0,0,3,2))"), n(3.0));
        assert_eq!(eval(&c, "COLUMNS(OFFSET(A1,0,0,3,2))"), n(2.0));
        assert_eq!(eval(&c, "OFFSET(Sheet2!A1,1,1)"), t("z"));
    }

    #[test]
    fn indirect_forms() {
        let mut c = sample();
        assert_eq!(eval(&c, "INDIRECT(\"A3\")"), n(30.0));
        assert_eq!(eval(&c, "INDIRECT(\"$A$3\")"), n(30.0));
        assert_eq!(eval(&c, "SUM(INDIRECT(\"A1:A3\"))"), n(60.0));
        assert_eq!(eval(&c, "INDIRECT(\"Sheet2!A1\")"), n(99.0));
        assert_eq!(eval(&c, "INDIRECT(\"'Sheet2'!B2\")"), t("z"));
        assert_eq!(eval(&c, "INDIRECT(\"A\"&2)"), n(20.0));
        assert_eq!(eval(&c, "INDIRECT(\"Nope!A1\")"), err(ErrorKind::Ref));
        assert_eq!(eval(&c, "INDIRECT(\"abc def\")"), err(ErrorKind::Ref));
        assert_eq!(eval(&c, "INDIRECT(\"\")"), err(ErrorKind::Ref));
        assert_eq!(eval(&c, "INDIRECT(\"A1\",TRUE)"), n(10.0));
        assert!(try_eval(&c, "INDIRECT(\"R1C1\",FALSE)").is_none());
        let def = crate::formula::parse("Sheet1!$A$2:$A$3", crate::formula::Locale::En).unwrap();
        c.names.insert("MYRANGE".into(), std::rc::Rc::new(def));
        assert_eq!(eval(&c, "SUM(INDIRECT(\"MyRange\"))"), n(50.0));
    }

    #[test]
    fn indirect_ignores_shared_offset() {
        use crate::formula::eval::Eval;
        let c = sample();
        let e = crate::formula::parse("INDIRECT(\"A3\")", crate::formula::Locale::En).unwrap();
        let v = Eval::new(&c, 0, 1000, 26).with_offset(5, 5).formula(&e);
        assert_eq!(v, Some(n(30.0)));
    }

    #[test]
    fn choose_forms() {
        let c = sample();
        assert_eq!(eval(&c, "CHOOSE(2,\"a\",\"b\",\"c\")"), t("b"));
        assert_eq!(eval(&c, "CHOOSE(2.9,\"a\",\"b\",\"c\")"), t("b"));
        assert_eq!(eval(&c, "CHOOSE(0,\"a\",\"b\")"), err(ErrorKind::Value));
        assert_eq!(eval(&c, "CHOOSE(3,\"a\",\"b\")"), err(ErrorKind::Value));
        assert_eq!(eval(&c, "CHOOSE(1,5,1/0)"), n(5.0));
        assert_eq!(eval(&c, "CHOOSE(2,5,1/0)"), err(ErrorKind::Div0));
        assert_eq!(eval(&c, "SUM(CHOOSE(2,A1:A2,A1:A5))"), n(150.0));
        assert_eq!(eval(&c, "ROW(CHOOSE(2,A1,A3))"), n(3.0));
    }

    #[test]
    fn row_column_rows_columns() {
        let c = sample();
        assert_eq!(eval(&c, "ROW()"), n(1000.0));
        assert_eq!(eval(&c, "COLUMN()"), n(26.0));
        assert_eq!(eval(&c, "ROW(B7)"), n(7.0));
        assert_eq!(eval(&c, "COLUMN(C7)"), n(3.0));
        assert!(try_eval(&c, "ROW(B7:C9)").is_none());
        assert_eq!(eval(&c, "SUM(ROW(B7:C9))"), n(24.0));
        assert_eq!(eval(&c, "SUM(COLUMN(B7:D9))"), n(9.0));
        assert_eq!(eval(&c, "ROWS(A1:B5)"), n(5.0));
        assert_eq!(eval(&c, "COLUMNS(A1:C5)"), n(3.0));
        assert_eq!(eval(&c, "ROWS(A:A)"), n(1_048_576.0));
        assert_eq!(eval(&c, "COLUMNS(1:1)"), n(16384.0));
        assert_eq!(eval(&c, "ROWS({1,2;3,4;5,6})"), n(3.0));
        assert_eq!(eval(&c, "COLUMNS({1,2;3,4;5,6})"), n(2.0));
        assert_eq!(eval(&c, "ROWS(5)"), n(1.0));
        assert_eq!(eval(&c, "ROW(5)"), err(ErrorKind::Value));
    }

    #[test]
    fn address_forms() {
        let c = sample();
        assert_eq!(eval(&c, "ADDRESS(2,3)"), t("$C$2"));
        assert_eq!(eval(&c, "ADDRESS(2,3,2)"), t("C$2"));
        assert_eq!(eval(&c, "ADDRESS(2,3,3)"), t("$C2"));
        assert_eq!(eval(&c, "ADDRESS(2,3,4)"), t("C2"));
        assert_eq!(eval(&c, "ADDRESS(2,3,1,FALSE)"), t("R2C3"));
        assert_eq!(eval(&c, "ADDRESS(2,3,2,FALSE)"), t("R2C[3]"));
        assert_eq!(eval(&c, "ADDRESS(2,3,3,FALSE)"), t("R[2]C3"));
        assert_eq!(eval(&c, "ADDRESS(2,3,4,FALSE)"), t("R[2]C[3]"));
        assert_eq!(eval(&c, "ADDRESS(1,28)"), t("$AB$1"));
        assert_eq!(eval(&c, "ADDRESS(1,1,1,TRUE,\"Sheet1\")"), t("Sheet1!$A$1"));
        assert_eq!(
            eval(&c, "ADDRESS(1,1,1,TRUE,\"Minha Aba\")"),
            t("'Minha Aba'!$A$1")
        );
        assert_eq!(
            eval(&c, "ADDRESS(1,1,4,TRUE,\"O'Brien\")"),
            t("'O''Brien'!A1")
        );
        assert_eq!(eval(&c, "ADDRESS(1,1,1,TRUE,\"2024\")"), t("'2024'!$A$1"));
        assert_eq!(eval(&c, "ADDRESS(1,1,1,TRUE,\"A1\")"), t("'A1'!$A$1"));
        assert_eq!(eval(&c, "ADDRESS(0,1)"), err(ErrorKind::Value));
        assert_eq!(eval(&c, "ADDRESS(1,16385)"), err(ErrorKind::Value));
        assert_eq!(eval(&c, "ADDRESS(1,1,5)"), err(ErrorKind::Value));
        assert_eq!(eval(&c, "ADDRESS(1048576,16384,4)"), t("XFD1048576"));
    }

    #[test]
    fn transpose_forms() {
        let c = sample();
        assert_eq!(eval(&c, "INDEX(TRANSPOSE(A1:A5),1,3)"), n(30.0));
        assert_eq!(eval(&c, "COLUMNS(TRANSPOSE(A1:A5))"), n(5.0));
        assert_eq!(eval(&c, "ROWS(TRANSPOSE(A1:A5))"), n(1.0));
        assert_eq!(eval(&c, "INDEX(TRANSPOSE({1,2,3;4,5,6}),3,2)"), n(6.0));
        assert_eq!(eval(&c, "ROWS(TRANSPOSE({1,2,3;4,5,6}))"), n(3.0));
        assert_eq!(eval(&c, "TRANSPOSE(5)"), n(5.0));
    }
}
