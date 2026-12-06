//! Formatos de número do Excel (spec 35 R4).
//!
//! Interpreta o código de formato na forma do arquivo (`.` decimal, `,`
//! milhar, palavras em inglês) e devolve o texto da célula no idioma pedido.
//! Cobre seções `pos;neg;zero;texto`, condições, cores, literais, `0 # ?`,
//! milhar, escala, `%`, científico, frações, datas, horas, tempo decorrido,
//! moeda `[$R$-416]` e "Geral".
//!
//! Limites e escolhas:
//! - código com mais de 255 caracteres, mais de 4 seções ou que o Excel
//!   recusaria (letra desconhecida, colchete desconhecido…) é inválido:
//!   `format` mostra o valor em "Geral";
//! - `*x` (preenchimento) não preenche nada: a grade não repete o caractere;
//! - `_x` vira um espaço;
//! - o código de idioma de `[$-409]` é ignorado, exceto `F800`/`F400`
//!   (data e hora longas do idioma pedido);
//! - cada código é analisado uma vez e guardado num cache por thread (512
//!   entradas por idioma).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::formula::eval::round15;
use crate::formula::functions::date::serial_to_ymd;
use crate::formula::locale::Locale;
use crate::formula::value::Value;

/// Tamanho máximo do código (como o Excel).
const MAX_CODE: usize = 255;
/// Entradas do cache por idioma.
const CACHE_MAX: usize = 512;
/// Texto de uma data ou hora fora da faixa válida.
const HASHES: &str = "########";
/// "Geral" numa célula: largura em caracteres.
const CELL_WIDTH: i64 = 11;

/// Cor pedida pelo formato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    /// `[Red]`, `[Blue]`… como 0xRRGGBB.
    Rgb(u32),
    /// `[ColorN]`, N de 1 a 56: posição N da paleta (no `styles.xml`, o
    /// índice `indexed` é N + 7).
    Indexed(u32),
}

/// Texto da célula e a cor que o formato pede.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Formatted {
    pub text: String,
    pub color: Option<Color>,
}

// ---- Análise ----

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cond {
    op: Op,
    val: f64,
}

