//! Funções de texto: LEN, LEFT, MID, FIND, SUBSTITUTE, TEXT, VALUE, CONCAT,
//! TEXTJOIN, TEXTBEFORE…
//!
//! Posições e comprimentos contam unidades UTF-16, como o Excel (um emoji
//! vale 2). Cortar um par substituto ao meio deixa a fórmula não calculada.
//! A maioria das funções escalares aplica-se elemento a elemento a matrizes.

use std::ops::ControlFlow;
use std::rc::Rc;

use super::{arity, tri};
use crate::formula::ast::Expr;
use crate::formula::eval::{to_number, to_text, Arg, Eval};
use crate::formula::locale::Locale;
use crate::formula::value::{Array, ErrorKind, Value};
use crate::numfmt;

/// Maior texto de uma célula.
const MAX_LEN: usize = 32_767;

type Res = Result<Value, ErrorKind>;
/// Função escalar: argumentos já sem matriz; `true` em `uns` = não calculada.
type Scalar = fn(&[Value], Locale, &mut bool) -> Res;

pub(super) fn call(ev: &mut Eval, name: &str, args: &[Expr]) -> Option<Value> {
    let (min, max, f): (usize, usize, Scalar) = match name {
        "LEN" => (1, 1, len),
        "LEFT" => (1, 2, left),
        "RIGHT" => (1, 2, right),
        "MID" => (3, 3, mid),
        "UPPER" => (1, 1, upper),
        "LOWER" => (1, 1, lower),
        "PROPER" => (1, 1, proper),
        "TRIM" => (1, 1, trim),
        "CLEAN" => (1, 1, clean),
        "CHAR" => (1, 1, char_),
        "CODE" => (1, 1, code),
        "UNICHAR" => (1, 1, unichar),
        "UNICODE" => (1, 1, unicode),
        "EXACT" => (2, 2, exact),
        "REPT" => (2, 2, rept),
        "FIND" => (2, 3, find),
        "SEARCH" => (2, 3, search),
        "SUBSTITUTE" => (3, 4, substitute),
        "REPLACE" => (4, 4, replace),
        "VALUE" => (1, 1, value),
        "NUMBERVALUE" => (1, 3, number_value),
        "FIXED" => (1, 3, fixed),
        "DOLLAR" => (1, 2, dollar),
        "TEXT" => return Some(text_call(ev, args)),
        "CONCAT" => return Some(concat(ev, args)),
        "CONCATENATE" => return Some(concatenate(ev, args)),
        "TEXTJOIN" => return Some(textjoin(ev, args)),
        "TEXTBEFORE" => return Some(text_split(ev, args, true)),
        "TEXTAFTER" => return Some(text_split(ev, args, false)),
        "T" => return Some(t_fn(ev, args)),
        _ => return None,
    };
    Some(elementwise(ev, args, min, max, f))
}

// ---- Infraestrutura ----

fn elementwise(ev: &mut Eval, args: &[Expr], min: usize, max: usize, f: Scalar) -> Value {
    arity!(args, min, max);
    let vals: Vec<Value> = args.iter().map(|e| ev.eval(e)).collect();
    if crate::formula::eval::too_big(&vals.iter().collect::<Vec<_>>()) {
        return ev.unsupported();
    }
    let loc = ev.locale();
    let mut uns = false;
    let v = lift_n(&vals, &mut |a| match f(a, loc, &mut uns) {
        Ok(v) => v,
        Err(k) => Value::Error(k),
    });
    if uns {
        return ev.unsupported();
    }
    v
}

/// Como `lift2`, para qualquer número de argumentos: escalar repete; linha
/// ou coluna únicas se repetem; fora do tamanho comum dá `#N/A`.
fn lift_n(vals: &[Value], f: &mut dyn FnMut(&[Value]) -> Value) -> Value {
    let (mut rows, mut cols, mut any) = (0, 0, false);
    for v in vals {
        if let Value::Array(a) = v {
            any = true;
            rows = rows.max(a.rows);
            cols = cols.max(a.cols);
        }
    }
    if !any {
        return f(vals);
    }
    let mut data = Vec::with_capacity(rows * cols);
    let mut buf: Vec<Value> = Vec::with_capacity(vals.len());
    for r in 0..rows {
        for c in 0..cols {
            buf.clear();
            let mut miss = false;
            for v in vals {
                match v {
                    Value::Array(a) => {
                        let rr = if a.rows == 1 { 0 } else { r };
                        let cc = if a.cols == 1 { 0 } else { c };
                        if rr < a.rows && cc < a.cols {
                            buf.push(a.get(rr, cc).clone());
                        } else {
                            miss = true;
                            break;
                        }
                    }
                    v => buf.push(v.clone()),
                }
            }
            data.push(if miss {
                Value::Error(ErrorKind::NA)
            } else {
                f(&buf)
            });
        }
    }
    Value::Array(Rc::new(Array::new(rows, cols, data)))
}

fn txt(a: &[Value], i: usize, loc: Locale) -> Result<Rc<str>, ErrorKind> {
    to_text(&a[i], loc)
}

fn num(a: &[Value], i: usize, loc: Locale) -> Result<f64, ErrorKind> {
    to_number(&a[i], loc)
}

/// Contagem truncada; negativa é `#VALUE!`.
fn count(a: &[Value], i: usize, loc: Locale) -> Result<usize, ErrorKind> {
    let n = num(a, i, loc)?.trunc();
    if n < 0.0 {
        return Err(ErrorKind::Value);
    }
    Ok(n.min(1e9) as usize)
}

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn too_long(s: &str) -> bool {
    s.len() > MAX_LEN && s.encode_utf16().count() > MAX_LEN
}

/// Texto a partir de unidades UTF-16; par substituto cortado: não calculada.
fn join16(v: &[u16], uns: &mut bool) -> Res {
    if v.len() > MAX_LEN {
        return Err(ErrorKind::Value);
    }
    match String::from_utf16(v) {
        Ok(s) => Ok(Value::text(s)),
        Err(_) => {
            *uns = true;
            Ok(Value::Empty)
        }
    }
}

fn out(s: String) -> Res {
    if too_long(&s) {
        Err(ErrorKind::Value)
    } else {
        Ok(Value::text(s))
    }
}

// ---- Tamanho e recortes ----

fn len(a: &[Value], loc: Locale, _: &mut bool) -> Res {
    Ok(Value::Number(txt(a, 0, loc)?.encode_utf16().count() as f64))
}

fn left(a: &[Value], loc: Locale, uns: &mut bool) -> Res {
    let t = txt(a, 0, loc)?;
    let n = if a.len() > 1 { count(a, 1, loc)? } else { 1 };
    let u = units(&t);
    join16(&u[..n.min(u.len())], uns)
}

