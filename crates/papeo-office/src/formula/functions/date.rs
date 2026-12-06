//! Funções de data e hora: DATE, DATEDIF, DATEVALUE, DAY, DAYS, DAYS360,
//! EDATE, EOMONTH, HOUR, ISOWEEKNUM, MINUTE, MONTH, NETWORKDAYS(.INTL), NOW,
//! SECOND, TIME, TIMEVALUE, TODAY, WEEKDAY, WEEKNUM, WORKDAY(.INTL), YEAR,
//! YEARFRAC.
//!
//! Números de série como no Excel: sistema 1900 (com o dia fictício
//! 29/02/1900 = série 60 e série 0 = "00/01/1900") ou 1904.

use std::ops::ControlFlow;

use crate::formula::ast::Expr;
use crate::formula::eval::{parse_number, to_number, Eval};
use crate::formula::locale::Locale;
use crate::formula::value::{ErrorKind, Value};

/// Falha de uma função: erro do Excel ou "não sei calcular" (R14).
pub(super) enum Fail {
    K(ErrorKind),
    Unsup,
}

impl From<ErrorKind> for Fail {
    fn from(k: ErrorKind) -> Fail {
        Fail::K(k)
    }
}

pub(super) type R<T> = Result<T, Fail>;

const NUM: Fail = Fail::K(ErrorKind::Num);
const VALUE: Fail = Fail::K(ErrorKind::Value);

/// Dias entre 1970-01-01 e a época de cada sistema (1899-12-30 e 1904-01-01).
const OFFSET_1900: i64 = 25_569;
const OFFSET_1904: i64 = 24_107;
/// 31/12/9999 em cada sistema.
const MAX_1900: i64 = 2_958_465;
const MAX_1904: i64 = 2_957_003;