impl Cond {
    fn test(self, v: f64) -> bool {
        match self.op {
            Op::Lt => v < self.val,
            Op::Le => v <= self.val,
            Op::Gt => v > self.val,
            Op::Ge => v >= self.val,
            Op::Eq => v == self.val,
            Op::Ne => v != self.val,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Lit(String),
    /// `0`, `#` ou `?`.
    Digit(u8),
    Point,
    /// Vírgula ainda não classificada (some em `resolve`).
    Comma,
    Percent,
    Exp {
        plus: bool,
        upper: bool,
    },
    Slash,
    /// Denominador fixo de uma fração (`?/8`).
    FixedDen(u32),
    General,
    Text,
    /// 2 ou 4 dígitos.
    Year(u8),
    /// 1 a 5 letras.
    Month(u8),
    /// 1 a 4 letras.
    Day(u8),
    Hour(u8),
    Minute(u8),
    Second(u8),
    /// Casas de fração de segundo (`ss.00`).
    Sub(u8),
    Ampm {
        short: bool,
        lower: bool,
    },
    /// `[h]`, `[m]`, `[s]` com o número de letras.
    Elapsed(u8, u8),
}

#[derive(Debug)]
struct Section {
    cond: Option<Cond>,
    color: Option<Color>,
    toks: Vec<Tok>,
    date: bool,
    group: bool,
    scale: u32,
    pct: u32,
}

impl Section {
    fn has_text(&self) -> bool {
        self.toks.contains(&Tok::Text)
    }
}

#[derive(Debug)]
struct Parsed {
    secs: Vec<Section>,
    /// Seção do texto, se houver.
    text_idx: Option<usize>,
    /// Seções que valem para números.
    ns: usize,
    /// A primeira ou a segunda seção tem condição.
    cond_mode: bool,
}

fn starts_ci(s: &[char], pat: &str) -> bool {
    s.len() >= pat.chars().count()
        && s.iter()
            .zip(pat.chars())
            .all(|(a, b)| a.to_ascii_lowercase() == b)
}

/// Marca os caracteres que o Excel não interpreta: texto entre aspas, o
/// caractere depois de `\`, `_` ou `*`, e tudo entre colchetes.
fn protected(ch: &[char]) -> Vec<bool> {
    let n = ch.len();
    let mut p = vec![false; n];
    let mut i = 0;
    while i < n {
        match ch[i] {
            '"' => {
                p[i] = true;
                i += 1;
                while i < n {
                    p[i] = true;
                    i += 1;
                    if ch[i - 1] == '"' {
                        break;
                    }
                }
            }
            '\\' | '_' | '*' => {
                p[i] = true;
                if i + 1 < n {
                    p[i + 1] = true;
                }
                i += 2;
            }
            '[' => {
                let mut j = i;
                while j < n {
                    p[j] = true;
                    if ch[j] == ']' {
                        break;
                    }
                    j += 1;
                }
                i = j + 1;
            }
            _ => i += 1,
        }
    }
    p
}

fn split_sections(code: &str) -> Option<Vec<String>> {
    let ch: Vec<char> = code.chars().collect();
    let prot = protected(&ch);
    let mut parts = Vec::new();
    let mut cur = String::new();
    for (i, &c) in ch.iter().enumerate() {
        if c == ';' && !prot[i] {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    parts.push(cur);
    (parts.len() <= 4).then_some(parts)
}

/// O conteúdo do colchete indica data ou hora?
fn bracket_is_date(content: &str) -> bool {
    let low = content.to_lowercase();
    if let Some(rest) = low.strip_prefix('$') {
        return match rest.split_once('-') {
            Some((_, code)) => matches!(code, "f800" | "f400" | "x-sysdate" | "x-systime"),
            None => false,
        };
    }
    let mut it = low.chars();
    match it.next() {
        Some(c @ ('h' | 'm' | 's')) => it.all(|x| x == c),
        _ => false,
    }
}

/// A seção mostra data ou hora? `year` é a letra do ano (`y` no arquivo, `a`
/// na tela em português).
fn scan_is_date(ch: &[char], prot: &[bool], year: char) -> bool {
    let n = ch.len();
    let mut i = 0;
    while i < n {
        if prot[i] {
            if ch[i] == '[' {
                let mut j = i + 1;
                let mut s = String::new();
                while j < n && ch[j] != ']' {
                    s.push(ch[j]);
                    j += 1;
                }
                if bracket_is_date(&s) {
                    return true;
                }
                i = j + 1;
            } else {
                i += 1;
            }
            continue;
        }
        let c = ch[i].to_ascii_lowercase();
        if c == 'g' {
            if starts_ci(&ch[i..], "general") {
                i += 7;
                continue;
            }
            if starts_ci(&ch[i..], "geral") {
                i += 5;
                continue;
            }
        }
        if c == 'a' && (starts_ci(&ch[i..], "am/pm") || starts_ci(&ch[i..], "a/p")) {
            return true;
        }
        if matches!(c, 'd' | 'm' | 'h' | 's') || c == year {
            return true;
        }
        i += 1;
    }
    false
}

struct Lexer {
    ch: Vec<char>,
    i: usize,
    toks: Vec<Tok>,
    cond: Option<Cond>,
    color: Option<Color>,
    date: bool,
    loc: Locale,
}

impl Lexer {
    fn lit(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        if let Some(Tok::Lit(l)) = self.toks.last_mut() {
            l.push_str(s);
        } else {
            self.toks.push(Tok::Lit(s.to_string()));
        }
    }

    fn peek(&self, k: usize) -> Option<char> {
        self.ch.get(self.i + k).copied()
    }

    fn last_sig(&self) -> Option<&Tok> {
        self.toks.iter().rev().find(|t| !matches!(t, Tok::Lit(_)))
    }

    fn run(&mut self) -> Option<()> {
        while self.i < self.ch.len() {
            let c = self.ch[self.i];
            self.i += 1;
            match c {
                '"' => {
                    let mut s = String::new();
                    while let Some(x) = self.peek(0) {
                        self.i += 1;
                        if x == '"' {
                            break;
                        }
                        s.push(x);
                    }
                    self.lit(&s);
                }
                '\\' => {
                    if let Some(x) = self.peek(0) {
                        self.i += 1;
                        self.lit(&x.to_string());
                    }
                }
                '_' => {
                    if self.peek(0).is_some() {
                        self.i += 1;
                        self.lit(" ");
                    }
                }
                '*' => {
                    if self.peek(0).is_some() {
                        self.i += 1;
                    }
                }
                '[' => self.bracket()?,
                '0' | '#' | '?' if !self.date => self.toks.push(Tok::Digit(c as u8)),
                '.' => self.point()?,
                ',' if !self.date => self.toks.push(Tok::Comma),
                '%' if !self.date => self.toks.push(Tok::Percent),
                '/' if !self.date => self.slash(),
                '@' => self.toks.push(Tok::Text),
                c if c.is_ascii_alphabetic() => self.letter(c)?,
                c => self.lit(&c.to_string()),
            }
        }
        Some(())
    }

    fn point(&mut self) -> Option<()> {
        if self.date {
            let after_sec = matches!(
                self.last_sig(),
                Some(Tok::Second(_)) | Some(Tok::Elapsed(b's', _))
            );
            if after_sec && self.peek(0) == Some('0') {
                let mut n = 0u8;
                while self.peek(0) == Some('0') {
                    self.i += 1;
                    n = n.saturating_add(1);
                }
                if n > 3 {
                    return None;
                }
                self.toks.push(Tok::Sub(n));
            } else {
                self.lit(".");
            }
        } else if self
            .toks
            .iter()
            .any(|t| matches!(t, Tok::Point | Tok::Exp { .. }))
        {
            self.lit(".");
        } else {
            self.toks.push(Tok::Point);
        }
        Some(())
    }

    fn slash(&mut self) {
        if !matches!(self.toks.last(), Some(Tok::Digit(_))) {
            self.lit("/");
            return;
        }
        self.toks.push(Tok::Slash);
        if matches!(self.peek(0), Some('1'..='9')) {
            let mut v = 0u32;
            let mut n = 0;
            while let Some(d @ '0'..='9') = self.peek(0) {
                if n < 6 {
                    v = v * 10 + d.to_digit(10).unwrap_or(0);
                    n += 1;
                }
                self.i += 1;
            }
            self.toks.push(Tok::FixedDen(v));
        }
    }

    fn letter(&mut self, c: char) -> Option<()> {
        let lc = c.to_ascii_lowercase();
        if lc == 'g' {
            let rest = &self.ch[self.i - 1..];
            if starts_ci(rest, "general") {
                self.i += 6;
            } else if starts_ci(rest, "geral") {
                self.i += 4;
            } else {
                return None;
            }
            self.toks.push(Tok::General);
            return Some(());
        }
        if !self.date {
            if lc == 'e' && matches!(self.peek(0), Some('+' | '-')) {
                let plus = self.peek(0) == Some('+');
                self.i += 1;
                self.toks.push(Tok::Exp {
                    plus,
                    upper: c == 'E',
                });
                return Some(());
            }
            return None;
        }
        if lc == 'a' {
            let rest = &self.ch[self.i - 1..];
            let lower = c == 'a';
            if starts_ci(rest, "am/pm") {
                self.i += 4;
                self.toks.push(Tok::Ampm {
                    short: false,
                    lower,
                });
            } else if starts_ci(rest, "a/p") {
                self.i += 2;
                self.toks.push(Tok::Ampm { short: true, lower });
            } else {
                return None;
            }
            return Some(());
        }
        if !matches!(lc, 'y' | 'm' | 'd' | 'h' | 's') {
            return None;
        }
        let mut n = 1u8;
        while self.peek(0).map(|x| x.to_ascii_lowercase()) == Some(lc) {
            self.i += 1;
            n = n.saturating_add(1);
        }
        self.toks.push(match lc {
            'y' => Tok::Year(if n <= 2 { 2 } else { 4 }),
            'm' => Tok::Month(n.min(5)),
            'd' => Tok::Day(n.min(4)),
            'h' => Tok::Hour(n.min(2)),
            _ => Tok::Second(n.min(2)),
        });
        Some(())
    }

    fn bracket(&mut self) -> Option<()> {
        let start = self.i;
        let end = (start..self.ch.len()).find(|&j| self.ch[j] == ']')?;
        let content: String = self.ch[start..end].iter().collect();
        self.i = end + 1;
        let low = content.to_lowercase();
        let first = low.chars().next()?;
        match first {
            '<' | '>' | '=' => {
                let (op, rest) = if let Some(r) = low.strip_prefix("<=") {
                    (Op::Le, r)
                } else if let Some(r) = low.strip_prefix(">=") {
                    (Op::Ge, r)
                } else if let Some(r) = low.strip_prefix("<>") {
                    (Op::Ne, r)
                } else if let Some(r) = low.strip_prefix('<') {
                    (Op::Lt, r)
                } else if let Some(r) = low.strip_prefix('>') {
                    (Op::Gt, r)
                } else {
                    (Op::Eq, &low[1..])
                };
                let val: f64 = rest.trim().parse().ok().filter(|v: &f64| v.is_finite())?;
                if self.cond.is_some() {
                    return None;
                }
                self.cond = Some(Cond { op, val });
            }
            '$' => self.currency(&content[1..]),
            'h' | 'm' | 's' if low.chars().all(|c| c == first) && low.len() <= 9 => {
                self.toks.push(Tok::Elapsed(first as u8, low.len() as u8));
            }
            _ => {
                let color = match low.as_str() {
                    "black" => Color::Rgb(0x000000),
                    "blue" => Color::Rgb(0x0000FF),
                    "cyan" => Color::Rgb(0x00FFFF),
                    "green" => Color::Rgb(0x00FF00),
                    "magenta" => Color::Rgb(0xFF00FF),
                    "red" => Color::Rgb(0xFF0000),
                    "white" => Color::Rgb(0xFFFFFF),
                    "yellow" => Color::Rgb(0xFFFF00),
                    other => {
                        let n: u32 = other.strip_prefix("color")?.parse().ok()?;
                        if !(1..=56).contains(&n) {
                            return None;
                        }
                        Color::Indexed(n)
                    }
                };
                if self.color.is_some() {
                    return None;
                }
                self.color = Some(color);
            }
        }
        Some(())
    }

    /// `[$texto-código]`: o texto é literal; `F800` e `F400` trazem a data e
    /// a hora longas do idioma.
    fn currency(&mut self, rest: &str) {
        let (text, code) = match rest.split_once('-') {
            Some((t, c)) => (t, c.to_lowercase()),
            None => (rest, String::new()),
        };
        self.lit(text);
        let expansion = match (code.as_str(), self.loc) {
            ("f800" | "x-sysdate", Locale::En) => "dddd, mmmm d, yyyy",
            ("f800" | "x-sysdate", Locale::PtBr) => "dddd, d \"de\" mmmm \"de\" yyyy",
            ("f400" | "x-systime", Locale::En) => "h:mm:ss AM/PM",
            ("f400" | "x-systime", Locale::PtBr) => "hh:mm:ss",
            _ => return,
        };
        let mut sub = Lexer {
            ch: expansion.chars().collect(),
            i: 0,
            toks: Vec::new(),
            cond: None,
            color: None,
            date: true,
            loc: self.loc,
        };
        if sub.run().is_some() {
            for t in sub.toks {
                match t {
                    Tok::Lit(s) => self.lit(&s),
                    t => self.toks.push(t),
                }
            }
        }
    }
}

fn lex_section(s: &str, loc: Locale) -> Option<Section> {
    let ch: Vec<char> = s.chars().collect();
    let prot = protected(&ch);
    let date = scan_is_date(&ch, &prot, 'y');
    let mut lx = Lexer {
        ch,
        i: 0,
        toks: Vec::new(),
        cond: None,
        color: None,
        date,
        loc,
    };
    lx.run()?;
    let mut sec = Section {
        cond: lx.cond,
        color: lx.color,
        toks: lx.toks,
        date,
        group: false,
        scale: 0,
        pct: 0,
    };
    resolve(&mut sec);
    Some(sec)
}

/// `m`/`mm` depois de hora ou antes de segundo é minuto; vírgulas viram
/// milhar, escala ou literal.
fn resolve(sec: &mut Section) {
    if sec.date {
        for i in 0..sec.toks.len() {
            let Tok::Month(k) = sec.toks[i] else { continue };
            if k > 2 {
                continue;
            }
            let prev = sec.toks[..i]
                .iter()
                .rev()
                .find(|t| !matches!(t, Tok::Lit(_)));
            let next = sec.toks[i + 1..].iter().find(|t| !matches!(t, Tok::Lit(_)));
            let minute = matches!(prev, Some(Tok::Hour(_)) | Some(Tok::Elapsed(b'h', _)))
                || matches!(next, Some(Tok::Second(_)) | Some(Tok::Elapsed(b's', _)));
            if minute {
                sec.toks[i] = Tok::Minute(k);
            }
        }
        return;
    }
    let old = std::mem::take(&mut sec.toks);
    let mut out: Vec<Tok> = Vec::with_capacity(old.len());
    let mut seen_digit = false;
    let mut after_exp = false;
    for (i, t) in old.iter().enumerate() {
        match t {
            Tok::Digit(_) => {
                seen_digit |= !after_exp;
                out.push(t.clone());
            }
            Tok::Exp { .. } => {
                after_exp = true;
                out.push(t.clone());
            }
            Tok::Percent => {
                sec.pct += 1;
                out.push(Tok::Percent);
            }
            Tok::Comma if !after_exp => {
                let next_digit = matches!(old.get(i + 1), Some(Tok::Digit(_)));
                let prev_ok = i > 0 && matches!(old[i - 1], Tok::Digit(_) | Tok::Comma);
                if next_digit && seen_digit {
                    sec.group = true;
                } else if prev_ok && !next_digit {
                    sec.scale += 1;
                } else {
                    push_lit(&mut out, ",");
                }
            }
            Tok::Comma => push_lit(&mut out, ","),
            _ => out.push(t.clone()),
        }
    }
    sec.toks = out;
}

fn push_lit(out: &mut Vec<Tok>, s: &str) {
    if let Some(Tok::Lit(l)) = out.last_mut() {
        l.push_str(s);
    } else {
        out.push(Tok::Lit(s.to_string()));
    }
}

fn parse(code: &str, loc: Locale) -> Option<Parsed> {
    if code.chars().count() > MAX_CODE {
        return None;
    }
    let parts = split_sections(code)?;
    let secs: Vec<Section> = parts
        .iter()
        .map(|p| lex_section(p, loc))
        .collect::<Option<_>>()?;
    let total = secs.len();
    let (text_idx, ns) = if total == 4 {
        (Some(3), 3)
    } else if secs[total - 1].has_text() {
        (Some(total - 1), total - 1)
    } else {
        (None, total)
    };
    let cond_mode = secs[0].cond.is_some() || (ns > 1 && secs[1].cond.is_some());
    Some(Parsed {
        secs,
        text_idx,
        ns,
        cond_mode,
    })
}

thread_local! {
    static CACHE: RefCell<[HashMap<String, Option<Rc<Parsed>>>; 2]> =
        RefCell::new([HashMap::new(), HashMap::new()]);
}

fn parsed(code: &str, loc: Locale) -> Option<Rc<Parsed>> {
    let slot = usize::from(loc == Locale::PtBr);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let m = &mut c[slot];
        if let Some(p) = m.get(code) {
            return p.clone();
        }
        // Código longo demais não entra no cache (TEXTO aceita até 32.767).
        if code.len() > MAX_CODE * 4 {
            return None;
        }
        let p = parse(code, loc).map(Rc::new);
        if m.len() >= CACHE_MAX {
            m.clear();
        }
        m.insert(code.to_string(), p.clone());
        p
    })
}

// ---- Dígitos ----

/// 15 algarismos significativos de `a` (> 0, finito) e o expoente decimal.
fn sci15(a: f64) -> (Vec<u8>, i32) {
    if a == 0.0 || !a.is_finite() {
        return (vec![0; 15], 0);
    }
    let s = format!("{a:.14e}");
    let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
    let ds: Vec<u8> = m
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| b - b'0')
        .collect();
    (ds, e.parse().unwrap_or(0))
}

/// Arredonda (meio para longe do zero) os algarismos `ds`, com `ip`
/// algarismos antes da vírgula, a `decimals` casas: (inteira, decimal).
fn round_digits(ds: &[u8], ip: i64, decimals: usize) -> (String, String) {
    let mut ds = ds.to_vec();
    let mut ip = ip;
    if ip > ds.len() as i64 {
        ds.resize(ip as usize, 0);
    }
    if ip < 0 {
        let z = (-ip) as usize;
        ds.splice(0..0, std::iter::repeat_n(0, z));
        ip = 0;
    }
    let keep = ip as usize + decimals;
    if keep < ds.len() {
        let up = ds[keep] >= 5;
        ds.truncate(keep);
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
    ds.resize(ip as usize + decimals, 0);
    let digit = |d: &u8| char::from(b'0' + d);
    let int: String = ds[..ip as usize].iter().map(digit).collect();
    let int = int.trim_start_matches('0');
    let int = if int.is_empty() { "0" } else { int };
    let frac: String = ds[ip as usize..].iter().map(digit).collect();
    (int.to_string(), frac)
}

fn pad_of(ph: u8) -> &'static str {
    match ph {
        b'0' => "0",
        b'?' => " ",
        _ => "",
    }
}

fn group_char(loc: Locale) -> char {
    match loc {
        Locale::En => ',',
        Locale::PtBr => '.',
    }
}

/// Distribui os algarismos (sem zeros à esquerda) pelos marcadores, da
/// direita para a esquerda. Os que sobram vão para o marcador da esquerda;
/// sem marcadores, voltam como excedente.
fn place_int(digits: &str, phs: &[u8], sep: Option<char>) -> (Vec<String>, String) {
    let d: Vec<char> = digits.chars().collect();
    let (l, k) = (d.len(), phs.len());
    let mut slots = vec![String::new(); k];
    for (s, slot) in slots.iter_mut().enumerate() {
        let j = k - 1 - s;
        let (ch, real) = if j < l {
            (Some(d[l - 1 - j]), true)
        } else {
            match phs[s] {
                b'0' => (Some('0'), true),
                b'?' => (Some(' '), false),
                _ => (None, false),
            }
        };
        if let Some(c) = ch {
            slot.push(c);
            if let (Some(sp), true) = (sep, real) {
                if j > 0 && j % 3 == 0 {
                    slot.push(sp);
                }
            }
        }
    }
    let mut over = String::new();
    for j in (k..l).rev() {
        over.push(d[l - 1 - j]);
        if let Some(sp) = sep {
            if j > 0 && j % 3 == 0 {
                over.push(sp);
            }
        }
    }
    if k > 0 {
        slots[0].insert_str(0, &over);
        over.clear();
    }
    (slots, over)
}

/// Casas decimais: zeros à direita só ficam onde o marcador é `0`.
fn place_frac(frac: &str, phs: &[u8]) -> Vec<String> {
    let f: Vec<char> = frac.chars().collect();
    let mut trim = phs.len();
    while trim > 0 && f.get(trim - 1) == Some(&'0') && phs[trim - 1] != b'0' {
        trim -= 1;
    }
    phs.iter()
        .enumerate()
        .map(|(i, &ph)| match f.get(i) {
            Some(c) if i < trim => c.to_string(),
            _ => pad_of(ph).to_string(),
        })
        .collect()
}

// ---- "Geral" ----

/// "Geral" numa célula: no máximo 11 caracteres, como o Excel em largura
/// padrão (0,333333333; 1,23457E+11), com o separador do idioma.
pub fn general_cell(n: f64, loc: Locale) -> String {
    let s = general_cell_en(n);
    match loc {
        Locale::En => s,
        Locale::PtBr => s.replace('.', ","),
    }
}

fn general_cell_en(n: f64) -> String {
    if n == 0.0 || !n.is_finite() {
        return "0".into();
    }
    let neg = n < 0.0;
    let sign = if neg { "-" } else { "" };
    let avail = CELL_WIDTH - i64::from(neg);
    let (ds, e0) = sci15(n.abs());
    let e0 = i64::from(e0);
    if (-4..avail).contains(&e0) {
        let ip = e0 + 1;
        let dec = if e0 >= 0 { avail - ip - 1 } else { avail - 2 }.max(0) as usize;
        let (i, f) = round_digits(&ds, ip, dec);
        let f = f.trim_end_matches('0');
        let s = if f.is_empty() { i } else { format!("{i}.{f}") };
        if s.len() as i64 <= avail {
            return format!("{sign}{s}");
        }
    }
    let mut e = e0;
    let esz = 2 + e.abs().to_string().len().max(2) as i64;
    let dec = (avail - 2 - esz).max(0) as usize;
    let (mut i, mut f) = round_digits(&ds, 1, dec);
    if i.len() > 1 {
        e += 1;
        i = "1".into();
        f = "0".repeat(dec);
    }
    let f = f.trim_end_matches('0');
    let mant = if f.is_empty() { i } else { format!("{i}.{f}") };
    format!(
        "{sign}{mant}E{}{:02}",
        if e < 0 { '-' } else { '+' },
        e.abs()
    )
}

#[derive(Clone, Copy, PartialEq)]
enum GMode {
    /// Largura de célula (11 caracteres); TEXTO usa o mesmo.
    Cell,
}

fn general_str(x: f64, mode: GMode, loc: Locale) -> String {
    match mode {
        GMode::Cell => general_cell(x, loc),
    }
}

// ---- Números ----

fn render_numeric(sec: &Section, x: f64, loc: Locale, mode: GMode) -> String {
    let toks = &sec.toks;
    let mut x = x;
    for _ in 0..sec.pct {
        x = round15(x * 100.0);
    }
    for _ in 0..sec.scale {
        x = round15(x / 1000.0);
    }
    if !x.is_finite() {
        return HASHES.into();
    }
    let mut slots: Vec<Option<String>> = vec![None; toks.len()];
    if !toks.contains(&Tok::General) {
        let has_exp = toks.iter().any(|t| matches!(t, Tok::Exp { .. }));
        if toks.contains(&Tok::Slash) && !has_exp {
            fill_fraction(sec, x, loc, &mut slots);
        } else if has_exp {
            fill_exp(sec, x, loc, &mut slots);
        } else {
            fill_plain(sec, x, loc, &mut slots);
        }
    }
    let gen = general_str(x, mode, loc);
    let mut out = String::new();
    for (i, t) in toks.iter().enumerate() {
        let slot = slots[i].as_deref();
        match t {
            Tok::Lit(s) => out.push_str(s),
            Tok::Digit(_) => out.push_str(slot.unwrap_or("")),
            Tok::Point => match slot {
                Some(s) => out.push_str(s),
                None => out.push(loc.decimal()),
            },
            Tok::Percent => out.push('%'),
            Tok::Exp { upper, plus } => match slot {
                Some(s) => out.push_str(s),
                None => {
                    out.push(if *upper { 'E' } else { 'e' });
                    out.push(if *plus { '+' } else { '-' });
                }
            },
            Tok::Slash => out.push_str(slot.unwrap_or("/")),
            Tok::FixedDen(d) => match slot {
                Some(s) => out.push_str(s),
                None => out.push_str(&d.to_string()),
            },
            Tok::General | Tok::Text => out.push_str(&gen),
            _ => {}
        }
    }
    out
}

fn digit_idx(toks: &[Tok], lo: usize, hi: usize) -> Vec<usize> {
    (lo..hi.min(toks.len()))
        .filter(|&i| matches!(toks[i], Tok::Digit(_)))
        .collect()
}

fn phs_of(toks: &[Tok], idx: &[usize]) -> Vec<u8> {
    idx.iter()
        .map(|&i| match toks[i] {
            Tok::Digit(c) => c,
            _ => b'#',
        })
        .collect()
}

fn fill_plain(sec: &Section, x: f64, loc: Locale, slots: &mut [Option<String>]) {
    let toks = &sec.toks;
    let point = toks.iter().position(|t| *t == Tok::Point);
    let int_idx = digit_idx(toks, 0, point.unwrap_or(toks.len()));
    let frac_idx = point.map_or_else(Vec::new, |p| digit_idx(toks, p + 1, toks.len()));
    let (ds, e0) = sci15(x);
    let (int_s, frac_s) = round_digits(&ds, i64::from(e0) + 1, frac_idx.len());
    let sep = sec.group.then(|| group_char(loc));
    let digits = int_s.trim_start_matches('0');
    let (parts, over) = place_int(digits, &phs_of(toks, &int_idx), sep);
    for (s, &i) in parts.into_iter().zip(&int_idx) {
        slots[i] = Some(s);
    }
    if !over.is_empty() {
        if let Some(p) = point {
            slots[p] = Some(format!("{over}{}", loc.decimal()));
        }
    }
    let fr = place_frac(&frac_s, &phs_of(toks, &frac_idx));
    for (s, &i) in fr.into_iter().zip(&frac_idx) {
        slots[i] = Some(s);
    }
}

fn fill_exp(sec: &Section, x: f64, loc: Locale, slots: &mut [Option<String>]) {
    let toks = &sec.toks;
    let Some(exp_i) = toks.iter().position(|t| matches!(t, Tok::Exp { .. })) else {
        return;
    };
    let plus = matches!(toks[exp_i], Tok::Exp { plus: true, .. });
    let upper = matches!(toks[exp_i], Tok::Exp { upper: true, .. });
    let point = toks[..exp_i].iter().position(|t| *t == Tok::Point);
    let int_idx = digit_idx(toks, 0, point.unwrap_or(exp_i));
    let frac_idx = point.map_or_else(Vec::new, |p| digit_idx(toks, p + 1, exp_i));
    let exp_idx = digit_idx(toks, exp_i + 1, toks.len());
    let k = frac_idx.len();
    let n = int_idx.len().max(1) as i32;
    let (int_s, frac_s, e) = if x == 0.0 {
        (String::new(), "0".repeat(k), 0)
    } else {
        let (ds, e0) = sci15(x);
        let mut e = e0.div_euclid(n) * n;
        let (mut i, mut f) = round_digits(&ds, i64::from(e0 - e + 1), k);
        if i.len() as i32 > n {
            e += n;
            i = "1".into();
            f = "0".repeat(k);
        }
        (i.trim_start_matches('0').to_string(), f, e)
    };
    let sep = sec.group.then(|| group_char(loc));
    let (parts, over) = place_int(&int_s, &phs_of(toks, &int_idx), sep);
    for (s, &i) in parts.into_iter().zip(&int_idx) {
        slots[i] = Some(s);
    }
    if !over.is_empty() {
        if let Some(p) = point {
            slots[p] = Some(format!("{over}{}", loc.decimal()));
        }
    }
    let fr = place_frac(&frac_s, &phs_of(toks, &frac_idx));
    for (s, &i) in fr.into_iter().zip(&frac_idx) {
        slots[i] = Some(s);
    }
    let e_digits = if e == 0 {
        String::new()
    } else {
        e.abs().to_string()
    };
    let (eparts, eover) = place_int(&e_digits, &phs_of(toks, &exp_idx), None);
    for (s, &i) in eparts.into_iter().zip(&exp_idx) {
        slots[i] = Some(s);
    }
    let sign = if e < 0 {
        "-"
    } else if plus {
        "+"
    } else {
        ""
    };
    slots[exp_i] = Some(format!("{}{sign}{eover}", if upper { 'E' } else { 'e' }));
}

/// Melhor fração `n/d` de `rem` (denominador até `maxd`, ou fixo).
fn best_fraction(rem: f64, fixed: Option<u32>, maxd: u32) -> (u64, u32) {
    if let Some(d) = fixed {
        return ((rem * f64::from(d)).round() as u64, d);
    }
    let mut best = ((rem).round() as u64, 1u32);
    let mut best_err = (rem - best.0 as f64).abs();
    for d in 2..=maxd {
        let n = (rem * f64::from(d)).round();
        let err = (rem - n / f64::from(d)).abs();
        if err + 1e-12 < best_err {
            best = (n as u64, d);
            best_err = err;
        }
    }
    best
}

fn fill_fraction(sec: &Section, x: f64, loc: Locale, slots: &mut [Option<String>]) {
    let toks = &sec.toks;
    let Some(slash) = toks.iter().position(|t| *t == Tok::Slash) else {
        return;
    };
    if x >= 1e15 {
        return;
    }
    let mut num_start = slash;
    while num_start > 0 && matches!(toks[num_start - 1], Tok::Digit(_)) {
        num_start -= 1;
    }
    let num_idx: Vec<usize> = (num_start..slash).collect();
    let (den_idx, fixed): (Vec<usize>, Option<u32>) = match toks.get(slash + 1) {
        Some(Tok::FixedDen(d)) if *d > 0 => (vec![slash + 1], Some(*d)),
        _ => {
            let mut end = slash + 1;
            while end < toks.len() && matches!(toks[end], Tok::Digit(_)) {
                end += 1;
            }
            ((slash + 1..end).collect(), None)
        }
    };
    let int_idx = digit_idx(toks, 0, num_start);
    let has_int = !int_idx.is_empty();
    let den_digits = den_idx.len().clamp(1, 4) as u32;
    let maxd = 10u32.pow(den_digits) - 1;
    let mut ip = if has_int { x.floor() } else { 0.0 };
    let rem = x - ip;
    let (mut n, d) = best_fraction(rem, fixed, maxd);
    if has_int && n >= u64::from(d) {
        ip += (n / u64::from(d)) as f64;
        n %= u64::from(d);
    }
    let sep = sec.group.then(|| group_char(loc));
    let ip_s = if ip == 0.0 {
        if has_int && n == 0 {
            "0".to_string()
        } else {
            String::new()
        }
    } else {
        format!("{ip:.0}")
    };
    let (parts, _) = place_int(&ip_s, &phs_of(toks, &int_idx), sep);
    for (s, &i) in parts.into_iter().zip(&int_idx) {
        slots[i] = Some(s);
    }
    if has_int && n == 0 {
        // Sem parte fracionária: o espaço da fração fica em branco.
        for &i in &num_idx {
            slots[i] = Some(" ".into());
        }
        slots[slash] = Some(" ".into());
        match fixed {
            Some(d) => slots[slash + 1] = Some(" ".repeat(d.to_string().len())),
            None => {
                for &i in &den_idx {
                    slots[i] = Some(" ".into());
                }
            }
        }
        return;
    }
    let (nparts, nover) = place_int(&n.to_string(), &phs_of(toks, &num_idx), None);
    for (s, &i) in nparts.into_iter().zip(&num_idx) {
        slots[i] = Some(s);
    }
    if !nover.is_empty() {
        slots[slash] = Some(format!("{nover}/"));
    }
    match fixed {
        Some(d) => slots[slash + 1] = Some(d.to_string()),
        None => {
            let ds: Vec<char> = d.to_string().chars().collect();
            let phs = phs_of(toks, &den_idx);
            for (k, &i) in den_idx.iter().enumerate() {
                slots[i] = Some(match ds.get(k) {
                    Some(c) => c.to_string(),
                    None => pad_of(phs[k]).to_string(),
                });
            }
        }
    }
}

// ---- Datas e horas ----

const EN_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const EN_MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const PT_MONTHS: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];
const PT_MONTHS_SHORT: [&str; 12] = [
    "jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez",
];
const EN_DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const EN_DAYS_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const PT_DAYS: [&str; 7] = [
    "domingo",
    "segunda-feira",
    "terça-feira",
    "quarta-feira",
    "quinta-feira",
    "sexta-feira",
    "sábado",
];
const PT_DAYS_SHORT: [&str; 7] = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"];