fn right(a: &[Value], loc: Locale, uns: &mut bool) -> Res {
    let t = txt(a, 0, loc)?;
    let n = if a.len() > 1 { count(a, 1, loc)? } else { 1 };
    let u = units(&t);
    join16(&u[u.len() - n.min(u.len())..], uns)
}

fn mid(a: &[Value], loc: Locale, uns: &mut bool) -> Res {
    let t = txt(a, 0, loc)?;
    let start = num(a, 1, loc)?.trunc();
    let n = count(a, 2, loc)?;
    if start < 1.0 {
        return Err(ErrorKind::Value);
    }
    let u = units(&t);
    let from = (start - 1.0).min(1e9) as usize;
    if from >= u.len() {
        return Ok(Value::text(""));
    }
    join16(&u[from..u.len().min(from + n)], uns)
}

// ---- Transformações ----

/// Maiúscula de um caractere; se virar vários (ß), fica como está.
fn up1(c: char) -> char {
    let mut it = c.to_uppercase();
    match (it.next(), it.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

fn low1(c: char) -> char {
    let mut it = c.to_lowercase();
    match (it.next(), it.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

fn upper(a: &[Value], loc: Locale, _: &mut bool) -> Res {
    Ok(Value::text(
        txt(a, 0, loc)?.chars().map(up1).collect::<String>(),
    ))
}

fn lower(a: &[Value], loc: Locale, _: &mut bool) -> Res {
    Ok(Value::text(
        txt(a, 0, loc)?.chars().map(low1).collect::<String>(),
    ))
}

/// Primeira letra de cada palavra (após qualquer não-letra) em maiúscula.
fn proper(a: &[Value], loc: Locale, _: &mut bool) -> Res {
    let mut s = String::new();
    let mut start = true;
    for c in txt(a, 0, loc)?.chars() {
        if c.is_alphabetic() {
            s.push(if start { up1(c) } else { low1(c) });
            start = false;
        } else {
            s.push(c);
            start = true;
        }
    }
    Ok(Value::text(s))
}

/// Tira espaços (só U+0020) das pontas e reduz os internos a um.
fn trim(a: &[Value], loc: Locale, _: &mut bool) -> Res {
    let t = txt(a, 0, loc)?;
    Ok(Value::text(
        t.split(' ')
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
    ))
}

/// Remove os caracteres 0 a 31.
fn clean(a: &[Value], loc: Locale, _: &mut bool) -> Res {
    Ok(Value::text(
        txt(a, 0, loc)?
            .chars()
            .filter(|c| *c as u32 >= 32)
            .collect::<String>(),
    ))
}

/// Windows-1252, 0x80..=0x9F (os buracos mapeiam para o mesmo código).
const CP1252: [char; 32] = [
    '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}', '\u{178}',
];

fn char_(a: &[Value], loc: Locale, _: &mut bool) -> Res {
    let n = num(a, 0, loc)?.trunc();
    if !(1.0..=255.0).contains(&n) {
        return Err(ErrorKind::Value);
    }
    let n = n as u32;
    let c = match n {
        0x80..=0x9F => CP1252[(n - 0x80) as usize],
        _ => char::from_u32(n).unwrap_or('?'),
    };
    Ok(Value::text(c.to_string()))
}

fn code(a: &[Value], loc: Locale, uns: &mut bool) -> Res {
    let t = txt(a, 0, loc)?;
    let Some(c) = t.chars().next() else {
        return Err(ErrorKind::Value);
    };
    let n = c as u32;
    if n < 0x80 || (0xA0..=0xFF).contains(&n) {
        return Ok(Value::Number(f64::from(n)));
    }
    match CP1252.iter().position(|x| *x == c) {
        Some(i) => Ok(Value::Number(f64::from(0x80 + i as u32))),
        None => {
            // Fora do 1252 o Excel devolve outro código (não confirmado).
            *uns = true;
            Ok(Value::Empty)
        }
    }
}

fn unichar(a: &[Value], loc: Locale, uns: &mut bool) -> Res {
    let n = num(a, 0, loc)?.trunc();
    if !(1.0..=1_114_111.0).contains(&n) {
        return Err(ErrorKind::Value);
    }
    match char::from_u32(n as u32) {
        Some(c) => Ok(Value::text(c.to_string())),
        None => {
            // Substitutos: erro do Excel não confirmado.
            *uns = true;
            Ok(Value::Empty)
        }
    }
}

fn unicode(a: &[Value], loc: Locale, _: &mut bool) -> Res {
    match txt(a, 0, loc)?.chars().next() {
        Some(c) => Ok(Value::Number(f64::from(c as u32))),
        None => Err(ErrorKind::Value),
    }
}

fn exact(a: &[Value], loc: Locale, _: &mut bool) -> Res {
    let x = txt(a, 0, loc)?;
    let y = txt(a, 1, loc)?;
    Ok(Value::Bool(x == y))
}

fn rept(a: &[Value], loc: Locale, _: &mut bool) -> Res {
    let t = txt(a, 0, loc)?;
    let n = count(a, 1, loc)?;
    if t.is_empty() || n == 0 {
        return Ok(Value::text(""));
    }
    if t.encode_utf16().count().saturating_mul(n) > MAX_LEN {
        return Err(ErrorKind::Value);
    }
    Ok(Value::text(t.repeat(n)))
}

// ---- Busca e troca ----

fn find(a: &[Value], loc: Locale, uns: &mut bool) -> Res {
    let f = units(&txt(a, 0, loc)?);
    let w = units(&txt(a, 1, loc)?);
    let start = if a.len() > 2 {
        num(a, 2, loc)?.trunc()
    } else {
        1.0
    };
    if start < 1.0 || start > w.len() as f64 + 1.0 {
        return Err(ErrorKind::Value);
    }
    let from = start as usize - 1;
    if from == w.len() {
        // Início logo após o fim: comportamento do Excel não confirmado
        // para o texto procurado vazio.
        if f.is_empty() {
            *uns = true;
            return Ok(Value::Empty);
        }
        return Err(ErrorKind::Value);
    }
    if f.is_empty() {
        return Ok(Value::Number(start));
    }
    if f.len() > w.len() - from {
        return Err(ErrorKind::Value);
    }
    for i in from..=w.len() - f.len() {
        if w[i..i + f.len()] == f[..] {
            return Ok(Value::Number((i + 1) as f64));
        }
    }
    Err(ErrorKind::Value)
}

#[derive(Clone, Copy, PartialEq)]
enum Tok {
    One,
    Ch(char),
}

/// Padrão de SEARCH: segmentos separados por `*` (`?` e `~` como no Excel).
fn segments(pat: &str) -> Vec<Vec<Tok>> {
    let mut segs = vec![Vec::new()];
    let mut it = pat.chars();
    while let Some(c) = it.next() {
        match c {
            '*' => segs.push(Vec::new()),
            '?' => segs.last_mut().into_iter().for_each(|s| s.push(Tok::One)),
            '~' => {
                let n = it.next().unwrap_or('~');
                segs.last_mut()
                    .into_iter()
                    .for_each(|s| s.push(Tok::Ch(low1(n))));
            }
            c => segs
                .last_mut()
                .into_iter()
                .for_each(|s| s.push(Tok::Ch(low1(c)))),
        }
    }
    segs
}

fn seg_at(seg: &[Tok], hay: &[char], at: usize) -> bool {
    at + seg.len() <= hay.len()
        && seg.iter().zip(&hay[at..]).all(|(t, h)| match t {
            Tok::One => true,
            Tok::Ch(c) => c == h,
        })
}

/// Algum prefixo de `hay[s..]` casa com o padrão?
fn prefix_match(segs: &[Vec<Tok>], hay: &[char], s: usize) -> bool {
    let mut pos = s;
    for (i, seg) in segs.iter().enumerate() {
        if i == 0 {
            if !seg_at(seg, hay, pos) {
                return false;
            }
            pos += seg.len();
        } else {
            match (pos..=hay.len()).find(|&p| seg_at(seg, hay, p)) {
                Some(p) => pos = p + seg.len(),
                None => return false,
            }
        }
    }
    true
}

fn search(a: &[Value], loc: Locale, uns: &mut bool) -> Res {
    let f = txt(a, 0, loc)?;
    let w = txt(a, 1, loc)?;
    let start = if a.len() > 2 {
        num(a, 2, loc)?.trunc()
    } else {
        1.0
    };
    let total = w.encode_utf16().count();
    if start < 1.0 || start > total as f64 + 1.0 {
        return Err(ErrorKind::Value);
    }
    let from16 = start as usize - 1;
    if from16 == total {
        // Início logo após o fim: não confirmado.
        *uns = true;
        return Ok(Value::Empty);
    }
    let hay: Vec<char> = w.chars().map(low1).collect();
    let mut off = Vec::with_capacity(hay.len() + 1);
    let mut acc = 0;
    for c in w.chars() {
        off.push(acc);
        acc += c.len_utf16();
    }
    off.push(acc);
    let Some(first) = off.iter().position(|&o| o == from16) else {
        *uns = true;
        return Ok(Value::Empty);
    };
    let segs = segments(&f);
    for (s, o) in off.iter().enumerate().take(hay.len()).skip(first) {
        if prefix_match(&segs, &hay, s) {
            return Ok(Value::Number((o + 1) as f64));
        }
    }
    Err(ErrorKind::Value)
}

fn substitute(a: &[Value], loc: Locale, uns: &mut bool) -> Res {
    let t = txt(a, 0, loc)?;
    let old = txt(a, 1, loc)?;
    let new = txt(a, 2, loc)?;
    let inst = if a.len() > 3 {
        let n = num(a, 3, loc)?.trunc();
        if n < 1.0 {
            return Err(ErrorKind::Value);
        }
        Some(n.min(1e9) as usize)
    } else {
        None
    };
    if old.is_empty() {
        return Ok(Value::Text(t));
    }
    let s = match inst {
        None => t.replace(&*old, &new),
        Some(n) => {
            // Ocorrências que se sobrepõem ("aa" em "aaa"): contagem do
            // Excel não confirmada.
            let o: Vec<char> = old.chars().collect();
            if n > 1 && (1..o.len()).any(|k| o[..k] == o[o.len() - k..]) {
                *uns = true;
                return Ok(Value::Empty);
            }
            match t.match_indices(&*old).nth(n - 1) {
                Some((i, m)) => format!("{}{}{}", &t[..i], new, &t[i + m.len()..]),
                None => t.to_string(),
            }
        }
    };
    out(s)
}

fn replace(a: &[Value], loc: Locale, uns: &mut bool) -> Res {
    let t = txt(a, 0, loc)?;
    let start = num(a, 1, loc)?.trunc();
    let n = num(a, 2, loc)?.trunc();
    let new = txt(a, 3, loc)?;
    if start < 1.0 || n < 0.0 {
        return Err(ErrorKind::Value);
    }
    let u = units(&t);
    let st = ((start - 1.0).min(1e9) as usize).min(u.len());
    let end = u.len().min(st + n.min(1e9) as usize);
    let mut r: Vec<u16> = u[..st].to_vec();
    r.extend(new.encode_utf16());
    r.extend_from_slice(&u[end..]);
    join16(&r, uns)
}

// ---- Texto e número ----

/// Texto como número: `Num`, erro (`Bad`) ou algo que o Excel talvez leia
/// como data/hora ou de outra forma (`Unsure`).
enum Parsed {
    Num(f64),
    Bad,
    Unsure,
}

fn all_digits(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit())
}

/// Número sem sinal nem `%`: milhar, decimal e expoente. Com `strict`, o
/// separador de milhar exige grupos de 3.
fn plain(body: &str, dec: char, grp: char, strict: bool) -> Option<f64> {
    let (mant, exp) = match body.find(['e', 'E']) {
        Some(i) => (&body[..i], Some(&body[i + 1..])),
        None => (body, None),
    };
    let (ip, fp) = mant.split_once(dec).unwrap_or((mant, ""));
    let ipd = if ip.contains(grp) {
        if strict {
            let g: Vec<&str> = ip.split(grp).collect();
            let ok = (1..=3).contains(&g[0].len()) && g[1..].iter().all(|x| x.len() == 3);
            if !ok {
                return None;
            }
        }
        ip.replace(grp, "")
    } else {
        ip.to_string()
    };
    if !all_digits(&ipd) || !all_digits(fp) || (ipd.is_empty() && fp.is_empty()) {
        return None;
    }
    let mut norm = format!(
        "{}.{}",
        if ipd.is_empty() { "0" } else { &ipd },
        if fp.is_empty() { "0" } else { fp }
    );
    if let Some(x) = exp {
        let digits = x.strip_prefix(['+', '-']).unwrap_or(x);
        if digits.is_empty() || !all_digits(digits) {
            return None;
        }
        norm.push('e');
        norm.push_str(x);
    }
    norm.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn separators(loc: Locale) -> (char, char) {
    match loc {
        Locale::En => ('.', ','),
        Locale::PtBr => (',', '.'),
    }
}

/// VALUE: sinal, moeda à esquerda, milhar do idioma, decimal, expoente e `%`.
fn parse_value(s: &str, loc: Locale) -> Parsed {
    let t = s.trim();
    let (dec, grp) = separators(loc);
    let unsure_or_bad = || {
        if t.bytes().any(|b| b.is_ascii_digit()) {
            Parsed::Unsure
        } else {
            Parsed::Bad
        }
    };
    let mut body = t;
    let mut neg = false;
    if let Some(r) = body.strip_prefix('-') {
        neg = true;
        body = r;
    } else if let Some(r) = body.strip_prefix('+') {
        body = r;
    }
    let cur = match loc {
        Locale::En => "$",
        Locale::PtBr => "R$",
    };
    if let Some(r) = body.strip_prefix(cur) {
        body = r.trim_start_matches([' ', '\u{a0}']);
    }
    let mut pct = false;
    if let Some(r) = body.strip_suffix('%') {
        pct = true;
        body = r.trim_end();
    }
    match plain(body, dec, grp, true) {
        Some(n) => {
            let n = if pct { n / 100.0 } else { n };
            Parsed::Num(if neg && n != 0.0 { -n } else { n })
        }
        None => unsure_or_bad(),
    }
}

fn value(a: &[Value], loc: Locale, uns: &mut bool) -> Res {
    match &a[0] {
        Value::Number(n) => Ok(Value::Number(*n)),
        Value::Empty => Ok(Value::Number(0.0)),
        Value::Error(k) => Err(*k),
        Value::Text(t) => match parse_value(t, loc) {
            Parsed::Num(n) => Ok(Value::num(n)),
            Parsed::Bad => Err(ErrorKind::Value),
            // Data, hora ou formato que não conferimos (etapa 3).
            Parsed::Unsure => {
                *uns = true;
                Ok(Value::Empty)
            }
        },
        _ => Err(ErrorKind::Value),
    }
}

fn number_value(a: &[Value], loc: Locale, uns: &mut bool) -> Res {
    let (mut dec, mut grp) = separators(loc);
    let text: Rc<str> = match &a[0] {
        Value::Number(n) if n.fract() == 0.0 => return Ok(Value::Number(*n)),
        Value::Number(_) => {
            *uns = true;
            return Ok(Value::Empty);
        }
        v => to_text(v, loc)?,
    };
    for (i, slot) in [(1, &mut dec), (2, &mut grp)] {
        if a.len() > i && !matches!(a[i], Value::Empty) {
            match txt(a, i, loc)?.chars().next() {
                Some(c) => *slot = c,
                None => {
                    *uns = true;
                    return Ok(Value::Empty);
                }
            }
        }
    }
    if dec == grp {
        return Err(ErrorKind::Value);
    }
    let mut body: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if body.is_empty() {
        return Ok(Value::Number(0.0));
    }
    let mut pcts = 0;
    while body.ends_with('%') {
        body.pop();
        pcts += 1;
    }
    let (neg, rest) = match body.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, body.strip_prefix('+').unwrap_or(&body)),
    };
    let Some(mut n) = plain(rest, dec, grp, false) else {
        return Err(ErrorKind::Value);
    };
    for _ in 0..pcts {
        n /= 100.0;
    }
    Ok(Value::num(if neg && n != 0.0 { -n } else { n }))
}

/// |x| arredondado a `decimals` casas (meia unidade para cima, sobre 15
/// algarismos significativos, como o ROUND do Excel): (inteira, decimal,
/// tudo zero). `None` fora do alcance (|x| >= 1e15, casas fora de -15..=15).
fn round_parts(x: f64, decimals: i64) -> Option<(String, String, bool)> {
    if !x.is_finite() || x.abs() >= 1e15 || !(-15..=15).contains(&decimals) {
        return None;
    }
    let sci = format!("{:.14e}", x.abs());
    let (m, e) = sci.split_once('e')?;
    let e: i64 = e.parse().ok()?;
    let mut ds: Vec<u8> = m
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| b - b'0')
        .collect();
    let mut ip = e + 1;
    if ip > ds.len() as i64 {
        ds.resize(ip as usize, 0);
    }
    if ip < 0 {
        let z = (-ip) as usize;
        ds.splice(0..0, std::iter::repeat_n(0, z));
        ip = 0;
    }
    let keep = ip + decimals;
    if keep < 0 {
        ds.clear();
    } else if (keep as usize) < ds.len() {
        let up = ds[keep as usize] >= 5;
        ds.truncate(keep as usize);
        if up {
            let mut i = ds.len();
            let mut carry = true;
            while carry && i > 0 {
                i -= 1;
                if ds[i] == 9 {
                    ds[i] = 0;
                } else {
                    ds[i] += 1;
                    carry = false;
                }
            }
            if carry {
                ds.insert(0, 1);
                ip += 1;
            }
        }
    }
    let want = ip as usize + decimals.max(0) as usize;
    ds.resize(want, 0);
    let zero = ds.iter().all(|d| *d == 0);
    let digit = |d: &u8| char::from(b'0' + d);
    let int: String = ds[..ip as usize].iter().map(digit).collect();
    let int = int.trim_start_matches('0');
    let int = if int.is_empty() {
        "0".to_string()
    } else {
        int.to_string()
    };
    let frac: String = ds[ip as usize..].iter().map(digit).collect();
    Some((int, frac, zero))
}

fn group(int: &str, sep: char) -> String {
    let n = int.len();
    let mut s = String::with_capacity(n + n / 3);
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (n - i).is_multiple_of(3) {
            s.push(sep);
        }
        s.push(c);
    }
    s
}