pub(super) fn call(ev: &mut Eval, name: &str, args: &[Expr]) -> Option<Value> {
    let r = match name {
        "DATE" => date(ev, args),
        "DATEDIF" => datedif(ev, args),
        "DATEVALUE" => datevalue(ev, args),
        "DAY" => component(ev, args, 2),
        "MONTH" => component(ev, args, 1),
        "YEAR" => component(ev, args, 0),
        "DAYS" => days(ev, args),
        "DAYS360" => days360_fn(ev, args),
        "EDATE" => edate(ev, args, false),
        "EOMONTH" => edate(ev, args, true),
        "HOUR" => time_part(ev, args, 0),
        "MINUTE" => time_part(ev, args, 1),
        "SECOND" => time_part(ev, args, 2),
        "ISOWEEKNUM" => isoweeknum(ev, args),
        "NETWORKDAYS" => networkdays(ev, args, false),
        "NETWORKDAYS.INTL" => networkdays(ev, args, true),
        "NOW" => now(ev, args, false),
        "TODAY" => now(ev, args, true),
        "TIME" => time(ev, args),
        "TIMEVALUE" => timevalue(ev, args),
        "WEEKDAY" => weekday(ev, args),
        "WEEKNUM" => weeknum(ev, args),
        "WORKDAY" => workday(ev, args, false),
        "WORKDAY.INTL" => workday(ev, args, true),
        "YEARFRAC" => yearfrac(ev, args),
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

// ---- Calendário ----

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn dim(y: i64, m: i64) -> i64 {
    match m {
        2 => 28 + i64::from(is_leap(y)),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Dias desde 1970-01-01 (calendário gregoriano proléptico).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn max_serial(date1904: bool) -> i64 {
    if date1904 {
        MAX_1904
    } else {
        MAX_1900
    }
}

/// Dia (parte inteira da série) → ano, mês, dia. Sistema 1900: série 0 é
/// 00/01/1900 e série 60 é o 29/02/1900 inexistente. Negativa ou depois de
/// 31/12/9999: `None`.
pub(crate) fn serial_to_ymd(serial: f64, date1904: bool) -> Option<(i32, u32, u32)> {
    if !serial.is_finite() {
        return None;
    }
    let s = serial.floor();
    if s < 0.0 || s > max_serial(date1904) as f64 {
        return None;
    }
    let s = s as i64;
    let (y, m, d) = if date1904 {
        civil_from_days(s - OFFSET_1904)
    } else {
        match s {
            0 => (1900, 1, 0),
            60 => (1900, 2, 29),
            1..=59 => civil_from_days(s + 1 - OFFSET_1900),
            _ => civil_from_days(s - OFFSET_1900),
        }
    };
    Some((y as i32, m as u32, d as u32))
}

/// Série a partir de dias desde 1970 (`None` fora do intervalo do sistema).
fn serial_from_days(days: i64, date1904: bool) -> Option<i64> {
    if date1904 {
        let s = days + OFFSET_1904;
        return (0..=MAX_1904).contains(&s).then_some(s);
    }
    let e = days + OFFSET_1900;
    let s = match e {
        ..=0 => return None,
        1 => 0,
        2..=60 => e - 1,
        _ => e,
    };
    (s <= MAX_1900).then_some(s)
}

/// Como o DATE: ano 0–1899 soma 1900, ano < 0 ou ≥ 10000 dá `None`; mês e
/// dia fora da faixa normalizam (DATE(2024;14;1) = 01/02/2025).
pub(crate) fn ymd_to_serial(y: i64, m: i64, d: i64, date1904: bool) -> Option<f64> {
    if !(0..10_000).contains(&y) || m.abs() > 1_000_000 || d.abs() > 100_000_000 {
        return None;
    }
    let y = if y < 1900 { y + 1900 } else { y };
    let total = y * 12 + (m - 1);
    let (yy, mm) = (total.div_euclid(12), total.rem_euclid(12) + 1);
    let first = days_from_civil(yy, mm, 1);
    if date1904 {
        return serial_from_days(first + d - 1, true).map(|s| s as f64);
    }
    // Sistema 1900: o dia 1 do mês na série e depois soma linear, que passa
    // pelo 29/02/1900 fictício (série 60) como o Excel: DATE(1900;2;29) e
    // DATE(1900;3;0) dão 60.
    let e = first + OFFSET_1900;
    let base = if e <= 60 { e - 1 } else { e };
    let s = base + d - 1;
    (0..=MAX_1900).contains(&s).then_some(s as f64)
}

/// Data válida (sem normalizar) de 1900 em diante; 29/02/1900 vale 60.
fn exact_serial(y: i64, m: i64, d: i64, date1904: bool) -> Option<f64> {
    if !(1900..=9999).contains(&y) || !(1..=12).contains(&m) || d < 1 {
        return None;
    }
    if !date1904 && (y, m, d) == (1900, 2, 29) {
        return Some(60.0);
    }
    if d > dim(y, m) {
        return None;
    }
    ymd_to_serial(y, m, d, date1904)
}

/// Série de uma data de 1900 em diante, para `EDATE`/`EOMONTH`/etc.
fn make(y: i64, m: i64, d: i64, date1904: bool) -> R<f64> {
    if !(1900..=9999).contains(&y) {
        return Err(NUM);
    }
    ymd_to_serial(y, m, d, date1904).ok_or(NUM)
}

/// Dia da semana pela série: 0 = domingo. No sistema 1900 a série 1 é
/// domingo (e a 0, sábado), como no Excel.
fn weekday0(s: i64, date1904: bool) -> i64 {
    let s1900 = if date1904 { s + 1462 } else { s };
    (s1900 - 1).rem_euclid(7)
}

/// Horas, minutos e segundos da fração do dia, arredondada ao segundo.
pub(crate) fn serial_to_hms(serial: f64) -> Option<(u32, u32, u32)> {
    if !serial.is_finite() || serial < 0.0 {
        return None;
    }
    let frac = serial - serial.floor();
    let secs = ((frac * 86_400.0).round() as u64 % 86_400) as u32;
    Some((secs / 3600, secs / 60 % 60, secs % 60))
}

/// Fração do dia de uma hora (como TIME, sem normalizar).
pub(crate) fn hms_to_fraction(h: u32, m: u32, s: u32) -> f64 {
    (u64::from(h) * 3600 + u64::from(m) * 60 + u64::from(s)) as f64 / 86_400.0
}

// ---- Texto como data ----

struct Parsed {
    date: Option<(i64, i64, i64)>,
    /// Fração do dia.
    time: Option<f64>,
}

fn all_digits(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

fn num_of(s: &str) -> i64 {
    s.parse().unwrap_or(0)
}

fn parse_date_token(tok: &str, loc: Locale) -> R<(i64, i64, i64)> {
    let iso: Vec<&str> = tok.split('-').collect();
    if iso.len() == 3
        && all_digits(iso[0], 4, 4)
        && all_digits(iso[1], 1, 2)
        && all_digits(iso[2], 1, 2)
    {
        return Ok((num_of(iso[0]), num_of(iso[1]), num_of(iso[2])));
    }
    let p: Vec<&str> = tok.split('/').collect();
    if p.len() == 3 && p.iter().all(|x| all_digits(x, 1, 4)) {
        let (m, d, ys) = match loc {
            Locale::En => (p[0], p[1], p[2]),
            Locale::PtBr => (p[1], p[0], p[2]),
        };
        let y = match ys.len() {
            1 | 2 => {
                let y = num_of(ys);
                if y < 30 {
                    2000 + y
                } else {
                    1900 + y
                }
            }
            4 => num_of(ys),
            _ => return Err(Fail::Unsup),
        };
        return Ok((y, num_of(m), num_of(d)));
    }
    Err(Fail::Unsup)
}

fn parse_time_token(tok: &str, meridian: Option<bool>) -> R<f64> {
    let p: Vec<&str> = tok.split(':').collect();
    if !(2..=3).contains(&p.len()) || !p.iter().all(|x| all_digits(x, 1, 2)) {
        return Err(Fail::Unsup);
    }
    let (mut h, m, s) = (
        num_of(p[0]),
        num_of(p[1]),
        p.get(2).map_or(0, |x| num_of(x)),
    );
    match meridian {
        Some(pm) => {
            if !(1..=12).contains(&h) {
                return Err(VALUE);
            }
            h = h % 12 + if pm { 12 } else { 0 };
        }
        None if h >= 24 => return Err(Fail::Unsup),
        None => {}
    }
    if m >= 60 || s >= 60 {
        return Err(VALUE);
    }
    Ok(hms_to_fraction(h as u32, m as u32, s as u32))
}

/// Texto de data e/ou hora nos formatos aceitos (ISO, `d/m/a` ou `m/d/a`
/// conforme o idioma, `hh:mm[:ss]` com AM/PM opcional). Outros formatos:
/// não suportado; sem algarismos: `#VALUE!`.
fn parse_text(s: &str, loc: Locale) -> R<Parsed> {
    let t = s.trim();
    if !t.bytes().any(|b| b.is_ascii_digit()) {
        return Err(VALUE);
    }
    let tokens: Vec<&str> = match t.split_once(['T', 't']).filter(|(a, _)| a.contains('-')) {
        Some((a, b)) => vec![a, b],
        None => t.split_whitespace().collect(),
    };
    let mut date_tok: Option<String> = None;
    let mut time_tok: Option<String> = None;
    let mut meridian: Option<bool> = None;
    for tok in tokens {
        let up = tok.to_ascii_uppercase();
        let (body, m) = if let Some(b) = up.strip_suffix("AM") {
            (b.to_string(), Some(false))
        } else if let Some(b) = up.strip_suffix("PM") {
            (b.to_string(), Some(true))
        } else {
            (up, None)
        };
        if m.is_some() {
            if meridian.is_some() {
                return Err(Fail::Unsup);
            }
            meridian = m;
            if body.is_empty() {
                continue;
            }
        }
        if body.contains(':') && time_tok.is_none() {
            time_tok = Some(body);
        } else if (body.contains('/') || body.contains('-'))
            && date_tok.is_none()
            && !body.contains(':')
        {
            date_tok = Some(body);
        } else {
            return Err(Fail::Unsup);
        }
    }
    if meridian.is_some() && time_tok.is_none() {
        return Err(Fail::Unsup);
    }
    let date = match date_tok {
        Some(d) => Some(parse_date_token(&d, loc)?),
        None => None,
    };
    let time = match time_tok {
        Some(x) => Some(parse_time_token(&x, meridian)?),
        None => None,
    };
    Ok(Parsed { date, time })
}

/// Série de um texto (número como texto ou data/hora).
fn text_to_serial(s: &str, loc: Locale, date1904: bool) -> R<f64> {
    if let Some(n) = parse_number(s, loc) {
        return Ok(n);
    }
    let p = parse_text(s, loc)?;
    let day = match p.date {
        Some((y, m, d)) => exact_serial(y, m, d, date1904).ok_or(VALUE)?,
        None => 0.0,
    };
    Ok(day + p.time.unwrap_or(0.0))
}

/// Argumento de data: número, ou texto convertido como o Excel faz.
fn date_arg(ev: &mut Eval, e: &Expr) -> R<f64> {
    let v = ev.scalar(e);
    let loc = ev.locale();
    match &v {
        Value::Text(s) => text_to_serial(s, loc, ev.ctx.date1904()),
        v => Ok(to_number(v, loc)?),
    }
}

/// Dia (parte inteira) de um argumento de data, dentro do intervalo do
/// sistema; fora dele, `#NUM!`.
fn day_arg(ev: &mut Eval, e: &Expr) -> R<i64> {
    let s = date_arg(ev, e)?.floor();
    if s < 0.0 || s > max_serial(ev.ctx.date1904()) as f64 {
        return Err(NUM);
    }
    Ok(s as i64)
}

fn ymd(s: i64, date1904: bool) -> R<(i64, i64, i64)> {
    serial_to_ymd(s as f64, date1904)
        .map(|(y, m, d)| (i64::from(y), i64::from(m), i64::from(d)))
        .ok_or(NUM)
}

fn num(x: f64) -> R<Value> {
    Ok(Value::num(x))
}

// ---- Funções ----

fn date(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 3, 3)?;
    let y = ev.int(&args[0])?;
    let m = ev.int(&args[1])?;
    let d = ev.int(&args[2])?;
    let s = ymd_to_serial(y as i64, m as i64, d as i64, ev.ctx.date1904()).ok_or(NUM)?;
    num(s)
}

/// YEAR (0), MONTH (1), DAY (2).
fn component(ev: &mut Eval, args: &[Expr], which: u8) -> R<Value> {
    arity(args, 1, 1)?;
    let s = day_arg(ev, &args[0])?;
    let (y, m, d) = ymd(s, ev.ctx.date1904())?;
    num([y, m, d][which as usize] as f64)
}

fn time_part(ev: &mut Eval, args: &[Expr], which: usize) -> R<Value> {
    arity(args, 1, 1)?;
    let s = date_arg(ev, &args[0])?;
    let (h, m, sec) = serial_to_hms(s).ok_or(NUM)?;
    num([h, m, sec][which] as f64)
}

fn now(ev: &mut Eval, args: &[Expr], today: bool) -> R<Value> {
    arity(args, 0, 0)?;
    let n = ev.ctx.now();
    num(if today { n.floor() } else { n })
}

fn time(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 3, 3)?;
    let h = ev.int(&args[0])?;
    let m = ev.int(&args[1])?;
    let s = ev.int(&args[2])?;
    if [h, m, s].iter().any(|x| !(0.0..=32_767.0).contains(x)) {
        return Err(NUM);
    }
    let total = (h * 3600.0 + m * 60.0 + s) % 86_400.0;
    num(total / 86_400.0)
}

/// Texto de DATEVALUE/TIMEVALUE: número ou outro tipo dá `#VALUE!`.
fn text_arg(ev: &mut Eval, e: &Expr) -> R<Parsed> {
    let v = ev.scalar(e);
    match &v {
        Value::Text(s) => {
            let loc = ev.locale();
            if parse_number(s, loc).is_some() {
                return Err(VALUE);
            }
            parse_text(s, loc)
        }
        Value::Error(k) => Err(Fail::K(*k)),
        _ => Err(VALUE),
    }
}

fn datevalue(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 1, 1)?;
    let p = text_arg(ev, &args[0])?;
    let (y, m, d) = p.date.ok_or(VALUE)?;
    num(exact_serial(y, m, d, ev.ctx.date1904()).ok_or(VALUE)?)
}

fn timevalue(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 1, 1)?;
    let p = text_arg(ev, &args[0])?;
    if let Some((y, m, d)) = p.date {
        exact_serial(y, m, d, ev.ctx.date1904()).ok_or(VALUE)?;
    }
    num(p.time.unwrap_or(0.0))
}

fn days(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 2, 2)?;
    let end = day_arg(ev, &args[0])?;
    let start = day_arg(ev, &args[1])?;
    num((end - start) as f64)
}

