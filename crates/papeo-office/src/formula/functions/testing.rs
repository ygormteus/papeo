//! Contexto de teste das funções: duas abas ("Sheet1", "Sheet2") num mapa.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::ops::ControlFlow;
use std::rc::Rc;

use crate::formula::ast::Expr;
use crate::formula::eval::{Context, Eval, Range};
use crate::formula::locale::Locale;
use crate::formula::parse;
use crate::formula::value::{ErrorKind, Value};
use crate::xml::parse_ref;

pub struct Ctx {
    /// (linha, coluna) → valor, por aba.
    pub sheets: Vec<BTreeMap<(u32, u32), Value>>,
    pub formulas: Vec<(usize, u32, u32)>,
    pub names: HashMap<String, Rc<Expr>>,
    pub loc: Locale,
    /// 2024-03-15 10:30 (série 45366.4375).
    pub now: f64,
    pub seed: Cell<u64>,
    pub date1904: bool,
}

impl Context for Ctx {
    fn locale(&self) -> Locale {
        self.loc
    }
    fn sheet_index(&self, name: &str) -> Option<usize> {
        ["sheet1", "sheet2"]
            .iter()
            .position(|s| *s == name.to_lowercase())
    }
    fn sheet_count(&self) -> usize {
        2
    }
    fn value(&self, sheet: usize, row: u32, col: u32) -> Value {
        self.sheets[sheet]
            .get(&(row, col))
            .cloned()
            .unwrap_or(Value::Empty)
    }
    fn for_each(&self, r: Range, f: &mut dyn FnMut(u32, u32, Value) -> ControlFlow<()>) {
        for (&(row, col), v) in self.sheets[r.sheet].range((r.r1, 0)..=(r.r2, u32::MAX)) {
            if (r.c1..=r.c2).contains(&col) && f(row, col, v.clone()).is_break() {
                return;
            }
        }
    }
    fn used(&self, sheet: usize) -> Option<Range> {
        let s = &self.sheets[sheet];
        let (r1, r2) = (s.keys().next()?.0, s.keys().next_back()?.0);
        let c1 = s.keys().map(|k| k.1).min()?;
        let c2 = s.keys().map(|k| k.1).max()?;
        Some(Range {
            sheet,
            r1,
            c1,
            r2,
            c2,
        })
    }
    fn name(&self, name: &str, _sheet: usize) -> Option<Rc<Expr>> {
        self.names.get(&name.to_uppercase()).cloned()
    }
    fn is_formula(&self, sheet: usize, row: u32, col: u32) -> bool {
        self.formulas.contains(&(sheet, row, col))
    }
    fn date1904(&self) -> bool {
        self.date1904
    }
    fn now(&self) -> f64 {
        self.now
    }
    fn random(&self) -> f64 {
        // xorshift: determinístico nos testes.
        let mut x = self.seed.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.seed.set(x);
        (x >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Contexto com células na Sheet1 (`"A1"`) ou na Sheet2 (`"Sheet2!A1"`).
pub fn ctx(cells: &[(&str, Value)]) -> Ctx {
    let mut c = Ctx {
        sheets: vec![BTreeMap::new(), BTreeMap::new()],
        formulas: Vec::new(),
        names: HashMap::new(),
        loc: Locale::En,
        now: 45366.4375,
        seed: Cell::new(0x9E37_79B9_7F4A_7C15),
        date1904: false,
    };
    for (r, v) in cells {
        let (sheet, r) = match r.split_once('!') {
            Some((_, r)) => (1, r),
            None => (0, *r),
        };
        let (row, col) = parse_ref(r).expect("referência");
        c.sheets[sheet].insert((row, col), v.clone());
    }
    c
}

/// Avalia a fórmula (no idioma do contexto, sem `=`) na célula Z1000 da
/// Sheet1. `None`: não calculada (R14).
pub fn try_eval(c: &Ctx, f: &str) -> Option<Value> {
    let e = parse(f, c.loc).unwrap_or_else(|e| panic!("{f}: {e:?}"));
    Eval::new(c, 0, 1000, 26).formula(&e)
}

/// Como `try_eval`, mas exige que a fórmula seja calculada.
#[track_caller]
pub fn eval(c: &Ctx, f: &str) -> Value {
    try_eval(c, f).unwrap_or_else(|| panic!("{f}: não calculada"))
}

pub fn n(x: f64) -> Value {
    Value::Number(x)
}

pub fn t(s: &str) -> Value {
    Value::text(s)
}

pub fn b(x: bool) -> Value {
    Value::Bool(x)
}

pub fn err(k: ErrorKind) -> Value {
    Value::Error(k)
}

/// Número com tolerância relativa de 1e-9.
#[track_caller]
pub fn assert_num(v: &Value, expected: f64) {
    match v {
        Value::Number(x) => {
            let tol = 1e-9 * expected.abs().max(1.0);
            assert!((x - expected).abs() <= tol, "esperado {expected}, veio {x}");
        }
        other => panic!("esperado {expected}, veio {other:?}"),
    }
}