/// Número no formato de FIXED. `None`: fora do alcance ou resultado
/// negativo que arredonda para zero (sinal do Excel não confirmado).
fn fixed_text(x: f64, decimals: i64, commas: bool, loc: Locale) -> Option<String> {
    let (int, frac, zero) = round_parts(x, decimals)?;
    if x < 0.0 && zero {
        return None;
    }
    let (dec, grp) = separators(loc);
    let mut s = String::new();
    if x < 0.0 {
        s.push('-');
    }
    s.push_str(&if commas { group(&int, grp) } else { int });
    if decimals > 0 {
        s.push(dec);
        s.push_str(&frac);
    }
    Some(s)
}

fn fixed(a: &[Value], loc: Locale, uns: &mut bool) -> Res {
    let x = num(a, 0, loc)?;
    let d = if a.len() > 1 {
        num(a, 1, loc)?.trunc()
    } else {
        2.0
    };
    let no_commas = if a.len() > 2 {
        crate::formula::eval::to_bool(&a[2], loc)?
    } else {
        false
    };
    match fixed_text(x, d.clamp(-1000.0, 1000.0) as i64, !no_commas, loc) {
        Some(s) => Ok(Value::text(s)),
        None => {
            *uns = true;
            Ok(Value::Empty)
        }
    }
}