fn month_name(loc: Locale, m: u32, long: bool) -> &'static str {
    let i = (m.clamp(1, 12) - 1) as usize;
    match (loc, long) {
        (Locale::En, true) => EN_MONTHS[i],
        (Locale::En, false) => EN_MONTHS_SHORT[i],
        (Locale::PtBr, true) => PT_MONTHS[i],
        (Locale::PtBr, false) => PT_MONTHS_SHORT[i],
    }
}

fn day_name(loc: Locale, dow: usize, long: bool) -> &'static str {
    match (loc, long) {
        (Locale::En, true) => EN_DAYS[dow % 7],
        (Locale::En, false) => EN_DAYS_SHORT[dow % 7],
        (Locale::PtBr, true) => PT_DAYS[dow % 7],
        (Locale::PtBr, false) => PT_DAYS_SHORT[dow % 7],
    }
}

/// `None`: série fora da faixa válida do sistema de datas.
fn render_date(sec: &Section, v: f64, loc: Locale, date1904: bool) -> Option<String> {
    let toks = &sec.toks;
    let mut n_sub = 0u32;
    let (mut has_time, mut has_ampm, mut has_elapsed, mut has_dmy) = (false, false, false, false);
    for t in toks {
        match t {
            Tok::Sub(n) => {
                n_sub = n_sub.max(u32::from(*n));
                has_time = true;
            }
            Tok::Hour(_) | Tok::Minute(_) | Tok::Second(_) => has_time = true,
            Tok::Ampm { .. } => {
                has_time = true;
                has_ampm = true;
            }
            Tok::Elapsed(..) => {
                has_time = true;
                has_elapsed = true;
            }
            Tok::Year(_) | Tok::Month(_) | Tok::Day(_) => has_dmy = true,
            _ => {}
        }
    }
    if !v.is_finite() || v < 0.0 || v > 1e9 {
        return None;
    }
    let unit = 10u64.pow(n_sub);
    let per_day = 86_400 * unit;
    let mut day = v.floor();
    let mut ticks = 0u64;
    if has_time {
        ticks = ((v - day) * per_day as f64).round() as u64;
        if ticks >= per_day {
            ticks -= per_day;
            day += 1.0;
        }
    }
    let ymd = if has_dmy || !has_elapsed {
        Some(serial_to_ymd(day, date1904)?)
    } else {
        None
    };
    let (y, mo, d) = ymd.unwrap_or((1900, 1, 0));
    let dow = ((day as i64 + if date1904 { 1462 } else { 0 }) - 1).rem_euclid(7) as usize;
    let secs = ticks / unit;
    let (h, mi, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    let sub = ticks % unit;
    let total_secs = day as u64 * 86_400 + secs;
    let mut out = String::new();
    for t in toks {
        match t {
            Tok::Lit(s) => out.push_str(s),
            Tok::Text => {}
            Tok::Year(2) => out.push_str(&format!("{:02}", y % 100)),
            Tok::Year(_) => out.push_str(&format!("{y:04}")),
            Tok::Month(1) => out.push_str(&mo.to_string()),
            Tok::Month(2) => out.push_str(&format!("{mo:02}")),
            Tok::Month(3) => out.push_str(month_name(loc, mo, false)),
            Tok::Month(4) => out.push_str(month_name(loc, mo, true)),
            Tok::Month(_) => {
                if let Some(c) = month_name(loc, mo, true).chars().next() {
                    out.extend(c.to_uppercase());
                }
            }
            Tok::Day(1) => out.push_str(&d.to_string()),
            Tok::Day(2) => out.push_str(&format!("{d:02}")),
            Tok::Day(3) => out.push_str(day_name(loc, dow, false)),
            Tok::Day(_) => out.push_str(day_name(loc, dow, true)),
            Tok::Hour(n) => {
                let hh = if has_ampm {
                    if h % 12 == 0 {
                        12
                    } else {
                        h % 12
                    }
                } else {
                    h
                };
                out.push_str(&pad(hh, *n));
            }
            Tok::Minute(n) => out.push_str(&pad(mi, *n)),
            Tok::Second(n) => out.push_str(&pad(s, *n)),
            Tok::Sub(n) => {
                let n = u32::from(*n);
                let v = if n_sub >= n {
                    sub / 10u64.pow(n_sub - n)
                } else {
                    sub * 10u64.pow(n - n_sub)
                };
                out.push(loc.decimal());
                out.push_str(&format!("{v:0w$}", w = n as usize));
            }
            Tok::Ampm { short, lower } => {
                let pm = h >= 12;
                let s = match (short, pm) {
                    (false, false) => "AM",
                    (false, true) => "PM",
                    (true, false) => "A",
                    (true, true) => "P",
                };
                out.push_str(&if *lower { s.to_lowercase() } else { s.into() });
            }
            Tok::Elapsed(c, n) => {
                let v = match c {
                    b'h' => total_secs / 3600,
                    b'm' => total_secs / 60,
                    _ => total_secs,
                };
                out.push_str(&format!("{v:0w$}", w = usize::from(*n)));
            }
            _ => {}
        }
    }
    Some(out)
}

fn pad(v: u64, letters: u8) -> String {
    if letters >= 2 {
        format!("{v:02}")
    } else {
        v.to_string()
    }
}

// ---- Escolha da seção e API ----

enum Fail {
    Overflow,
}

fn pick(p: &Parsed, v: f64) -> Option<(usize, bool)> {
    if p.ns == 0 {
        return None;
    }
    let idx = if p.cond_mode {
        let c0 = p.secs[0].cond;
        let c1 = if p.ns > 1 { p.secs[1].cond } else { None };
        if c0.is_some_and(|c| c.test(v)) {
            0
        } else if c1.is_some_and(|c| c.test(v)) {
            1
        } else if p.ns >= 3 && c0.is_some() && c1.is_some() {
            2
        } else if p.ns >= 2 {
            1
        } else {
            0
        }
    } else {
        match p.ns {
            1 => 0,
            2 => usize::from(v < 0.0),
            _ => {
                if v > 0.0 {
                    0
                } else if v < 0.0 {
                    1
                } else {
                    2
                }
            }
        }
    };
    Some((idx, !p.cond_mode && idx == 1))
}

fn render_text(sec: &Section, s: &str) -> String {
    let mut out = String::new();
    for t in &sec.toks {
        match t {
            Tok::Lit(l) => out.push_str(l),
            Tok::Text => out.push_str(s),
            _ => {}
        }
    }
    out
}

fn format_number(
    p: &Parsed,
    v: f64,
    loc: Locale,
    date1904: bool,
    mode: GMode,
) -> Result<Formatted, Fail> {
    let Some((idx, dedicated)) = pick(p, v) else {
        // Só há seção de texto: o número aparece em "Geral" dentro dela.
        let sec = &p.secs[p.text_idx.unwrap_or(0)];
        return Ok(Formatted {
            text: render_text(sec, &general_str(v, mode, loc)),
            color: sec.color,
        });
    };
    let sec = &p.secs[idx];
    let text = if sec.date {
        let dv = if dedicated { v.abs() } else { v };
        render_date(sec, dv, loc, date1904).ok_or(Fail::Overflow)?
    } else {
        let body = render_numeric(sec, v.abs(), loc, mode);
        if v < 0.0 && !dedicated {
            format!("-{body}")
        } else {
            body
        }
    };
    Ok(Formatted {
        text,
        color: sec.color,
    })
}

fn is_general(code: &str) -> bool {
    let t = code.trim();
    t.eq_ignore_ascii_case("general") || t.eq_ignore_ascii_case("geral")
}

/// Núcleo comum: `None` = código inválido.
fn core(
    v: &Value,
    code: &str,
    loc: Locale,
    date1904: bool,
    mode: GMode,
) -> Option<Result<Formatted, Fail>> {
    let plain = |text: String| Some(Ok(Formatted { text, color: None }));
    match v {
        Value::Error(k) => return plain(loc.error_name(*k).to_string()),
        Value::Bool(b) => return plain(loc.bool_name(*b).to_string()),
        Value::Empty | Value::Array(_) => return plain(String::new()),
        _ => {}
    }
    if let Value::Number(n) = v {
        if !n.is_finite() {
            return plain(loc.error_name(crate::formula::value::ErrorKind::Num).into());
        }
        if is_general(code) {
            return plain(general_str(*n, mode, loc));
        }
    }
    let p = parsed(code, loc)?;
    match v {
        Value::Number(n) => Some(format_number(&p, *n, loc, date1904, mode)),
        Value::Text(s) => Some(Ok(match p.text_idx {
            Some(i) => Formatted {
                text: render_text(&p.secs[i], s),
                color: p.secs[i].color,
            },
            None => Formatted {
                text: s.to_string(),
                color: None,
            },
        })),
        _ => None,
    }
}

/// Formata um valor de célula com o código de formato do Excel (forma do
/// arquivo: `.` decimal, `,` milhar, nomes em inglês). Saída no idioma `loc`
/// (separadores, nomes de mês e dia da semana, AM/PM). Código vazio ou
/// inválido: "Geral". Data ou hora fora da faixa: `########`.
pub fn format(v: &Value, code: &str, loc: Locale, date1904: bool) -> Formatted {
    let code = if code.trim().is_empty() {
        "General"
    } else {
        code
    };
    match core(v, code, loc, date1904, GMode::Cell) {
        Some(Ok(f)) => f,
        Some(Err(Fail::Overflow)) => Formatted {
            text: HASHES.into(),
            color: None,
        },
        None => {
            let text = match v {
                Value::Number(n) => general_cell(*n, loc),
                Value::Text(s) => s.to_string(),
                _ => String::new(),
            };
            Formatted { text, color: None }
        }
    }
}

/// Resultado de [`text`].
#[derive(Debug, PartialEq)]
pub(crate) enum TextOut {
    Text(String),
    /// Data ou hora fora da faixa: `#VALUE!`.
    OutOfRange,
    /// Código que o interpretador não entende, ou caso que o Excel não
    /// confirmou: não calculado (R14), nunca um erro dado como certo.
    Unsupported,
}

/// Como a função TEXT do Excel ("Geral" como na célula).
pub(crate) fn text(v: &Value, code: &str, loc: Locale, date1904: bool) -> TextOut {
    if code.is_empty() {
        return TextOut::Text(String::new());
    }
    let Some(p) = parsed(code, loc) else {
        return TextOut::Unsupported;
    };
    // Negativo em formato com condições: o sinal não foi conferido no Excel.
    if p.cond_mode && matches!(v, Value::Number(n) if *n < 0.0) {
        return TextOut::Unsupported;
    }
    match core(v, code, loc, date1904, GMode::Cell) {
        Some(Ok(f)) => TextOut::Text(f.text),
        Some(Err(Fail::Overflow)) => TextOut::OutOfRange,
        None => TextOut::Unsupported,
    }
}

/// Código dos formatos internos 0–49 (os que existem); 14 e 22 dependem do
/// idioma (en-US: "m/d/yyyy", "m/d/yyyy h:mm"; pt-BR: "dd/mm/yyyy",
/// "dd/mm/yyyy hh:mm"). 5–8 usam a moeda do idioma; 23–36 (idiomas
/// asiáticos) e acima de 49 não existem aqui.
pub fn builtin(id: u32, loc: Locale) -> Option<&'static str> {
    let pt = loc == Locale::PtBr;
    Some(match id {
        0 => "General",
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5 if pt => "\"R$\" #,##0_);\\(\"R$\" #,##0\\)",
        5 => "\"$\"#,##0_);\\(\"$\"#,##0\\)",
        6 if pt => "\"R$\" #,##0_);[Red]\\(\"R$\" #,##0\\)",
        6 => "\"$\"#,##0_);[Red]\\(\"$\"#,##0\\)",
        7 if pt => "\"R$\" #,##0.00_);\\(\"R$\" #,##0.00\\)",
        7 => "\"$\"#,##0.00_);\\(\"$\"#,##0.00\\)",
        8 if pt => "\"R$\" #,##0.00_);[Red]\\(\"R$\" #,##0.00\\)",
        8 => "\"$\"#,##0.00_);[Red]\\(\"$\"#,##0.00\\)",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 if pt => "dd/mm/yyyy",
        14 => "m/d/yyyy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 if pt => "dd/mm/yyyy hh:mm",
        22 => "m/d/yyyy h:mm",
        37 => "#,##0 ;(#,##0)",
        38 => "#,##0 ;[Red](#,##0)",
        39 => "#,##0.00;(#,##0.00)",
        40 => "#,##0.00;[Red](#,##0.00)",
        41 => "_(* #,##0_);_(* \\(#,##0\\);_(* \"-\"_);_(@_)",
        42 => "_(\"$\"* #,##0_);_(\"$\"* \\(#,##0\\);_(\"$\"* \"-\"_);_(@_)",
        43 => "_(* #,##0.00_);_(* \\(#,##0.00\\);_(* \"-\"??_);_(@_)",
        44 => "_(\"$\"* #,##0.00_);_(\"$\"* \\(#,##0.00\\);_(\"$\"* \"-\"??_);_(@_)",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mmss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => return None,
    })
}