/// Dias entre duas datas em ano de 360 dias (método europeu ou US/NASD).
fn days360(a: (i64, i64, i64), b: (i64, i64, i64), euro: bool) -> i64 {
    let ((y1, m1, mut d1), (y2, m2, mut d2)) = (a, b);
    if euro {
        d1 = d1.min(30);
        d2 = d2.min(30);
    } else {
        let last_feb = |y: i64, m: i64, d: i64| m == 2 && d == dim(y, 2);
        if last_feb(y1, m1, d1) && last_feb(y2, m2, d2) {
            d2 = 30;
        }
        if last_feb(y1, m1, d1) {
            d1 = 30;
        }
        if d2 == 31 && d1 >= 30 {
            d2 = 30;
        }
        if d1 == 31 {
            d1 = 30;
        }
    }
    (y2 - y1) * 360 + (m2 - m1) * 30 + (d2 - d1)
}

fn days360_fn(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 2, 3)?;
    let s = day_arg(ev, &args[0])?;
    let e = day_arg(ev, &args[1])?;
    let euro = match Eval::opt(args, 2) {
        Some(x) => ev.boolean(x)?,
        None => false,
    };
    let d1904 = ev.ctx.date1904();
    // O dia fictício de 1900 não é reproduzido.
    if !d1904 && (s < 61 || e < 61) {
        return Err(Fail::Unsup);
    }
    num(days360(ymd(s, d1904)?, ymd(e, d1904)?, euro) as f64)
}