/// DOLLAR: `$` em inglês, `R$ ` em português. Negativo (parênteses ou
/// sinal) e o espaço exato do pt-BR não são confirmados: negativo é não
/// calculado.
fn dollar(a: &[Value], loc: Locale, uns: &mut bool) -> Res {
    let x = num(a, 0, loc)?;
    let d = if a.len() > 1 {
        num(a, 1, loc)?.trunc()
    } else {
        2.0
    };
    let prefix = match loc {
        Locale::En => "$",
        Locale::PtBr => "R$ ",
    };
    if x < 0.0 {
        *uns = true;
        return Ok(Value::Empty);
    }
    match fixed_text(x, d.clamp(-1000.0, 1000.0) as i64, true, loc) {
        Some(s) => Ok(Value::text(format!("{prefix}{s}"))),
        None => {
            *uns = true;
            Ok(Value::Empty)
        }
    }
}

/// TEXT: o código vem na forma da tela do idioma (o Excel o lê no idioma do
/// sistema), passa para a forma do arquivo e o formatador de `numfmt` o
/// aplica. Código inválido ou data fora da faixa: `#VALUE!`.
fn text_call(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 2, 2);
    let vals: Vec<Value> = args.iter().map(|e| ev.eval(e)).collect();
    if crate::formula::eval::too_big(&vals.iter().collect::<Vec<_>>()) {
        return ev.unsupported();
    }
    let loc = ev.locale();
    let date1904 = ev.ctx.date1904();
    let mut uns = false;
    let v = lift_n(&vals, &mut |a| match text_fmt(a, loc, date1904, &mut uns) {
        Ok(v) => v,
        Err(k) => Value::Error(k),
    });
    if uns {
        return ev.unsupported();
    }
    v
}