/// O formato mostra data ou hora? (para a interface escolher alinhamento e
/// editor). Código inválido: não.
pub fn is_date_format(code: &str) -> bool {
    let Some(p) = parsed(code, Locale::En) else {
        return false;
    };
    p.secs
        .iter()
        .enumerate()
        .any(|(i, s)| s.date && p.text_idx != Some(i))
}

// ---- Código da tela ↔ código do arquivo ----

const PT_COLORS: [(&str, &str); 8] = [
    ("preto", "Black"),
    ("azul", "Blue"),
    ("ciano", "Cyan"),
    ("verde", "Green"),
    ("magenta", "Magenta"),
    ("vermelho", "Red"),
    ("branco", "White"),
    ("amarelo", "Yellow"),
];

fn convert_bracket(content: &str, to_file: bool) -> String {
    let low = content.to_lowercase();
    if to_file {
        if let Some((_, en)) = PT_COLORS.iter().find(|(pt, _)| *pt == low) {
            return (*en).to_string();
        }
        if let Some(n) = low.strip_prefix("cor") {
            if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
                return format!("Color{n}");
            }
        }
    } else {
        if let Some((pt, _)) = PT_COLORS.iter().find(|(_, en)| en.to_lowercase() == low) {
            let mut c = pt.chars();
            return c
                .next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or_default();
        }
        if let Some(n) = low.strip_prefix("color") {
            if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
                return format!("Cor{n}");
            }
        }
    }
    content.to_string()
}