/// EDATE (`end` falso) e EOMONTH.
fn edate(ev: &mut Eval, args: &[Expr], end: bool) -> R<Value> {
    arity(args, 2, 2)?;
    let s = day_arg(ev, &args[0])?;
    let months = ev.int(&args[1])?;
    if months.abs() > 1_000_000.0 {
        return Err(NUM);
    }
    let d1904 = ev.ctx.date1904();
    if !d1904 && s < 61 {
        return Err(Fail::Unsup);
    }
    let (y, m, d) = ymd(s, d1904)?;
    let total = y * 12 + (m - 1) + months as i64;
    let (ny, nm) = (total.div_euclid(12), total.rem_euclid(12) + 1);
    if !d1904 && ny == 1900 && nm <= 2 {
        return Err(Fail::Unsup);
    }
    let day = if end { dim(ny, nm) } else { d.min(dim(ny, nm)) };
    num(make(ny, nm, day, d1904)?)
}

fn datedif(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 3, 3)?;
    let a = day_arg(ev, &args[0])?;
    let b = day_arg(ev, &args[1])?;
    let unit = ev.text(&args[2])?.to_uppercase();
    if a > b {
        return Err(NUM);
    }
    if !matches!(unit.as_str(), "Y" | "M" | "D" | "MD" | "YM" | "YD") {
        return Err(NUM);
    }
    let d1904 = ev.ctx.date1904();
    if !d1904 && a < 61 {
        return Err(Fail::Unsup);
    }
    let (y1, m1, d1) = ymd(a, d1904)?;
    let (y2, m2, d2) = ymd(b, d1904)?;
    let months = (y2 - y1) * 12 + (m2 - m1) - i64::from(d2 < d1);
    let r = match unit.as_str() {
        "Y" => months / 12,
        "M" => months,
        "D" => b - a,
        "YM" => months % 12,
        "YD" => {
            if m1 == 2 && d1 == 29 {
                return Err(Fail::Unsup);
            }
            let mut s = make(y2, m1, d1, d1904)? as i64;
            if s > b {
                s = make(y2 - 1, m1, d1, d1904)? as i64;
            }
            b - s
        }
        // "MD": o resultado do Excel é conhecidamente irregular.
        _ => return Err(Fail::Unsup),
    };
    num(r as f64)
}

fn yearfrac(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 2, 3)?;
    let mut s = day_arg(ev, &args[0])?;
    let mut e = day_arg(ev, &args[1])?;
    let basis = match Eval::opt(args, 2) {
        Some(x) => ev.int(x)?,
        None => 0.0,
    };
    if !(0.0..=4.0).contains(&basis) {
        return Err(NUM);
    }
    if s > e {
        std::mem::swap(&mut s, &mut e);
    }
    if s == e {
        return num(0.0);
    }
    let d1904 = ev.ctx.date1904();
    let basis = basis as u8;
    match basis {
        2 => return num((e - s) as f64 / 360.0),
        3 => return num((e - s) as f64 / 365.0),
        _ => {}
    }
    // O dia fictício de 1900 não é reproduzido.
    if !d1904 && s < 61 {
        return Err(Fail::Unsup);
    }
    let (a, b) = (ymd(s, d1904)?, ymd(e, d1904)?);
    match basis {
        0 | 4 => num(days360(a, b, basis == 4) as f64 / 360.0),
        _ => {
            let ((y1, m1, d1), (y2, m2, d2)) = (a, b);
            if !d1904 && y1 == 1900 {
                return Err(Fail::Unsup);
            }
            let denom = if y1 == y2 || (y1 + 1 == y2 && (m1 > m2 || (m1 == m2 && d1 >= d2))) {
                let leap = (y1 == y2 && is_leap(y1))
                    || (y1 != y2
                        && ((is_leap(y1) && m1 < 3) || (is_leap(y2) && m2 * 100 + d2 >= 229)));
                if leap {
                    366.0
                } else {
                    365.0
                }
            } else {
                let total: i64 = (y1..=y2).map(|y| 365 + i64::from(is_leap(y))).sum();
                total as f64 / (y2 - y1 + 1) as f64
            };
            num((e - s) as f64 / denom)
        }
    }
}

fn weekday(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 1, 2)?;
    let s = day_arg(ev, &args[0])?;
    let typ = match Eval::opt(args, 1) {
        Some(x) => ev.int(x)?,
        None => 1.0,
    };
    let (start, base) = match typ as i64 {
        1 | 17 => (0, 1),
        2 | 11 => (1, 1),
        3 => (1, 0),
        t @ 12..=16 => (t - 10, 1),
        _ => return Err(NUM),
    };
    let dow = weekday0(s, ev.ctx.date1904());
    num(((dow - start).rem_euclid(7) + base) as f64)
}