fn text_fmt(a: &[Value], loc: Locale, date1904: bool, uns: &mut bool) -> Res {
    let fmt = txt(a, 1, loc)?;
    let v = match &a[0] {
        Value::Error(k) => return Err(*k),
        Value::Bool(_) => return Ok(Value::Text(txt(a, 0, loc)?)),
        Value::Array(_) => return Err(ErrorKind::Value),
        Value::Empty => {
            if &*fmt == "@" {
                return Ok(Value::text(""));
            }
            Value::Number(0.0)
        }
        Value::Text(s) => match parse_value(s, loc) {
            Parsed::Num(n) => Value::Number(n),
            Parsed::Bad => a[0].clone(),
            // Talvez data ou hora: o Excel converteria; o motor não.
            Parsed::Unsure => {
                if &*fmt == "@" {
                    return Ok(a[0].clone());
                }
                *uns = true;
                return Ok(Value::Empty);
            }
        },
        Value::Number(n) => Value::Number(*n),
    };
    let code = numfmt::code_to_file(&fmt, loc);
    match numfmt::text(&v, &code, loc, date1904) {
        numfmt::TextOut::Text(s) => out(s),
        numfmt::TextOut::OutOfRange => Err(ErrorKind::Value),
        numfmt::TextOut::Unsupported => {
            *uns = true;
            Ok(Value::Empty)
        }
    }
}

// ---- Concatenação ----

fn concat(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 255);
    let loc = ev.locale();
    let mut s = String::new();
    for e in args {
        let arg = ev.arg(e);
        let mut err = None;
        let mut long = false;
        ev.each(&arg, &mut |v, _| match to_text(v, loc) {
            Ok(t) => {
                s.push_str(&t);
                if s.len() > 3 * MAX_LEN {
                    long = true;
                    return ControlFlow::Break(());
                }
                ControlFlow::Continue(())
            }
            Err(k) => {
                err = Some(k);
                ControlFlow::Break(())
            }
        });
        if let Some(k) = err {
            return Value::Error(k);
        }
        if long {
            break;
        }
    }
    if too_long(&s) {
        return Value::Error(ErrorKind::Value);
    }
    Value::text(s)
}

/// Só escalares: faixa de várias células pede interseção implícita, que o
/// motor deixa não calculada.
fn concatenate(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 255);
    let mut s = String::new();
    for e in args {
        s.push_str(&tri!(ev.text(e)));
    }
    if too_long(&s) {
        return Value::Error(ErrorKind::Value);
    }
    Value::text(s)
}

fn textjoin(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 3, 255);
    let delim = tri!(ev.text(&args[0]));
    let ignore = tri!(ev.boolean(&args[1]));
    let loc = ev.locale();
    let mut parts: Vec<String> = Vec::new();
    let mut size = 0usize;
    for e in &args[2..] {
        let arg = ev.arg(e);
        let mut err = None;
        let mut push = |v: &Value, parts: &mut Vec<String>| -> ControlFlow<()> {
            let t = match to_text(v, loc) {
                Ok(t) => t,
                Err(k) => {
                    err = Some(k);
                    return ControlFlow::Break(());
                }
            };
            if ignore && t.is_empty() {
                return ControlFlow::Continue(());
            }
            size += t.len() + delim.len();
            parts.push(t.to_string());
            if size > 3 * MAX_LEN + 1 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        match &arg {
            // Sem ignorar vazios, cada célula da faixa conta (inclusive as
            // em branco, que entram como "").
            Arg::Range(r) if !ignore => {
                let cells = u64::from(r.rows()) * u64::from(r.cols());
                if cells > 2_000_000 {
                    return ev.unsupported();
                }
                'rows: for i in 0..r.rows() as usize {
                    for j in 0..r.cols() as usize {
                        if push(&ev.at(&arg, i, j), &mut parts).is_break() {
                            break 'rows;
                        }
                    }
                }
            }
            _ => ev.each(&arg, &mut |v, _| push(v, &mut parts)),
        }
        if let Some(k) = err {
            return Value::Error(k);
        }
        if size > 3 * MAX_LEN + 1 {
            return Value::Error(ErrorKind::Value);
        }
    }
    let s = parts.join(&delim);
    if too_long(&s) {
        return Value::Error(ErrorKind::Value);
    }
    Value::text(s)
}

fn t_fn(ev: &mut Eval, args: &[Expr]) -> Value {
    arity!(args, 1, 1);
    match ev.scalar(&args[0]) {
        v @ (Value::Text(_) | Value::Error(_)) => v,
        _ => Value::text(""),
    }
}

// ---- TEXTBEFORE / TEXTAFTER ----