/// Converte um código entre a tela do idioma e o arquivo. Em português: `,`
/// decimal e `.` milhar na tela, `aaaa` para o ano, `Geral`, `[Vermelho]`.
fn convert(code: &str, loc: Locale, to_file: bool) -> String {
    if loc == Locale::En {
        return code.to_string();
    }
    let ch: Vec<char> = code.chars().collect();
    let prot = protected(&ch);
    let n = ch.len();
    let year_in = if to_file { 'a' } else { 'y' };
    let mut out = String::with_capacity(code.len());
    let mut start = 0;
    while start <= n {
        let mut end = start;
        while end < n && !(ch[end] == ';' && !prot[end]) {
            end += 1;
        }
        convert_section(
            &ch[start..end],
            &prot[start..end],
            year_in,
            to_file,
            &mut out,
        );
        if end < n {
            out.push(';');
        }
        start = end + 1;
    }
    out
}

fn convert_section(ch: &[char], prot: &[bool], year_in: char, to_file: bool, out: &mut String) {
    let date = scan_is_date(ch, prot, year_in);
    let n = ch.len();
    let mut i = 0;
    while i < n {
        let c = ch[i];
        if prot[i] {
            if c == '[' {
                let mut j = i + 1;
                let mut s = String::new();
                while j < n && ch[j] != ']' {
                    s.push(ch[j]);
                    j += 1;
                }
                out.push('[');
                out.push_str(&convert_bracket(&s, to_file));
                if j < n {
                    out.push(']');
                }
                i = j + 1;
            } else {
                out.push(c);
                i += 1;
            }
            continue;
        }
        let lc = c.to_ascii_lowercase();
        if lc == 'g' {
            let (from, to_en, to_pt) = ("geral", "General", "general");
            if to_file && starts_ci(&ch[i..], from) {
                out.push_str(to_en);
                i += from.len();
                continue;
            }
            if !to_file && starts_ci(&ch[i..], to_pt) {
                out.push_str("Geral");
                i += to_pt.len();
                continue;
            }
        }
        if lc == 'a' && (starts_ci(&ch[i..], "am/pm") || starts_ci(&ch[i..], "a/p")) {
            let len = if starts_ci(&ch[i..], "am/pm") { 5 } else { 3 };
            out.extend(&ch[i..i + len]);
            i += len;
            continue;
        }
        let mapped = if date {
            if lc == year_in {
                let to = if to_file { 'y' } else { 'a' };
                if c.is_ascii_uppercase() {
                    to.to_ascii_uppercase()
                } else {
                    to
                }
            } else if to_file && c == ',' && sub_second(ch, i) {
                '.'
            } else if !to_file && c == '.' && sub_second(ch, i) {
                ','
            } else {
                c
            }
        } else {
            match c {
                '.' => ',',
                ',' => '.',
                c => c,
            }
        };
        out.push(mapped);
        i += 1;
    }
}