/// Semana ISO: a quinta-feira da semana define o ano.
fn iso_week(s: i64, d1904: bool) -> R<i64> {
    let monday_based = (weekday0(s, d1904) + 6) % 7;
    let thursday = s - monday_based + 3;
    if !d1904 && (s < 61 || thursday < 61) {
        return Err(Fail::Unsup);
    }
    let (ty, _, _) = ymd(thursday, d1904)?;
    let jan1 = make(ty, 1, 1, d1904)? as i64;
    Ok((thursday - jan1) / 7 + 1)
}

fn weeknum(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 1, 2)?;
    let s = day_arg(ev, &args[0])?;
    let typ = match Eval::opt(args, 1) {
        Some(x) => ev.int(x)?,
        None => 1.0,
    };
    let d1904 = ev.ctx.date1904();
    let start = match typ as i64 {
        21 => return num(iso_week(s, d1904)? as f64),
        1 | 17 => 0,
        2 | 11 => 1,
        t @ 12..=16 => t - 10,
        _ => return Err(NUM),
    };
    let (y, _, _) = ymd(s, d1904)?;
    let jan1 = make(y, 1, 1, d1904)? as i64;
    let r = (weekday0(jan1, d1904) - start).rem_euclid(7);
    num(((s - jan1 + r).div_euclid(7) + 1) as f64)
}

fn isoweeknum(ev: &mut Eval, args: &[Expr]) -> R<Value> {
    arity(args, 1, 1)?;
    let s = day_arg(ev, &args[0])?;
    num(iso_week(s, ev.ctx.date1904())? as f64)
}

// ---- Dias úteis ----

/// Fim de semana: `true` nos dias (0 = domingo) que não são úteis.
fn weekend_mask(v: &Value, loc: Locale) -> R<[bool; 7]> {
    let mut mask = [false; 7];
    if let Value::Text(s) = v {
        if s.len() == 7 && s.bytes().all(|b| b == b'0' || b == b'1') {
            for (i, b) in s.bytes().enumerate() {
                mask[(i + 1) % 7] = b == b'1';
            }
            return if mask.iter().all(|x| *x) {
                Err(VALUE)
            } else {
                Ok(mask)
            };
        }
    }
    let code = to_number(v, loc)?.trunc() as i64;
    match code {
        1..=7 => {
            let first = ((code + 5) % 7) as usize;
            mask[first] = true;
            mask[(first + 1) % 7] = true;
        }
        11..=17 => mask[(code - 11) as usize] = true,
        _ => return Err(NUM),
    }
    Ok(mask)
}