fn text_split(ev: &mut Eval, args: &[Expr], before: bool) -> Value {
    arity!(args, 2, 6);
    let text = tri!(ev.text(&args[0]));
    let delim = tri!(ev.text(&args[1]));
    let inst = match Eval::opt(args, 2) {
        Some(e) => tri!(ev.int(e)),
        None => 1.0,
    };
    let mode = match Eval::opt(args, 3) {
        Some(e) => tri!(ev.int(e)),
        None => 0.0,
    };
    let end = match Eval::opt(args, 4) {
        Some(e) => tri!(ev.int(e)),
        None => 0.0,
    };
    let not_found = Eval::opt(args, 5).map(|e| ev.scalar(e));
    if !(mode == 0.0 || mode == 1.0) || !(end == 0.0 || end == 1.0) || inst == 0.0 {
        return Value::Error(ErrorKind::Value);
    }
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    if n == 0 {
        // Texto vazio: erro do Excel não confirmado.
        return ev.unsupported();
    }
    if inst.abs() > n as f64 {
        return Value::Error(ErrorKind::Value);
    }
    let k = inst.abs() as usize;
    let rev = inst < 0.0;
    let slice = |a: usize, b: usize| Value::text(chars[a..b].iter().collect::<String>());
    let d: Vec<char> = delim.chars().collect();
    let m = d.len();
    if m == 0 {
        if k != 1 {
            return ev.unsupported();
        }
        // Delimitador vazio casa no início (instância positiva) ou no fim.
        let at = if rev { n } else { 0 };
        return if before { slice(0, at) } else { slice(at, n) };
    }
    // Sobreposição ("aa" em "aaa") com várias instâncias: não confirmado.
    if k > 1 && (1..m).any(|j| d[..j] == d[m - j..]) {
        return ev.unsupported();
    }
    let fold = |c: char| if mode == 1.0 { low1(c) } else { c };
    let hit = |i: usize| (0..m).all(|j| fold(chars[i + j]) == fold(d[j]));
    let mut found: Vec<usize> = Vec::new();
    if n >= m {
        if rev {
            let mut i = n - m;
            loop {
                if hit(i) {
                    found.push(i);
                    if found.len() == k || i < m {
                        break;
                    }
                    i -= m;
                } else if i == 0 {
                    break;
                } else {
                    i -= 1;
                }
            }
        } else {
            let mut i = 0;
            while i + m <= n && found.len() < k {
                if hit(i) {
                    found.push(i);
                    i += m;
                } else {
                    i += 1;
                }
            }
        }
    }
    if found.len() == k {
        let p = found[k - 1];
        return if before { slice(0, p) } else { slice(p + m, n) };
    }
    if end == 1.0 && found.len() + 1 == k {
        // O fim (ou o início, de trás para frente) do texto vale como delimitador.
        // Delimitador virtual: antes do fim = tudo; depois = "". De trás
        // para frente (início virtual): antes = ""; depois = tudo.
        return if before == !rev {
            slice(0, n)
        } else {
            slice(0, 0)
        };
    }
    match not_found {
        Some(v) => v,
        None => Value::Error(ErrorKind::NA),
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    fn s(f: &str) -> Value {
        eval(&ctx(&[]), f)
    }

    fn st(f: &str, want: &str) {
        assert_eq!(s(f), t(want), "{f}");
    }

    fn pt(f: &str) -> Value {
        let mut c = ctx(&[]);
        c.loc = Locale::PtBr;
        eval(&c, f)
    }

    #[test]
    fn lengths_and_slices() {
        assert_num(&s("LEN(\"hello\")"), 5.0);
        assert_num(&s("LEN(\"\")"), 0.0);
        assert_num(&s("LEN(12345)"), 5.0);
        assert_num(&s("LEN(\"😀\")"), 2.0);
        st("LEFT(\"Excel\",2)", "Ex");
        st("LEFT(\"abc\")", "a");
        st("LEFT(\"abc\",10)", "abc");
        st("LEFT(\"abc\",0)", "");
        assert_eq!(s("LEFT(\"abc\",-1)"), err(ErrorKind::Value));
        st("RIGHT(\"Excel\",3)", "cel");
        st("RIGHT(\"abc\")", "c");
        st("RIGHT(\"abc\",9)", "abc");
        st("MID(\"Excel\",2,3)", "xce");
        st("MID(\"Excel\",9,3)", "");
        st("MID(\"Excel\",4,99)", "el");
        assert_eq!(s("MID(\"Excel\",0,3)"), err(ErrorKind::Value));
        assert_eq!(s("MID(\"Excel\",1,-1)"), err(ErrorKind::Value));
        st("LEFT(\"a😀b\",3)", "a😀");
        assert_eq!(try_eval(&ctx(&[]), "LEFT(\"😀\",1)"), None);
        assert_eq!(s("LEN(1/0)"), err(ErrorKind::Div0));
    }

    #[test]
    fn arrays_elementwise() {
        let c = ctx(&[("A1", t("ab")), ("A2", t("cde"))]);
        assert_num(&eval(&c, "SUM(LEN(A1:A2))"), 5.0);
        assert_eq!(eval(&c, "CONCAT(LEFT(A1:A2,1))"), t("ac"));
        assert_eq!(eval(&c, "CONCAT(UPPER({\"a\",\"b\"}))"), t("AB"));
        assert_eq!(eval(&c, "CONCAT(MID(A1:A2,2,1))"), t("bd"));
        // Matriz como resultado final: não calculada.
        assert_eq!(try_eval(&c, "LEN(A1:A2)"), None);
    }

    #[test]
    fn transforms() {
        st("UPPER(\"abc é\")", "ABC É");
        st("LOWER(\"ABC É\")", "abc é");
        st("PROPER(\"hello wORLD\")", "Hello World");
        st("PROPER(\"2cats it's\")", "2Cats It'S");
        st("TRIM(\"  a   b  \")", "a b");
        st("TRIM(\"a\u{a0}\u{a0}b\")", "a\u{a0}\u{a0}b");
        st("CLEAN(\"a\u{1}b\")", "ab");
        st("CHAR(65)", "A");
        st("CHAR(128)", "€");
        st("CHAR(233)", "é");
        assert_eq!(s("CHAR(0)"), err(ErrorKind::Value));
        assert_eq!(s("CHAR(256)"), err(ErrorKind::Value));
        assert_num(&s("CODE(\"A\")"), 65.0);
        assert_num(&s("CODE(\"€\")"), 128.0);
        assert_num(&s("CODE(\"é\")"), 233.0);
        assert_eq!(s("CODE(\"\")"), err(ErrorKind::Value));
        assert_num(&s("UNICODE(\"😀\")"), 128512.0);
        assert_num(&s("UNICODE(\"A\")"), 65.0);
        st("UNICHAR(9731)", "☃");
        st("UNICHAR(65)", "A");
        assert_eq!(s("UNICHAR(0)"), err(ErrorKind::Value));
        assert_eq!(s("UNICODE(\"\")"), err(ErrorKind::Value));
        assert_eq!(s("EXACT(\"a\",\"A\")"), b(false));
        assert_eq!(s("EXACT(\"a\",\"a\")"), b(true));
        assert_eq!(s("EXACT(1,\"1\")"), b(true));
    }

    #[test]
    fn rept_and_replace() {
        st("REPT(\"ab\",3)", "ababab");
        st("REPT(\"ab\",0)", "");
        assert_eq!(s("REPT(\"ab\",-1)"), err(ErrorKind::Value));
        assert_eq!(s("REPT(\"ab\",20000)"), err(ErrorKind::Value));
        st("REPLACE(\"abcdef\",2,3,\"X\")", "aXef");
        st("REPLACE(\"abc\",10,1,\"X\")", "abcX");
        st("REPLACE(\"abc\",1,0,\"X\")", "Xabc");
        assert_eq!(s("REPLACE(\"abc\",0,1,\"X\")"), err(ErrorKind::Value));
        st("SUBSTITUTE(\"a-b-c\",\"-\",\"+\")", "a+b+c");
        st("SUBSTITUTE(\"a-b-c\",\"-\",\"+\",2)", "a-b+c");
        st("SUBSTITUTE(\"a-b-c\",\"-\",\"+\",5)", "a-b-c");
        st("SUBSTITUTE(\"abc\",\"\",\"x\")", "abc");
        st("SUBSTITUTE(\"ABC\",\"b\",\"x\")", "ABC");
        assert_eq!(s("SUBSTITUTE(\"a\",\"a\",\"b\",0)"), err(ErrorKind::Value));
        assert_eq!(
            try_eval(&ctx(&[]), "SUBSTITUTE(\"aaa\",\"aa\",\"b\",2)"),
            None
        );
    }

    #[test]
    fn find_and_search() {
        assert_num(&s("FIND(\"l\",\"hello\")"), 3.0);
        assert_num(&s("FIND(\"l\",\"hello\",4)"), 4.0);
        assert_eq!(s("FIND(\"L\",\"hello\")"), err(ErrorKind::Value));
        assert_eq!(s("FIND(\"z\",\"hello\")"), err(ErrorKind::Value));
        assert_eq!(s("FIND(\"l\",\"hello\",0)"), err(ErrorKind::Value));
        assert_eq!(s("FIND(\"l\",\"hello\",7)"), err(ErrorKind::Value));
        assert_num(&s("FIND(\"\",\"hello\")"), 1.0);
        assert_num(&s("FIND(\"b\",\"a😀b\")"), 4.0);
        assert_num(&s("SEARCH(\"L\",\"hello\")"), 3.0);
        assert_num(&s("SEARCH(\"h*o\",\"say hello\")"), 5.0);
        assert_num(&s("SEARCH(\"?l\",\"hello\")"), 2.0);
        assert_num(&s("SEARCH(\"~*\",\"a*b\")"), 2.0);
        assert_eq!(s("SEARCH(\"z\",\"hello\")"), err(ErrorKind::Value));
        assert_num(&s("SEARCH(\"e\",\"Eleven\",2)"), 3.0);
    }

    #[test]
    fn value_en() {
        assert_num(&s("VALUE(\"1234.5\")"), 1234.5);
        assert_num(&s("VALUE(\"1,234.5\")"), 1234.5);
        assert_num(&s("VALUE(\"-1,234,567\")"), -1234567.0);
        assert_num(&s("VALUE(\"50%\")"), 0.5);
        assert_num(&s("VALUE(\"$1,000\")"), 1000.0);
        assert_num(&s("VALUE(\" 12 \")"), 12.0);
        assert_num(&s("VALUE(\"1E3\")"), 1000.0);
        assert_num(&s("VALUE(7)"), 7.0);
        assert_eq!(s("VALUE(\"abc\")"), err(ErrorKind::Value));
        assert_eq!(s("VALUE(\"\")"), err(ErrorKind::Value));
        assert_eq!(s("VALUE(TRUE)"), err(ErrorKind::Value));
        // Datas e horas: não calculado.
        assert_eq!(try_eval(&ctx(&[]), "VALUE(\"2024-03-15\")"), None);
        assert_eq!(try_eval(&ctx(&[]), "VALUE(\"10:30\")"), None);
    }

    #[test]
    fn value_pt() {
        assert_num(&pt("VALOR(\"1.234,5\")"), 1234.5);
        assert_num(&pt("VALOR(\"1,5\")"), 1.5);
        assert_num(&pt("VALOR(\"R$ 1.000,50\")"), 1000.5);
        assert_num(&pt("VALOR(\"12,5%\")"), 0.125);
    }

    #[test]
    fn number_value() {
        assert_num(&s("NUMBERVALUE(\"2.500,27\",\",\",\".\")"), 2500.27);
        assert_num(&s("NUMBERVALUE(\"3.5%\")"), 0.035);
        assert_num(&s("NUMBERVALUE(\"3.5%%\")"), 0.00035);
        assert_num(&s("NUMBERVALUE(\" 1 234 \")"), 1234.0);
        assert_num(&s("NUMBERVALUE(\"1,234.5\")"), 1234.5);
        assert_num(&s("NUMBERVALUE(\"\")"), 0.0);
        assert_num(&s("NUMBERVALUE(\"-5\")"), -5.0);
        assert_eq!(s("NUMBERVALUE(\"abc\")"), err(ErrorKind::Value));
        assert_eq!(s("NUMBERVALUE(\"1\",\".\",\".\")"), err(ErrorKind::Value));
        assert_eq!(s("NUMBERVALUE(\"1.5,3\")"), err(ErrorKind::Value));
    }

    #[test]
    fn fixed_and_dollar() {
        st("FIXED(1234.567,1)", "1,234.6");
        st("FIXED(1234.567)", "1,234.57");
        st("FIXED(1234.567,-1)", "1,230");
        st("FIXED(-1234.567,0,TRUE)", "-1235");
        st("FIXED(0.5,0)", "1");
        st("FIXED(2.675,2)", "2.68");
        st("FIXED(999.5,0)", "1,000");
        st("FIXED(0.0049,2)", "0.00");
        st("FIXED(1234.567,0,FALSE)", "1,235");
        st("FIXED(5,3)", "5.000");
        st("DOLLAR(1234.567)", "$1,234.57");
        st("DOLLAR(1234.567,0)", "$1,235");
        assert_eq!(try_eval(&ctx(&[]), "DOLLAR(-5)"), None);
        assert_eq!(pt("DEF.NÚM.DEC(1234,567;1)"), t("1.234,6"));
        assert_eq!(pt("DEF.NÚM.DEC(1234,567;2;VERDADEIRO)"), t("1234,57"));
        assert_eq!(pt("MOEDA(1234,5)"), t("R$ 1.234,50"));
    }

    #[test]
    fn text_formats() {
        st("TEXT(1234.5,\"#,##0.00\")", "1,234.50");
        st("TEXT(1234.5,\"#,##0\")", "1,235");
        st("TEXT(0.5,\"0.00\")", "0.50");
        st("TEXT(3,\"0\")", "3");
        st("TEXT(3,\"000\")", "003");
        st("TEXT(0.256,\"0.0%\")", "25.6%");
        st("TEXT(0.5,\"0%\")", "50%");
        st("TEXT(-1.5,\"0.0\")", "-1.5");
        st("TEXT(1234.5,\"General\")", "1234.5");
        st("TEXT(12,\"@\")", "12");
        st("TEXT(\"abc\",\"@\")", "abc");
        assert_eq!(pt("TEXTO(1234,5;\"#.##0,00\")"), t("1.234,50"));
        st("TEXT(1,\"yyyy-mm-dd\")", "1900-01-01");
        st("TEXT(1,\"0.00;(0.00)\")", "1.00");
        st("TEXT(-1,\"0.00;(0.00)\")", "(1.00)");
        st("TEXT(1,\"0.0#\")", "1.0");
        st("TEXT(1.25,\"0.0#\")", "1.25");
    }

    #[test]
    fn text_dates_and_more() {
        st("TEXT(45366,\"dd/mm/yyyy\")", "15/03/2024");
        st("TEXT(45366,\"dddd\")", "Friday");
        st("TEXT(45366.4375,\"h:mm AM/PM\")", "10:30 AM");
        st("TEXT(1.5,\"[h]:mm\")", "36:00");
        st("TEXT(1234567,\"0.0,,\")", "1.2");
        st("TEXT(1.25,\"# ?/?\")", "1 1/4");
        st("TEXT(12345,\"0.00E+00\")", "1.23E+04");
        st("TEXT(1/3,\"General\")", "0.333333333");
        st("TEXT(\"1234.5\",\"#,##0.00\")", "1,234.50");
        st("TEXT(\"abc\",\"0.00\")", "abc");
        st("TEXT(5,\"\")", "");
        st("TEXT(TRUE,\"0\")", "TRUE");
        st("TEXT(-5,\"#,##0;[Red](#,##0)\")", "(5)");
        st("TEXT(5,\"0\"\" kg\"\"\")", "5 kg");
        assert_eq!(s("TEXT(-1,\"yyyy\")"), err(ErrorKind::Value));
        assert_eq!(s("TEXT(3000000,\"yyyy\")"), err(ErrorKind::Value));
        // Código que o interpretador recusa e negativo com condições: não
        // calculado (R14), não `#VALUE!` dado como certo.
        assert_eq!(try_eval(&ctx(&[]), "TEXT(1,\"0.0x\")"), None);
        assert_eq!(
            try_eval(&ctx(&[]), "TEXT(-10,\"[>100]0;[<=-5]\"\"b\"\";0\")"),
            None
        );
        assert_eq!(s("TEXT(1/0,\"0\")"), err(ErrorKind::Div0));
        // Texto que o Excel talvez leia como data: não calculado.
        assert_eq!(try_eval(&ctx(&[]), "TEXT(\"2024-03-15\",\"yyyy\")"), None);
        // 1904.
        let mut c = ctx(&[]);
        c.date1904 = true;
        assert_eq!(eval(&c, "TEXT(0,\"yyyy-mm-dd\")"), t("1904-01-01"));
        // Matriz elemento a elemento.
        assert_eq!(eval(&ctx(&[]), "CONCAT(TEXT({1,2},\"0.0\"))"), t("1.02.0"));
    }

    #[test]
    fn text_pt() {
        assert_eq!(pt("TEXTO(45366;\"dd/mm/aaaa\")"), t("15/03/2024"));
        assert_eq!(pt("TEXTO(45366;\"dddd\")"), t("sexta-feira"));
        assert_eq!(pt("TEXTO(45366;\"mmm\")"), t("mar"));
        assert_eq!(pt("TEXTO(1234,5;\"0,00\")"), t("1234,50"));
        assert_eq!(pt("TEXTO(0,5;\"0%\")"), t("50%"));
        assert_eq!(pt("TEXTO(2,5;\"[$R$-416] #.##0,00\")"), t("R$ 2,50"));
        assert_eq!(pt("TEXTO(1234,5;\"Geral\")"), t("1234,5"));
        assert_eq!(pt("TEXTO(1/3;\"Geral\")"), t("0,333333333"));
        assert_eq!(pt("TEXTO(0,00001;\"0,00E+00\")"), t("1,00E-05"));
    }

    #[test]
    fn joining() {
        let c = ctx(&[("A1", t("x")), ("A2", n(2.0)), ("A4", t("z"))]);
        assert_eq!(eval(&c, "CONCAT(A1:A4,\"!\")"), t("x2z!"));
        assert_eq!(eval(&c, "CONCAT(1,TRUE,\"a\")"), t("1TRUEa"));
        assert_eq!(eval(&c, "CONCATENATE(A1,A2,\"-\")"), t("x2-"));
        assert_eq!(try_eval(&c, "CONCATENATE(A1:A2)"), None);
        assert_eq!(eval(&c, "TEXTJOIN(\", \",TRUE,A1:A4)"), t("x, 2, z"));
        assert_eq!(eval(&c, "TEXTJOIN(\",\",FALSE,A1:A4)"), t("x,2,,z"));
        assert_eq!(eval(&c, "TEXTJOIN(\"-\",TRUE,\"a\",\"\",\"b\")"), t("a-b"));
        assert_eq!(eval(&c, "TEXTJOIN(\"-\",TRUE,1/0)"), err(ErrorKind::Div0));
        assert_eq!(
            eval(&c, "CONCAT(REPT(\"a\",20000),REPT(\"a\",20000))"),
            err(ErrorKind::Value)
        );
        assert_eq!(eval(&c, "T(A1)"), t("x"));
        assert_eq!(eval(&c, "T(A2)"), t(""));
        assert_eq!(eval(&c, "T(TRUE)"), t(""));
    }

    #[test]
    fn before_and_after() {
        st("TEXTBEFORE(\"a-b-c\",\"-\")", "a");
        st("TEXTBEFORE(\"a-b-c\",\"-\",2)", "a-b");
        st("TEXTBEFORE(\"a-b-c\",\"-\",-1)", "a-b");
        st("TEXTAFTER(\"a-b-c\",\"-\")", "b-c");
        st("TEXTAFTER(\"a-b-c\",\"-\",-1)", "c");
        st("TEXTAFTER(\"a-b-c\",\"-\",2)", "c");
        st("TEXTBEFORE(\"aXb\",\"x\",1,1)", "a");
        assert_eq!(s("TEXTBEFORE(\"aXb\",\"x\")"), err(ErrorKind::NA));
        assert_eq!(s("TEXTAFTER(\"a-b\",\"z\")"), err(ErrorKind::NA));
        st("TEXTAFTER(\"a-b\",\"z\",1,0,0,\"nada\")", "nada");
        assert_eq!(s("TEXTAFTER(\"a-b\",\"-\",0)"), err(ErrorKind::Value));
        assert_eq!(s("TEXTAFTER(\"a-b\",\"-\",9)"), err(ErrorKind::Value));
        st("TEXTBEFORE(\"a-b\",\"-\",2,0,1)", "a-b");
        st("TEXTAFTER(\"a-b\",\"-\",2,0,1)", "");
        st("TEXTBEFORE(\"a-b\",\"-\",-2,0,1)", "");
        st("TEXTAFTER(\"a-b\",\"-\",-2,0,1)", "a-b");
        st("TEXTBEFORE(\"a-b\",\"\")", "");
        st("TEXTAFTER(\"a-b\",\"\")", "a-b");
    }
}