/// O separador na posição `i` vem logo depois de `s`/`ss` e antes de `0`.
fn sub_second(ch: &[char], i: usize) -> bool {
    i > 0
        && ch[i - 1].eq_ignore_ascii_case(&'s')
        && ch.get(i + 1) == Some(&'0')
        && !ch[..i].is_empty()
}

/// Código digitado na tela (pt-BR: `,` decimal, `.` milhar, `aaaa`, `Geral`,
/// `[Vermelho]`) → forma do arquivo. Em inglês, não muda.
pub fn code_to_file(code: &str, loc: Locale) -> String {
    convert(code, loc, true)
}

/// Forma do arquivo → código mostrado na tela do idioma.
pub fn code_to_display(code: &str, loc: Locale) -> String {
    convert(code, loc, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(x: f64) -> Value {
        Value::Number(x)
    }

    fn fe(x: f64, code: &str) -> String {
        format(&n(x), code, Locale::En, false).text
    }

    fn fp(x: f64, code: &str) -> String {
        format(&n(x), code, Locale::PtBr, false).text
    }

    fn ft(s: &str, code: &str) -> String {
        format(&Value::text(s), code, Locale::En, false).text
    }

    #[test]
    fn grouping_and_decimals() {
        assert_eq!(fe(1234.567, "#,##0.00"), "1,234.57");
        assert_eq!(fp(1234.567, "#,##0.00"), "1.234,57");
        assert_eq!(fe(0.5, "0.00"), "0.50");
        assert_eq!(fe(0.5, "#.##"), ".5");
        assert_eq!(fe(3.0, "#.##"), "3.");
        assert_eq!(fe(0.0, "#"), "");
        assert_eq!(fe(5.0, "000"), "005");
        assert_eq!(fe(1234567.0, "#,##0"), "1,234,567");
        assert_eq!(fe(5.0, "0,000"), "0,005");
        assert_eq!(fe(1.25, "0.0#"), "1.25");
        assert_eq!(fe(1.5, "0.0#"), "1.5");
        assert_eq!(fe(2.675, "0.00"), "2.68");
        assert_eq!(fe(-2.5, "0"), "-3");
        assert_eq!(fe(999.5, "0"), "1000");
        assert_eq!(fe(12.5, ".00"), "12.50");
        assert_eq!(fe(1.5, "0.0?"), "1.5 ");
        assert_eq!(fe(1234.5, "000-0000"), "000-1235");
        assert_eq!(fe(5551234.0, "(000) 000-0000"), "(000) 555-1234");
    }

    #[test]
    fn percent_scale_and_exponent() {
        assert_eq!(fe(0.125, "0%"), "13%");
        assert_eq!(fe(0.07, "0%"), "7%");
        assert_eq!(fe(0.256, "0.0%"), "25.6%");
        assert_eq!(fe(12345.0, "0.00E+00"), "1.23E+04");
        assert_eq!(fe(0.00012345, "0.00E+00"), "1.23E-04");
        assert_eq!(fe(12345.0, "0.00E-00"), "1.23E04");
        assert_eq!(fe(12345.0, "0.00e+0"), "1.23e+4");
        assert_eq!(fe(0.0, "0.00E+00"), "0.00E+00");
        assert_eq!(fe(99999.0, "0.0E+0"), "1.0E+5");
        assert_eq!(fe(12345.0, "##0.0E+0"), "12.3E+3");
        assert_eq!(fe(1234567.0, "0.0,,"), "1.2");
        assert_eq!(fe(1234567.0, "0.0,\"K\""), "1234.6K");
        assert_eq!(fe(1234567.0, "#,##0,"), "1,235");
    }

    #[test]
    fn fractions() {
        assert_eq!(fe(1.25, "# ?/?"), "1 1/4");
        assert_eq!(fe(2.0, "# ?/?"), "2    ");
        assert_eq!(fe(0.5, "# ?/?"), " 1/2");
        assert_eq!(fe(1.5, "# ??/??"), "1  1/2 ");
        assert_eq!(fe(0.3333333333, "?/?"), "1/3");
        assert_eq!(fe(2.5, "?/?"), "5/2");
        assert_eq!(fe(1.3, "# ?/8"), "1 2/8");
        assert_eq!(fe(1.99, "# ?/?"), "2    ");
        assert_eq!(fe(-1.25, "# ?/?"), "-1 1/4");
        assert_eq!(fe(4.14, "# ??/??"), "4  7/50");
        assert_eq!(fe(4.14, "# ?/?"), "4 1/7");
        assert_eq!(fe(0.3333, "# ???/???"), "   1/3  ");
    }

    #[test]
    fn sections_conditions_colors() {
        let r = format(&n(-5.0), "#,##0;[Red](#,##0)", Locale::En, false);
        assert_eq!(r.text, "(5)");
        assert_eq!(r.color, Some(Color::Rgb(0xFF0000)));
        let p = format(&n(5.0), "#,##0;[Red](#,##0)", Locale::En, false);
        assert_eq!((p.text.as_str(), p.color), ("5", None));
        assert_eq!(fe(0.0, "0;-0;\"zero\""), "zero");
        assert_eq!(fe(-3.0, "0;-0;\"zero\""), "-3");
        assert_eq!(fe(-3.0, "0"), "-3");
        assert_eq!(fe(-3.0, "0;0"), "3");
        assert_eq!(fe(-3.0, "$#,##0"), "-$3");
        assert_eq!(fe(150.0, "[>100]\"big\";\"small\""), "big");
        assert_eq!(fe(50.0, "[>100]\"big\";\"small\""), "small");
        // Com condições, o sinal de menos aparece (o Excel não confirmado).
        assert_eq!(fe(-10.0, "[>100]\"a\";[<=-5]\"b\";\"c\""), "-b");
        assert_eq!(fe(-10.0, "[>100]0;[<=-5]0;0"), "-10");
        assert_eq!(fe(0.0, "[>100]\"a\";[<=-5]\"b\";\"c\""), "c");
        assert_eq!(fe(-1.0, "[<0]0.0;0"), "-1.0");
        let c = format(&n(1.0), "[Color10]0", Locale::En, false);
        assert_eq!(c.color, Some(Color::Indexed(10)));
        assert!(format(&n(1.0), "[Color57]0", Locale::En, false)
            .text
            .starts_with('1'));
        assert_eq!(fe(1234.0, "[>=1000]0.0,\"K\";0"), "1.2K");
        assert_eq!(fe(5.0, ";;;"), "");
    }

    #[test]
    fn text_sections() {
        assert_eq!(ft("abc", "@\" kg\""), "abc kg");
        assert_eq!(ft("abc", "0.00"), "abc");
        assert_eq!(ft("abc", "0;0;0;\"[\"@\"]\""), "[abc]");
        assert_eq!(ft("abc", "0.00;@\"!\""), "abc!");
        assert_eq!(fe(12.0, "@"), "12");
        assert_eq!(fe(12.5, "@\" kg\""), "12.5 kg");
        let v = Value::text("x");
        assert_eq!(format(&v, "General", Locale::En, false).text, "x");
    }

    #[test]
    fn literals() {
        assert_eq!(fe(5.0, "0\" kg\""), "5 kg");
        assert_eq!(fe(5.0, "0\\ \\k\\g"), "5 kg");
        assert_eq!(fe(5.0, "0_)"), "5 ");
        assert_eq!(fe(5.0, "(0)"), "(5)");
        assert_eq!(fe(5.0, "*-0"), "5");
        assert_eq!(fe(5.0, "0 \"€\""), "5 €");
        assert_eq!(fe(5.0, "\"x\"0.0"), "x5.0");
        assert_eq!(fe(1234.5, "0 \"a,b;c\""), "1235 a,b;c");
    }

    #[test]
    fn currency_codes() {
        assert_eq!(fp(2.5, "[$R$-416] #,##0.00"), "R$ 2,50");
        assert_eq!(fe(2.5, "[$€-2] #,##0.00"), "€ 2.50");
        assert_eq!(fe(2.5, "[$-409]0.0"), "2.5");
        assert_eq!(fe(45366.0, "[$-F800]"), "Friday, March 15, 2024");
        assert_eq!(fp(45366.0, "[$-F800]"), "sexta-feira, 15 de março de 2024");
        assert_eq!(fe(45366.4375, "[$-F400]"), "10:30:00 AM");
        assert_eq!(fp(45366.4375, "[$-F400]"), "10:30:00");
    }

    #[test]
    fn general_formats() {
        assert_eq!(fe(1.0 / 3.0, "General"), "0.333333333");
        assert_eq!(fp(1.0 / 3.0, "General"), "0,333333333");
        assert_eq!(fe(123456789012.0, "General"), "1.23457E+11");
        assert_eq!(fe(12345678901.0, "General"), "12345678901");
        assert_eq!(fe(-1.0 / 3.0, "General"), "-0.33333333");
        assert_eq!(fe(0.1 + 0.2, "General"), "0.3");
        assert_eq!(fe(1234.5, ""), "1234.5");
        assert_eq!(fe(0.0000123, "General"), "1.23E-05");
        assert_eq!(fe(0.000123456789, "General"), "0.000123457");
        assert_eq!(fe(1e-10, "General"), "1E-10");
        assert_eq!(fe(5.0, "General\" u\""), "5 u");
        assert_eq!(general_cell(100.0, Locale::En), "100");
        assert_eq!(general_cell(99999999999.6, Locale::En), "1E+11");
        assert_eq!(fe(5.0, "Geral"), "5");
    }

    #[test]
    fn invalid_codes_fall_back_to_general() {
        assert_eq!(fe(1.5, "0.0x"), "1.5");
        assert_eq!(fe(1.5, "[Foo]0"), "1.5");
        assert_eq!(fe(1.5, "0;0;0;0;0"), "1.5");
        assert_eq!(fe(1.5, &"0".repeat(300)), "1.5");
        assert_eq!(ft("abc", "0.0x"), "abc");
        assert!(!is_date_format("0.0x"));
        assert!(format(&n(f64::MAX), "0%%%%%%%%%%%%", Locale::En, false)
            .text
            .starts_with('#'));
        // Entradas estranhas não entram em pânico.
        for code in [
            "[",
            "\"",
            "\\",
            "_",
            "*",
            "0.",
            ".0.0",
            "0,,,",
            ",0",
            "E+",
            "0E+",
            "?/",
            "/?",
            "# ?/0",
            "[$",
            "[$-",
            "[h",
            "mm:ss.0000",
            "[>",
            "[>x]0",
            "@@",
            "0/0/0/0",
        ] {
            let _ = format(&n(1234.5678), code, Locale::PtBr, false);
            let _ = format(&Value::text("t"), code, Locale::En, true);
            let _ = code_to_file(code, Locale::PtBr);
            let _ = code_to_display(code, Locale::PtBr);
        }
    }

    #[test]
    fn hundreds_of_zeros_after_seconds_do_not_overflow() {
        // 256+ zeros estouravam o contador de casas (u8) em debug.
        for zeros in [4, 255, 256, 300, 5000] {
            let code = format!("h:mm:ss.{}", "0".repeat(zeros));
            let _ = format(&n(0.5), &code, Locale::PtBr, false);
            let _ = code_to_file(&code, Locale::PtBr);
            let _ = code_to_display(&code, Locale::PtBr);
        }
    }

    #[test]
    fn dates() {
        assert_eq!(fe(45366.0, "dd/mm/yyyy"), "15/03/2024");
        assert_eq!(fe(45366.0, "yyyy-mm-dd"), "2024-03-15");
        assert_eq!(fe(45366.0, "d/m/yy"), "15/3/24");
        assert_eq!(fe(45366.0, "dddd"), "Friday");
        assert_eq!(fe(45366.0, "ddd"), "Fri");
        assert_eq!(fp(45366.0, "dddd"), "sexta-feira");
        assert_eq!(fp(45366.0, "ddd"), "sex");
        assert_eq!(fe(45366.0, "mmmm"), "March");
        assert_eq!(fe(45366.0, "mmm"), "Mar");
        assert_eq!(fp(45366.0, "mmm"), "mar");
        assert_eq!(fp(45366.0, "mmmm"), "março");
        assert_eq!(fe(45366.0, "mmmmm"), "M");
        assert_eq!(fe(45366.0, "d-mmm-yy"), "15-Mar-24");
        assert_eq!(fe(45366.0, "yyyy\"T\"mm"), "2024T03");
        assert_eq!(fe(45366.0, "[$-409]d mmmm yyyy"), "15 March 2024");
        // Série 59, 60, 61 do sistema 1900.
        assert_eq!(fe(59.0, "yyyy-mm-dd"), "1900-02-28");
        assert_eq!(fe(60.0, "yyyy-mm-dd"), "1900-02-29");
        assert_eq!(fe(61.0, "yyyy-mm-dd"), "1900-03-01");
        assert_eq!(fe(61.0, "dddd"), "Thursday");
        assert_eq!(fe(1.0, "dddd"), "Sunday");
        assert_eq!(fe(0.0, "d/m/yyyy"), "0/1/1900");
        assert_eq!(fe(2958465.0, "yyyy-mm-dd"), "9999-12-31");
        // 1904.
        let v = format(&n(0.0), "yyyy-mm-dd", Locale::En, true);
        assert_eq!(v.text, "1904-01-01");
        let v = format(&n(0.0), "dddd", Locale::En, true);
        assert_eq!(v.text, "Friday");
    }

    #[test]
    fn times() {
        assert_eq!(fe(45366.4375, "hh:mm"), "10:30");
        assert_eq!(fe(45366.4375, "h:mm:ss"), "10:30:00");
        assert_eq!(fe(45366.4375, "h:mm AM/PM"), "10:30 AM");
        assert_eq!(fe(45366.6875, "h:mm AM/PM"), "4:30 PM");
        assert_eq!(fe(45366.6875, "h:mm am/pm"), "4:30 pm");
        assert_eq!(fe(45366.6875, "h:mm A/P"), "4:30 P");
        assert_eq!(fe(45366.0, "h:mm AM/PM"), "12:00 AM");
        assert_eq!(fe(45366.5, "h:mm AM/PM"), "12:00 PM");
        assert_eq!(fe(45366.4375, "dd/mm/yyyy hh:mm"), "15/03/2024 10:30");
        assert_eq!(fe(1.5, "[h]:mm"), "36:00");
        assert_eq!(fe(1.5, "[hh]:mm:ss"), "36:00:00");
        assert_eq!(fe(0.5, "[m]"), "720");
        assert_eq!(fe(0.5, "[s]"), "43200");
        assert_eq!(fe(0.0104166667, "mm:ss"), "15:00");
        assert_eq!(fe(0.0104166667, "[mm]:ss"), "15:00");
        assert_eq!(fe(0.75, "h \"h\" mm \"min\""), "18 h 00 min");
        // Segundos: arredonda ao segundo e passa o vai-um adiante.
        assert_eq!(fe(0.99999, "h:mm:ss"), "23:59:59");
        assert_eq!(fe(0.999999, "h:mm:ss"), "0:00:00");
        assert_eq!(fe(45366.999999, "dd/mm/yyyy h:mm:ss"), "16/03/2024 0:00:00");
        assert_eq!(fe(45366.999999, "dd/mm/yyyy"), "15/03/2024");
        assert_eq!(fe(0.5 + 0.25 / 86400.0, "h:mm:ss.0"), "12:00:00.3");
        assert_eq!(fe(0.5 + 0.1234 / 86400.0, "h:mm:ss.000"), "12:00:00.123");
        assert_eq!(fe(0.5, "mm"), "01");
        assert_eq!(fe(0.5, "m"), "1");
        assert_eq!(fe(45366.4375, "mm/dd hh:mm"), "03/15 10:30");
        // Fora da faixa.
        assert_eq!(fe(-1.0, "dd/mm/yyyy"), "########");
        assert_eq!(fe(3000000.0, "yyyy"), "########");
        assert_eq!(fe(-0.5, "h:mm"), "########");
        assert_eq!(fe(-1.0, "[h]:mm"), "########");
    }

    #[test]
    fn non_numeric_values() {
        let en = |v: &Value| format(v, "0.00", Locale::En, false).text;
        let pt = |v: &Value| format(v, "0.00", Locale::PtBr, false).text;
        assert_eq!(en(&Value::Bool(true)), "TRUE");
        assert_eq!(pt(&Value::Bool(false)), "FALSO");
        let e = Value::Error(crate::formula::value::ErrorKind::Div0);
        assert_eq!(en(&e), "#DIV/0!");
        let e = Value::Error(crate::formula::value::ErrorKind::Value);
        assert_eq!(pt(&e), "#VALOR!");
        assert_eq!(en(&Value::Empty), "");
    }

    #[test]
    fn builtin_codes() {
        assert_eq!(builtin(0, Locale::En), Some("General"));
        assert_eq!(builtin(14, Locale::En), Some("m/d/yyyy"));
        assert_eq!(builtin(14, Locale::PtBr), Some("dd/mm/yyyy"));
        assert_eq!(builtin(22, Locale::En), Some("m/d/yyyy h:mm"));
        assert_eq!(builtin(22, Locale::PtBr), Some("dd/mm/yyyy hh:mm"));
        assert_eq!(builtin(49, Locale::En), Some("@"));
        assert_eq!(builtin(30, Locale::En), None);
        assert_eq!(builtin(50, Locale::En), None);
        for id in 0..50 {
            for loc in [Locale::En, Locale::PtBr] {
                if let Some(c) = builtin(id, loc) {
                    assert!(parse(c, loc).is_some(), "builtin {id}: {c}");
                }
            }
        }
        assert_eq!(fe(1234.5, builtin(37, Locale::En).unwrap()), "1,235 ");
        assert_eq!(fe(-1234.5, builtin(37, Locale::En).unwrap()), "(1,235)");
        assert_eq!(fe(0.5, builtin(10, Locale::En).unwrap()), "50.00%");
        assert_eq!(fe(1234.5, builtin(4, Locale::En).unwrap()), "1,234.50");
        assert_eq!(fe(45366.0, builtin(14, Locale::En).unwrap()), "3/15/2024");
        assert_eq!(
            fp(45366.0, builtin(14, Locale::PtBr).unwrap()),
            "15/03/2024"
        );
        assert_eq!(fe(1.5, builtin(46, Locale::En).unwrap()), "36:00:00");
        assert_eq!(fe(1.0, builtin(41, Locale::En).unwrap()), " 1 ");
    }

    #[test]
    fn date_detection() {
        assert!(is_date_format("dd/mm/yyyy"));
        assert!(is_date_format("[h]:mm"));
        assert!(is_date_format("h:mm AM/PM"));
        assert!(is_date_format("[$-F800]"));
        assert!(is_date_format("0;[Red]dd/mm"));
        assert!(!is_date_format("0.00"));
        assert!(!is_date_format("General"));
        assert!(!is_date_format("#,##0.00 \"d\""));
        assert!(!is_date_format("[Red]0"));
        assert!(!is_date_format("@"));
    }

    #[test]
    fn screen_codes() {
        let pt = Locale::PtBr;
        assert_eq!(code_to_file("#.##0,00", pt), "#,##0.00");
        assert_eq!(code_to_display("#,##0.00", pt), "#.##0,00");
        assert_eq!(code_to_file("\"R$\" #.##0,00", pt), "\"R$\" #,##0.00");
        assert_eq!(code_to_file("dd/mm/aaaa", pt), "dd/mm/yyyy");
        assert_eq!(code_to_display("dd/mm/yyyy hh:mm", pt), "dd/mm/aaaa hh:mm");
        assert_eq!(code_to_file("dd.mm.aaaa", pt), "dd.mm.yyyy");
        assert_eq!(code_to_file("h:mm:ss,00", pt), "h:mm:ss.00");
        assert_eq!(code_to_display("h:mm:ss.00", pt), "h:mm:ss,00");
        assert_eq!(code_to_file("h:mm AM/PM", pt), "h:mm AM/PM");
        assert_eq!(code_to_file("Geral", pt), "General");
        assert_eq!(code_to_display("General", pt), "Geral");
        assert_eq!(code_to_file("0,00;[Vermelho]-0,00", pt), "0.00;[Red]-0.00");
        assert_eq!(
            code_to_display("0.00;[Red]-0.00", pt),
            "0,00;[Vermelho]-0,00"
        );
        assert_eq!(code_to_file("[Cor10]0", pt), "[Color10]0");
        assert_eq!(code_to_file("[$R$-416] #.##0,00", pt), "[$R$-416] #,##0.00");
        assert_eq!(code_to_file("0,0\"a.b\"", pt), "0.0\"a.b\"");
        assert_eq!(code_to_file("#,##0.00", Locale::En), "#,##0.00");
        assert_eq!(code_to_file("0,0;0,0;;@", pt), "0.0;0.0;;@");
    }

    #[test]
    fn cache_is_bounded() {
        for i in 0..1500 {
            let _ = fe(1.0, &format!("0.0\"{i}\""));
        }
        assert_eq!(fe(1.0, "0.0\"x\""), "1.0x");
    }
}