/// Feriados (faixa, matriz ou valor), ordenados e sem repetição.
fn holidays(ev: &mut Eval, e: Option<&Expr>) -> R<Vec<i64>> {
    let Some(e) = e else { return Ok(Vec::new()) };
    let arg = ev.arg(e);
    let (loc, d1904) = (ev.locale(), ev.ctx.date1904());
    let mut out = Vec::new();
    let mut fail = None;
    ev.each(&arg, &mut |v, _| {
        let r = match v {
            Value::Empty => return ControlFlow::Continue(()),
            Value::Number(n) => Ok(*n),
            Value::Text(s) => text_to_serial(s, loc, d1904),
            Value::Error(k) => Err(Fail::K(*k)),
            _ => Err(VALUE),
        };
        match r {
            Ok(n) => {
                out.push(n.floor() as i64);
                ControlFlow::Continue(())
            }
            Err(f) => {
                fail = Some(f);
                ControlFlow::Break(())
            }
        }
    });
    if let Some(f) = fail {
        return Err(f);
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// Fim de semana e feriados de NETWORKDAYS/WORKDAY. Nas versões `.INTL` o
/// fim de semana é o 3º argumento e os feriados o 4º.
fn weekend_and_holidays(ev: &mut Eval, args: &[Expr], intl: bool) -> R<([bool; 7], Vec<i64>)> {
    let mut mask = [true, false, false, false, false, false, true];
    if !intl {
        return Ok((mask, holidays(ev, Eval::opt(args, 2))?));
    }
    if let Some(e) = Eval::opt(args, 2) {
        let v = ev.scalar(e);
        mask = weekend_mask(&v, ev.locale())?;
    }
    Ok((mask, holidays(ev, Eval::opt(args, 3))?))
}

fn networkdays(ev: &mut Eval, args: &[Expr], intl: bool) -> R<Value> {
    arity(args, 2, if intl { 4 } else { 3 })?;
    let a = day_arg(ev, &args[0])?;
    let b = day_arg(ev, &args[1])?;
    let (mask, hol) = weekend_and_holidays(ev, args, intl)?;
    let d1904 = ev.ctx.date1904();
    let (lo, hi, sign) = if a <= b { (a, b, 1) } else { (b, a, -1) };
    let per_week = mask.iter().filter(|w| !**w).count() as i64;
    let n = hi - lo + 1;
    let (full, rem) = (n / 7, n % 7);
    let mut count = full * per_week;
    for i in 0..rem {
        if !mask[weekday0(lo + full * 7 + i, d1904) as usize] {
            count += 1;
        }
    }
    for &h in &hol {
        if (lo..=hi).contains(&h) && !mask[weekday0(h, d1904) as usize] {
            count -= 1;
        }
    }
    num((sign * count) as f64)
}

fn workday(ev: &mut Eval, args: &[Expr], intl: bool) -> R<Value> {
    arity(args, 2, if intl { 4 } else { 3 })?;
    let start = day_arg(ev, &args[0])?;
    let n = ev.int(&args[1])?;
    let (mask, hol) = weekend_and_holidays(ev, args, intl)?;
    if n.abs() > 3_000_000.0 {
        return Err(NUM);
    }
    let d1904 = ev.ctx.date1904();
    let max = max_serial(d1904);
    let step = if n < 0.0 { -1 } else { 1 };
    let mut left = n.abs() as i64;
    let mut s = start;
    while left > 0 {
        s += step;
        if s < 0 || s > max {
            return Err(NUM);
        }
        if !mask[weekday0(s, d1904) as usize] && hol.binary_search(&s).is_err() {
            left -= 1;
        }
    }
    num(s as f64)
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;
    use crate::formula::locale::Locale;

    fn e(f: &str) -> Value {
        eval(&ctx(&[]), f)
    }

    #[test]
    fn date_basics() {
        assert_eq!(e("DATE(2024,3,15)"), n(45366.0));
        assert_eq!(e("DATE(2024,14,1)"), n(45689.0));
        assert_eq!(e("DATE(2024,1,0)"), n(45291.0));
        assert_eq!(e("DATE(1900,1,1)"), n(1.0));
        assert_eq!(e("DATE(1900,3,1)"), n(61.0));
        assert_eq!(e("DATE(1900,1,0)"), n(0.0));
        // 29/02/1900 fictício do Excel (série 60), por qualquer caminho.
        assert_eq!(e("DATE(1900,2,29)"), n(60.0));
        assert_eq!(e("DATE(1900,3,0)"), n(60.0));
        assert_eq!(e("DATE(1900,1,60)"), n(60.0));
        assert_eq!(e("DATE(1900,2,28)"), n(59.0));
        assert_eq!(e("DATE(1900,3,-1)"), n(59.0));
        assert_eq!(e("DATE(1900,2,30)"), n(61.0));
        assert_eq!(e("DATE(1900,1,1)"), n(1.0));
        assert_eq!(e("DATE(9999,12,31)"), n(2958465.0));
        assert_eq!(e("DATE(0,1,1)"), n(1.0));
        assert_eq!(e("DATE(99,1,1)"), n(36161.0));
        assert_eq!(e("DATE(10000,1,1)"), err(ErrorKind::Num));
        assert_eq!(e("DATE(-1,1,1)"), err(ErrorKind::Num));
        assert_eq!(e("DATE(9999,12,32)"), err(ErrorKind::Num));
        assert_eq!(e("DATE(2024.9,3.9,15.9)"), n(45366.0));
        assert_eq!(e("DATE(\"x\",1,1)"), err(ErrorKind::Value));
        assert_eq!(e("DATE(2024,1)"), err(ErrorKind::Value));
    }

    #[test]
    fn serial_helpers() {
        assert_eq!(serial_to_ymd(45366.9, false), Some((2024, 3, 15)));
        assert_eq!(serial_to_ymd(0.0, false), Some((1900, 1, 0)));
        assert_eq!(serial_to_ymd(1.0, false), Some((1900, 1, 1)));
        assert_eq!(serial_to_ymd(59.0, false), Some((1900, 2, 28)));
        assert_eq!(serial_to_ymd(60.0, false), Some((1900, 2, 29)));
        assert_eq!(serial_to_ymd(61.0, false), Some((1900, 3, 1)));
        assert_eq!(serial_to_ymd(-1.0, false), None);
        assert_eq!(serial_to_ymd(2958465.0, false), Some((9999, 12, 31)));
        assert_eq!(serial_to_ymd(2958466.0, false), None);
        assert_eq!(serial_to_ymd(0.0, true), Some((1904, 1, 1)));
        assert_eq!(serial_to_ymd(2957003.0, true), Some((9999, 12, 31)));
        assert_eq!(ymd_to_serial(2024, 3, 15, false), Some(45366.0));
        assert_eq!(ymd_to_serial(1904, 1, 1, true), Some(0.0));
        assert_eq!(ymd_to_serial(1900, 1, 1, true), None);
        assert_eq!(serial_to_hms(0.4375), Some((10, 30, 0)));
        assert_eq!(hms_to_fraction(10, 30, 0), 0.4375);
    }

    #[test]
    fn year_month_day() {
        assert_eq!(e("YEAR(45366)"), n(2024.0));
        assert_eq!(e("MONTH(45366.9)"), n(3.0));
        assert_eq!(e("DAY(45366)"), n(15.0));
        assert_eq!(e("DAY(60)"), n(29.0));
        assert_eq!(e("MONTH(60)"), n(2.0));
        assert_eq!(e("YEAR(0)"), n(1900.0));
        assert_eq!(e("DAY(0)"), n(0.0));
        assert_eq!(e("YEAR(-1)"), err(ErrorKind::Num));
        assert_eq!(e("YEAR(\"2024-03-15\")"), n(2024.0));
        assert_eq!(e("YEAR(\"45366\")"), n(2024.0));
        assert_eq!(e("YEAR(\"abc\")"), err(ErrorKind::Value));
        assert_eq!(e("YEAR(#N/A)"), err(ErrorKind::NA));
        assert_eq!(e("YEAR(TRUE)"), n(1900.0));
    }

    #[test]
    fn year_1904() {
        let mut c = ctx(&[]);
        c.date1904 = true;
        assert_eq!(eval(&c, "DATE(1904,1,1)"), n(0.0));
        assert_eq!(eval(&c, "YEAR(0)"), n(1904.0));
        assert_eq!(eval(&c, "WEEKDAY(0)"), n(6.0));
        assert_eq!(eval(&c, "DATE(2024,3,15)"), n(45366.0 - 1462.0));
        assert_eq!(eval(&c, "DATE(1900,1,1)"), err(ErrorKind::Num));
        assert_eq!(eval(&c, "DATEVALUE(\"2024-03-15\")"), n(45366.0 - 1462.0));
    }

    #[test]
    fn weekday_types() {
        assert_eq!(e("WEEKDAY(45366)"), n(6.0));
        assert_eq!(e("WEEKDAY(45366,2)"), n(5.0));
        assert_eq!(e("WEEKDAY(45366,3)"), n(4.0));
        assert_eq!(e("WEEKDAY(45366,11)"), n(5.0));
        assert_eq!(e("WEEKDAY(45366,16)"), n(7.0));
        assert_eq!(e("WEEKDAY(45366,17)"), n(6.0));
        assert_eq!(e("WEEKDAY(0)"), n(7.0));
        assert_eq!(e("WEEKDAY(1)"), n(1.0));
        assert_eq!(e("WEEKDAY(61)"), n(5.0));
        assert_eq!(e("WEEKDAY(45366,4)"), err(ErrorKind::Num));
        assert_eq!(e("WEEKDAY(-1)"), err(ErrorKind::Num));
    }

    #[test]
    fn weeknum_and_iso() {
        assert_eq!(e("WEEKNUM(45366)"), n(11.0));
        assert_eq!(e("WEEKNUM(45366,2)"), n(11.0));
        assert_eq!(e("WEEKNUM(45366,21)"), n(11.0));
        assert_eq!(e("ISOWEEKNUM(45366)"), n(11.0));
        assert_eq!(e("ISOWEEKNUM(DATE(2021,1,1))"), n(53.0));
        assert_eq!(e("ISOWEEKNUM(DATE(2024,12,31))"), n(1.0));
        assert_eq!(e("WEEKNUM(DATE(2024,1,1))"), n(1.0));
        assert_eq!(e("WEEKNUM(DATE(2024,1,7))"), n(2.0));
        assert_eq!(e("WEEKNUM(DATE(2024,1,7),2)"), n(1.0));
        assert_eq!(e("WEEKNUM(0)"), n(0.0));
        assert_eq!(e("WEEKNUM(45366,5)"), err(ErrorKind::Num));
    }

    #[test]
    fn time_functions() {
        assert_eq!(e("TIME(10,30,0)"), n(0.4375));
        assert_eq!(e("TIME(25,0,0)"), n(1.0 / 24.0));
        assert_eq!(e("TIME(24,0,0)"), n(0.0));
        assert_eq!(e("TIME(-1,0,0)"), err(ErrorKind::Num));
        assert_eq!(e("HOUR(45366.4375)"), n(10.0));
        assert_eq!(e("MINUTE(45366.4375)"), n(30.0));
        assert_eq!(e("SECOND(TIME(1,2,3))"), n(3.0));
        assert_eq!(e("HOUR(0.999999)"), n(0.0));
        assert_eq!(e("HOUR(-1)"), err(ErrorKind::Num));
        assert_eq!(e("HOUR(\"10:30\")"), n(10.0));
        assert_eq!(e("NOW()"), n(45366.4375));
        assert_eq!(e("TODAY()"), n(45366.0));
    }

    #[test]
    fn text_dates() {
        assert_eq!(e("DATEVALUE(\"2024-03-15\")"), n(45366.0));
        assert_eq!(e("DATEVALUE(\"3/15/2024\")"), n(45366.0));
        assert_eq!(e("DATEVALUE(\"2024-03-15 10:30\")"), n(45366.0));
        assert_eq!(e("DATEVALUE(\"2024-02-30\")"), err(ErrorKind::Value));
        assert_eq!(e("DATEVALUE(\"hello\")"), err(ErrorKind::Value));
        assert_eq!(e("DATEVALUE(45366)"), err(ErrorKind::Value));
        assert_eq!(e("DATEVALUE(\"10:30\")"), err(ErrorKind::Value));
        assert_eq!(e("DATEVALUE(\"3/15/24\")"), n(45366.0));
        assert_eq!(e("DATEVALUE(\"2/29/1900\")"), n(60.0));
        assert_eq!(e("TIMEVALUE(\"10:30\")"), n(0.4375));
        assert_eq!(e("TIMEVALUE(\"10:30:00 PM\")"), n(22.5 / 24.0));
        assert_eq!(e("TIMEVALUE(\"12:00 AM\")"), n(0.0));
        assert_eq!(e("TIMEVALUE(\"2024-03-15 06:00\")"), n(0.25));
        assert_eq!(e("TIMEVALUE(\"10:75\")"), err(ErrorKind::Value));
        assert_eq!(e("DATEVALUE(\"2024-03-15T10:30:00\")"), n(45366.0));
        assert_eq!(try_eval(&ctx(&[]), "DATEVALUE(\"15 March 2024\")"), None);
        let mut c = ctx(&[]);
        c.loc = Locale::PtBr;
        assert_eq!(eval(&c, "DATA.VALOR(\"15/03/2024\")"), n(45366.0));
        assert_eq!(eval(&c, "ANO(\"15/03/2024\")"), n(2024.0));
    }

    #[test]
    fn days_and_days360() {
        assert_eq!(e("DAYS(DATE(2024,3,15),DATE(2024,1,1))"), n(74.0));
        assert_eq!(e("DAYS(DATE(2024,1,1),DATE(2024,3,15))"), n(-74.0));
        assert_eq!(e("DAYS360(DATE(2024,1,31),DATE(2024,3,31))"), n(60.0));
        assert_eq!(e("DAYS360(DATE(2024,1,29),DATE(2024,3,31))"), n(62.0));
        assert_eq!(e("DAYS360(DATE(2024,1,29),DATE(2024,3,31),TRUE)"), n(61.0));
        assert_eq!(e("DAYS360(DATE(2024,1,1),DATE(2024,12,31))"), n(360.0));
        assert_eq!(e("DAYS360(DATE(2024,3,1),DATE(2024,1,1))"), n(-60.0));
        assert_eq!(try_eval(&ctx(&[]), "DAYS360(1,100)"), None);
    }

    #[test]
    fn edate_eomonth() {
        assert_eq!(e("EDATE(DATE(2024,1,31),1)"), n(45351.0));
        assert_eq!(e("EDATE(DATE(2024,3,15),12)"), n(45731.0));
        assert_eq!(e("EDATE(DATE(2024,3,15),-3.9)"), n(45275.0));
        assert_eq!(e("EOMONTH(DATE(2024,1,15),1)"), n(45351.0));
        assert_eq!(e("EOMONTH(DATE(2024,1,15),-1)"), n(45291.0));
        assert_eq!(e("EOMONTH(DATE(2024,1,15),0)"), n(45322.0));
        assert_eq!(e("EDATE(DATE(9999,12,31),1)"), err(ErrorKind::Num));
        assert_eq!(e("EDATE(DATE(1900,3,31),-3)"), err(ErrorKind::Num));
    }

    #[test]
    fn datedif_units() {
        let a = "DATE(2020,1,15),DATE(2024,3,10)";
        assert_eq!(e(&format!("DATEDIF({a},\"Y\")")), n(4.0));
        assert_eq!(e(&format!("DATEDIF({a},\"M\")")), n(49.0));
        assert_eq!(e(&format!("DATEDIF({a},\"YM\")")), n(1.0));
        assert_eq!(e(&format!("DATEDIF({a},\"YD\")")), n(55.0));
        assert_eq!(e(&format!("DATEDIF({a},\"d\")")), n(1516.0));
        assert_eq!(try_eval(&ctx(&[]), &format!("DATEDIF({a},\"MD\")")), None);
        assert_eq!(e(&format!("DATEDIF({a},\"X\")")), err(ErrorKind::Num));
        assert_eq!(
            e("DATEDIF(DATE(2024,3,10),DATE(2020,1,15),\"Y\")"),
            err(ErrorKind::Num)
        );
        assert_eq!(e("DATEDIF(DATE(2024,1,31),DATE(2024,2,29),\"M\")"), n(0.0));
    }

    #[test]
    fn yearfrac_bases() {
        let a = "DATE(2024,1,1),DATE(2024,7,1)";
        assert_eq!(e(&format!("YEARFRAC({a})")), n(0.5));
        assert_eq!(e(&format!("YEARFRAC({a},0)")), n(0.5));
        assert_eq!(e(&format!("YEARFRAC({a},4)")), n(0.5));
        assert_eq!(e(&format!("YEARFRAC({a},2)")), n(182.0 / 360.0));
        assert_eq!(e(&format!("YEARFRAC({a},3)")), n(182.0 / 365.0));
        assert_eq!(e(&format!("YEARFRAC({a},1)")), n(182.0 / 366.0));
        assert_eq!(e("YEARFRAC(DATE(2024,7,1),DATE(2024,1,1))"), n(0.5));
        assert_eq!(e("YEARFRAC(DATE(2024,1,1),DATE(2024,1,1),1)"), n(0.0));
        assert_eq!(
            e("YEARFRAC(DATE(2023,1,1),DATE(2023,7,1),1)"),
            n(181.0 / 365.0)
        );
        assert_eq!(e(&format!("YEARFRAC({a},5)")), err(ErrorKind::Num));
    }

    #[test]
    fn networkdays_and_workday() {
        let m = "DATE(2024,3,1),DATE(2024,3,31)";
        assert_eq!(e(&format!("NETWORKDAYS({m})")), n(21.0));
        assert_eq!(e("NETWORKDAYS(DATE(2024,3,31),DATE(2024,3,1))"), n(-21.0));
        assert_eq!(e(&format!("NETWORKDAYS({m},DATE(2024,3,15))")), n(20.0));
        assert_eq!(
            e(&format!("NETWORKDAYS({m},{{45366;45366;45367}})")),
            n(20.0)
        );
        assert_eq!(e(&format!("NETWORKDAYS.INTL({m},11)")), n(26.0));
        assert_eq!(e(&format!("NETWORKDAYS.INTL({m},\"0000011\")")), n(21.0));
        assert_eq!(
            e(&format!("NETWORKDAYS.INTL({m},1,DATE(2024,3,15))")),
            n(20.0)
        );
        assert_eq!(
            e(&format!("NETWORKDAYS.INTL({m},\"1111111\")")),
            err(ErrorKind::Value)
        );
        assert_eq!(e(&format!("NETWORKDAYS.INTL({m},8)")), err(ErrorKind::Num));
        assert_eq!(e("WORKDAY(45366,5)"), n(45373.0));
        assert_eq!(e("WORKDAY(45366,1)"), n(45369.0));
        assert_eq!(e("WORKDAY(45366,-1)"), n(45365.0));
        assert_eq!(e("WORKDAY(45366,0)"), n(45366.0));
        assert_eq!(e("WORKDAY(45366,1,45369)"), n(45370.0));
        assert_eq!(e("WORKDAY.INTL(45366,1,\"0000001\")"), n(45367.0));
        assert_eq!(e("WORKDAY.INTL(45366,1,11)"), n(45367.0));
        assert_eq!(e("WORKDAY.INTL(45366,1,7)"), n(45368.0));
    }

    #[test]
    fn holidays_from_range() {
        let c = ctx(&[
            ("A1", n(45366.0)),
            ("A2", t("text")),
            ("A3", err(ErrorKind::NA)),
        ]);
        assert_eq!(
            eval(&c, "NETWORKDAYS(DATE(2024,3,1),DATE(2024,3,31),A1)"),
            n(20.0)
        );
        assert_eq!(
            eval(&c, "NETWORKDAYS(DATE(2024,3,1),DATE(2024,3,31),A1:A3)"),
            err(ErrorKind::Value)
        );
    }
}
