//! Avaliação de fórmulas (spec 35 R3, R13, R14).
//!
//! Regras gerais:
//! - Operadores aplicam-se elemento a elemento a faixas e matrizes, como no
//!   Excel com matrizes dinâmicas. Se o resultado final de uma célula comum
//!   tiver mais de um elemento, a célula fica "não calculada" (R14) e mantém
//!   o valor gravado: o Papeo não arrisca um valor diferente do Excel.
//! - Qualquer coisa que o motor não sabe calcular (função desconhecida, nome
//!   complexo, referência externa) marca `unsupported`; o chamador descarta
//!   o resultado e mantém o valor gravado.
//! - Fórmulas compartilhadas usam a árvore da célula-mestre com um
//!   deslocamento (`drow`, `dcol`) aplicado às referências relativas.

use std::cell::Cell as StdCell;
use std::ops::ControlFlow;
use std::rc::Rc;

use super::ast::{AreaKind, BinOp, Coord, Expr, Reference, UnOp};
use super::functions;
use super::locale::Locale;
use super::value::{Array, ErrorKind, Value};
use crate::xml::{MAX_COL, MAX_ROW};

/// Maior matriz materializada a partir de uma faixa.
/// Uma coluna inteira (cerca de 25 MB).
pub const MAX_ARRAY_CELLS: usize = 1 << 20;

/// Retângulo de células numa aba, já normalizado (`r1 <= r2`, `c1 <= c2`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Range {
    pub sheet: usize,
    pub r1: u32,
    pub c1: u32,
    pub r2: u32,
    pub c2: u32,
}

impl Range {
    pub fn cell(sheet: usize, row: u32, col: u32) -> Range {
        Range {
            sheet,
            r1: row,
            c1: col,
            r2: row,
            c2: col,
        }
    }

    pub fn rows(&self) -> u32 {
        self.r2 - self.r1 + 1
    }

    pub fn cols(&self) -> u32 {
        self.c2 - self.c1 + 1
    }

    pub fn contains(&self, sheet: usize, row: u32, col: u32) -> bool {
        self.sheet == sheet
            && (self.r1..=self.r2).contains(&row)
            && (self.c1..=self.c2).contains(&col)
    }
}

/// O que a fórmula enxerga da pasta.
pub trait Context {
    /// Idioma para converter texto em número e número em texto (como o
    /// Excel, que usa o idioma do sistema).
    fn locale(&self) -> Locale {
        Locale::En
    }
    fn sheet_index(&self, name: &str) -> Option<usize>;
    fn sheet_count(&self) -> usize;
    /// Valor atual da célula (para fórmula, o último calculado ou gravado).
    fn value(&self, sheet: usize, row: u32, col: u32) -> Value;
    /// Visita as células não vazias do retângulo, linha a linha, da esquerda
    /// para a direita. `f` devolve `Break` para parar.
    fn for_each(&self, range: Range, f: &mut dyn FnMut(u32, u32, Value) -> ControlFlow<()>);
    /// Menor retângulo com todas as células da aba (`None`: aba vazia).
    fn used(&self, sheet: usize) -> Option<Range>;
    /// Nome definido (forma do arquivo já analisada), local da aba ou global.
    fn name(&self, name: &str, sheet: usize) -> Option<Rc<Expr>>;
    fn is_formula(&self, sheet: usize, row: u32, col: u32) -> bool;
    /// Pasta com datas a partir de 1904 (`workbookPr date1904`).
    fn date1904(&self) -> bool {
        false
    }
    /// Agora, em número de série do Excel (hora local).
    fn now(&self) -> f64;
    /// Número aleatório em [0, 1).
    fn random(&self) -> f64;
    /// Área derramada da célula de origem (spec 45, `A2#`); `None`: a célula
    /// não derrama.
    fn spill(&self, _sheet: usize, _row: u32, _col: u32) -> Option<Range> {
        None
    }
}

/// Argumento de função: valor ou referência (para funções que precisam
/// saber se veio de faixa, como SOMA, ou da posição, como ÍNDICE).
#[derive(Clone, Debug)]
pub enum Arg {
    Value(Value),
    Range(Range),
}

pub struct Eval<'c> {
    pub ctx: &'c dyn Context,
    /// Célula em cálculo.
    pub sheet: usize,
    pub row: u32,
    pub col: u32,
    drow: i64,
    dcol: i64,
    /// O motor não sabe calcular algo nesta fórmula (R14).
    pub unsupported: bool,
    /// A própria fórmula pediu uma matriz acima do teto (spec 45, R8).
    pub too_big: bool,
    depth: u32,
    /// Chamadas de `eval` abertas: árvore, funções e nomes somados.
    level: u32,
}

const MAX_NAME_DEPTH: u32 = 32;

/// Recursão máxima da avaliação, somando a altura das fórmulas e dos nomes
/// encadeados; acima disso a fórmula fica não calculada (R14).
const MAX_LEVEL: u32 = 384;

impl<'c> Eval<'c> {
    pub fn new(ctx: &'c dyn Context, sheet: usize, row: u32, col: u32) -> Eval<'c> {
        Eval {
            ctx,
            sheet,
            row,
            col,
            drow: 0,
            dcol: 0,
            unsupported: false,
            too_big: false,
            depth: 0,
            level: 0,
        }
    }

    /// Para fórmula compartilhada: referências relativas andam este tanto.
    pub fn with_offset(mut self, drow: i64, dcol: i64) -> Eval<'c> {
        self.drow = drow;
        self.dcol = dcol;
        self
    }

    pub fn locale(&self) -> Locale {
        self.ctx.locale()
    }

    /// Avalia a fórmula da célula. `None`: não calculada (R14).
    pub fn formula(&mut self, e: &Expr) -> Option<Value> {
        let v = self.eval(e);
        let v = match v {
            Value::Array(a) => match a.data.len() {
                1 => a.data[0].clone(),
                _ => {
                    self.unsupported = true;
                    Value::Error(ErrorKind::Value)
                }
            },
            v => v,
        };
        // Fórmula que aponta para célula vazia mostra 0, como no Excel.
        let v = if matches!(v, Value::Empty) {
            Value::Number(0.0)
        } else {
            v
        };
        (!self.unsupported).then_some(v)
    }

    /// Avalia a fórmula de uma célula que pode derramar (spec 45, R1): o
    /// resultado maior que 1×1 volta como matriz, com vazios como 0 (como
    /// o Excel mostra). `None`: não calculada (R14).
    pub fn formula_spill(&mut self, e: &Expr) -> Option<Value> {
        let v = self.eval(e);
        let v = match v {
            Value::Array(a) if a.data.len() == 1 => a.data[0].clone(),
            Value::Array(a) => {
                if a.data
                    .iter()
                    .any(|x| matches!(x, Value::Empty | Value::Array(_)))
                {
                    let data = a
                        .data
                        .iter()
                        .map(|x| match x {
                            Value::Empty => Value::Number(0.0),
                            Value::Array(_) => Value::Error(ErrorKind::Value),
                            x => x.clone(),
                        })
                        .collect();
                    Value::Array(Rc::new(Array::new(a.rows, a.cols, data)))
                } else {
                    Value::Array(a)
                }
            }
            v => v,
        };
        let v = if matches!(v, Value::Empty) {
            Value::Number(0.0)
        } else {
            v
        };
        (!self.unsupported).then_some(v)
    }

    /// A chamada em avaliação é a expressão inteira da fórmula (o resultado
    /// vai para a célula, não para outra função).
    pub fn is_top(&self) -> bool {
        self.level <= 1
    }

    /// Marca a fórmula como não calculada e devolve um erro qualquer.
    pub fn unsupported(&mut self) -> Value {
        self.unsupported = true;
        Value::Error(ErrorKind::Name)
    }

    // ---- Referências ----

    /// Faixa de uma referência escrita, com o deslocamento aplicado.
    pub fn resolve(&mut self, sheet: Option<&str>, r: &Reference) -> Result<Range, ErrorKind> {
        let s = match sheet {
            None => self.sheet,
            Some(name) => self.ctx.sheet_index(name).ok_or(ErrorKind::Ref)?,
        };
        place(r, s, self.drow, self.dcol)
    }

    /// Se a expressão é uma referência (escrita, nome que aponta para faixa
    /// ou função que devolve referência), a faixa; senão `None`.
    pub fn reference(&mut self, e: &Expr) -> Option<Result<Range, ErrorKind>> {
        match e {
            Expr::Ref { sheet, r } => Some(self.resolve(sheet.as_deref(), r)),
            Expr::Paren(x) => self.reference(x),
            Expr::Name(n) => {
                let def = self.ctx.name(n, self.sheet)?;
                if !matches!(&*def, Expr::Ref { .. }) {
                    return None;
                }
                // Nomes valem sem deslocamento (referências absolutas no arquivo).
                let saved = (self.drow, self.dcol);
                self.drow = 0;
                self.dcol = 0;
                let r = self.reference(&def);
                (self.drow, self.dcol) = saved;
                r
            }
            Expr::Call { name, args } => functions::reference(self, name, args),
            _ => None,
        }
    }

    /// Recorta faixas de linha/coluna inteira ao trecho usado da aba (as
    /// células fora dele estão vazias).
    pub fn clip(&self, r: Range) -> Option<Range> {
        let u = self.ctx.used(r.sheet)?;
        let r1 = r.r1.max(u.r1);
        let r2 = r.r2.min(u.r2);
        let c1 = r.c1.max(u.c1);
        let c2 = r.c2.min(u.c2);
        (r1 <= r2 && c1 <= c2).then_some(Range {
            sheet: r.sheet,
            r1,
            c1,
            r2,
            c2,
        })
    }

    /// Faixa como matriz. Faixas de linha ou coluna inteira são cortadas no
    /// trecho usado da aba, preservando o alinhamento entre faixas paralelas.
    pub fn materialize(&mut self, r: Range) -> Value {
        let whole_cols = r.r1 == 1 && r.r2 == MAX_ROW;
        let whole_rows = r.c1 == 1 && r.c2 == MAX_COL;
        let r = if whole_cols || whole_rows {
            let Some(u) = self.ctx.used(r.sheet) else {
                return Value::Array(Rc::new(Array::new(1, 1, vec![Value::Empty])));
            };
            let mut x = r;
            if whole_cols {
                x.r1 = u.r1;
                x.r2 = u.r2;
            }
            if whole_rows {
                x.c1 = u.c1;
                x.c2 = u.c2;
            }
            x
        } else {
            r
        };
        let (rows, cols) = (r.rows() as usize, r.cols() as usize);
        if rows.saturating_mul(cols) > MAX_ARRAY_CELLS {
            return self.unsupported();
        }
        let mut data = vec![Value::Empty; rows * cols];
        self.ctx.for_each(r, &mut |row, col, v| {
            data[(row - r.r1) as usize * cols + (col - r.c1) as usize] = v;
            ControlFlow::Continue(())
        });
        Value::Array(Rc::new(Array::new(rows, cols, data)))
    }

    // ---- Avaliação ----

    /// Valor da expressão; faixas viram matriz (uma célula vira o valor).
    pub fn eval(&mut self, e: &Expr) -> Value {
        if self.level >= MAX_LEVEL {
            return self.unsupported();
        }
        self.level += 1;
        let v = self.eval_node(e);
        self.level -= 1;
        v
    }

    fn eval_node(&mut self, e: &Expr) -> Value {
        match e {
            Expr::Number(n) => Value::Number(*n),
            Expr::Text(s) => Value::text(s),
            Expr::Bool(b) => Value::Bool(*b),
            Expr::Error(k) => Value::Error(*k),
            Expr::Missing => Value::Empty,
            Expr::Paren(x) => self.eval(x),
            Expr::Ref { sheet, r } => match self.resolve(sheet.as_deref(), r) {
                Ok(r) => self.range_value(r),
                Err(k) => Value::Error(k),
            },
            Expr::Name(n) => self.name(n),
            Expr::Call { name, args } => {
                if let Some(r) = functions::reference(self, name, args) {
                    return match r {
                        Ok(r) => self.range_value(r),
                        Err(k) => Value::Error(k),
                    };
                }
                match functions::call(self, name, args) {
                    Some(v) => v,
                    None => self.unsupported(),
                }
            }
            // `+` na frente não converte nada (`=+A1` com texto mostra o texto).
            Expr::Unary(UnOp::Plus, x) => self.eval(x),
            Expr::Unary(UnOp::Neg, x) => {
                let v = self.eval(x);
                let loc = self.locale();
                let unsure = StdCell::new(false);
                let r = lift1(&v, &mut |v| match number_or_flag(v, loc, &unsure) {
                    Ok(n) => Value::Number(-n),
                    Err(k) => Value::Error(k),
                });
                self.settle(r, &unsure)
            }
            Expr::Percent(x) => {
                let v = self.eval(x);
                let loc = self.locale();
                let unsure = StdCell::new(false);
                let r = lift1(&v, &mut |v| match number_or_flag(v, loc, &unsure) {
                    Ok(n) => Value::num(n / 100.0),
                    Err(k) => Value::Error(k),
                });
                self.settle(r, &unsure)
            }
            Expr::Binary(op, a, b) => {
                let a = self.eval(a);
                let b = self.eval(b);
                if too_big(&[&a, &b]) {
                    return self.unsupported();
                }
                let loc = self.locale();
                let unsure = StdCell::new(false);
                let r = lift2(&a, &b, &mut |x, y| binary(*op, x, y, loc, &unsure));
                self.settle(r, &unsure)
            }
            Expr::Array(rows) => {
                let cols = rows.first().map_or(0, Vec::len);
                let mut data = Vec::with_capacity(rows.len() * cols);
                for row in rows {
                    for x in row {
                        data.push(self.eval(x));
                    }
                }
                Value::Array(Rc::new(Array::new(rows.len(), cols, data)))
            }
        }
    }

    /// Resultado de uma conversão de que o motor não tem certeza (texto com
    /// cara de data, hora ou moeda): a fórmula fica não calculada.
    fn settle(&mut self, v: Value, unsure: &StdCell<bool>) -> Value {
        if unsure.get() {
            self.unsupported()
        } else {
            v
        }
    }

    fn range_value(&mut self, r: Range) -> Value {
        if r.r1 == r.r2 && r.c1 == r.c2 {
            self.ctx.value(r.sheet, r.r1, r.c1)
        } else {
            self.materialize(r)
        }
    }

    fn name(&mut self, n: &str) -> Value {
        let Some(def) = self.ctx.name(n, self.sheet) else {
            return self.unsupported();
        };
        if self.depth >= MAX_NAME_DEPTH {
            return self.unsupported();
        }
        self.depth += 1;
        let saved = (self.drow, self.dcol);
        self.drow = 0;
        self.dcol = 0;
        let v = self.eval(&def);
        (self.drow, self.dcol) = saved;
        self.depth -= 1;
        v
    }

    /// Argumento de função: referência fica como faixa; o resto, valor.
    pub fn arg(&mut self, e: &Expr) -> Arg {
        match self.reference(e) {
            Some(Ok(r)) => Arg::Range(r),
            Some(Err(k)) => Arg::Value(Value::Error(k)),
            None => Arg::Value(self.eval(e)),
        }
    }

    /// Valor escalar. Matriz 1×1 vira o elemento; maior marca a fórmula como
    /// não calculada (o Excel faria interseção implícita ou derramaria).
    pub fn scalar(&mut self, e: &Expr) -> Value {
        let v = self.eval(e);
        self.to_scalar(v)
    }

    pub fn to_scalar(&mut self, v: Value) -> Value {
        match v {
            Value::Array(a) if a.data.len() == 1 => a.data[0].clone(),
            Value::Array(_) => {
                self.unsupported = true;
                Value::Error(ErrorKind::Value)
            }
            v => v,
        }
    }

    pub fn number(&mut self, e: &Expr) -> Result<f64, ErrorKind> {
        let v = self.scalar(e);
        let unsure = StdCell::new(false);
        let r = number_or_flag(&v, self.locale(), &unsure);
        if unsure.get() {
            self.unsupported = true;
        }
        r
    }

    /// Número truncado para inteiro (como o Excel faz em argumentos de
    /// contagem, posição etc.).
    pub fn int(&mut self, e: &Expr) -> Result<f64, ErrorKind> {
        Ok(self.number(e)?.trunc())
    }

    pub fn text(&mut self, e: &Expr) -> Result<Rc<str>, ErrorKind> {
        let v = self.scalar(e);
        to_text(&v, self.locale())
    }

    pub fn boolean(&mut self, e: &Expr) -> Result<bool, ErrorKind> {
        let v = self.scalar(e);
        to_bool(&v, self.locale())
    }

    /// Argumento opcional: ausente ou omitido (`;;`) dá `None`.
    pub fn opt(args: &[Expr], i: usize) -> Option<&Expr> {
        args.get(i).filter(|e| !matches!(e, Expr::Missing))
    }

    /// Percorre os valores de um argumento. `from_ref` diz se o valor veio
    /// de faixa ou matriz (regras de SOMA e afins: em faixa, texto e lógico
    /// são ignorados). Em faixas, só as células não vazias são visitadas.
    pub fn each(&mut self, arg: &Arg, f: &mut dyn FnMut(&Value, bool) -> ControlFlow<()>) {
        match arg {
            Arg::Range(r) => {
                self.ctx.for_each(*r, &mut |_, _, v| f(&v, true));
            }
            Arg::Value(Value::Array(a)) => {
                for v in &a.data {
                    if f(v, true).is_break() {
                        break;
                    }
                }
            }
            Arg::Value(v) => {
                let _ = f(v, false);
            }
        }
    }

    /// Números dos argumentos com as regras de SOMA, MÉDIA, MÁXIMO… Erros
    /// propagam. Com `a_mode` (MÉDIAA, MÁXIMOA…), em faixas o texto conta 0
    /// e o lógico 1/0.
    pub fn numbers(&mut self, args: &[Expr], a_mode: bool) -> Result<Vec<f64>, ErrorKind> {
        let mut out = Vec::new();
        let loc = self.locale();
        for e in args {
            if matches!(e, Expr::Missing) {
                out.push(0.0);
                continue;
            }
            let arg = self.arg(e);
            let mut err = None;
            self.each(&arg, &mut |v, from_ref| {
                match v {
                    Value::Number(n) => out.push(*n),
                    Value::Error(k) => {
                        err = Some(*k);
                        return ControlFlow::Break(());
                    }
                    Value::Bool(b) if !from_ref || a_mode => out.push(f64::from(u8::from(*b))),
                    Value::Text(_) if from_ref && a_mode => out.push(0.0),
                    Value::Text(_) if !from_ref => match to_number(v, loc) {
                        Ok(n) => out.push(n),
                        Err(k) => {
                            err = Some(k);
                            return ControlFlow::Break(());
                        }
                    },
                    _ => {}
                }
                ControlFlow::Continue(())
            });
            if let Some(k) = err {
                return Err(k);
            }
        }
        Ok(out)
    }

    /// Dimensões (linhas, colunas) de um argumento.
    pub fn dims(arg: &Arg) -> (usize, usize) {
        match arg {
            Arg::Range(r) => (r.rows() as usize, r.cols() as usize),
            Arg::Value(Value::Array(a)) => (a.rows, a.cols),
            Arg::Value(_) => (1, 1),
        }
    }

    /// Elemento (linha, coluna), a partir de 0, de um argumento.
    pub fn at(&self, arg: &Arg, r: usize, c: usize) -> Value {
        match arg {
            Arg::Range(x) => self.ctx.value(x.sheet, x.r1 + r as u32, x.c1 + c as u32),
            Arg::Value(Value::Array(a)) => a.get(r, c).clone(),
            Arg::Value(v) => v.clone(),
        }
    }

    /// Argumento como matriz (faixa materializada; escalar vira 1×1).
    pub fn array(&mut self, arg: &Arg) -> Rc<Array> {
        match arg {
            Arg::Range(r) => match self.materialize(*r) {
                Value::Array(a) => a,
                v => Rc::new(Array::new(1, 1, vec![v])),
            },
            Arg::Value(Value::Array(a)) => a.clone(),
            Arg::Value(v) => Rc::new(Array::new(1, 1, vec![v.clone()])),
        }
    }
}

fn shift(c: Coord, drow: i64, dcol: i64) -> Option<(u32, u32)> {
    let row = if c.row_abs {
        i64::from(c.row)
    } else {
        i64::from(c.row) + drow
    };
    let col = if c.col_abs {
        i64::from(c.col)
    } else {
        i64::from(c.col) + dcol
    };
    ((1..=i64::from(MAX_ROW)).contains(&row) && (1..=i64::from(MAX_COL)).contains(&col))
        .then_some((row as u32, col as u32))
}

/// Faixa de uma referência na aba `sheet`, com as referências relativas
/// deslocadas (`drow`, `dcol`). Fora da planilha: `#REF!`.
pub fn place(r: &Reference, sheet: usize, drow: i64, dcol: i64) -> Result<Range, ErrorKind> {
    let at = |c: Coord| shift(c, drow, dcol).ok_or(ErrorKind::Ref);
    let (a, b) = match *r {
        Reference::Cell(c) => {
            let (row, col) = at(c)?;
            return Ok(Range::cell(sheet, row, col));
        }
        Reference::Area(a, b, AreaKind::Cells) => (at(a)?, at(b)?),
        Reference::Area(a, b, AreaKind::Cols) => (
            at(Coord {
                row: 1,
                row_abs: true,
                ..a
            })?,
            at(Coord {
                row: MAX_ROW,
                row_abs: true,
                ..b
            })?,
        ),
        Reference::Area(a, b, AreaKind::Rows) => (
            at(Coord {
                col: 1,
                col_abs: true,
                ..a
            })?,
            at(Coord {
                col: MAX_COL,
                col_abs: true,
                ..b
            })?,
        ),
    };
    Ok(Range {
        sheet,
        r1: a.0.min(b.0),
        c1: a.1.min(b.1),
        r2: a.0.max(b.0),
        c2: a.1.max(b.1),
    })
}

// ---- Conversões (regras do Excel) ----

/// Número de um valor: vazio é 0, lógico é 1/0, texto precisa parecer
/// número no idioma (`"1,5"` em português), senão `#VALUE!`.
pub fn to_number(v: &Value, loc: Locale) -> Result<f64, ErrorKind> {
    match v {
        Value::Number(n) => Ok(*n),
        Value::Empty => Ok(0.0),
        Value::Bool(b) => Ok(f64::from(u8::from(*b))),
        Value::Text(s) => parse_number(s, loc).ok_or(ErrorKind::Value),
        Value::Error(k) => Err(*k),
        Value::Array(a) => match a.data.first() {
            Some(x) if a.data.len() == 1 => to_number(x, loc),
            _ => Err(ErrorKind::Value),
        },
    }
}

pub fn to_bool(v: &Value, loc: Locale) -> Result<bool, ErrorKind> {
    match v {
        Value::Bool(b) => Ok(*b),
        Value::Number(n) => Ok(*n != 0.0),
        Value::Empty => Ok(false),
        Value::Text(s) => loc
            .parse_bool(s.trim())
            .or_else(|| Locale::En.parse_bool(s.trim()))
            .ok_or(ErrorKind::Value),
        Value::Error(k) => Err(*k),
        Value::Array(a) => match a.data.first() {
            Some(x) if a.data.len() == 1 => to_bool(x, loc),
            _ => Err(ErrorKind::Value),
        },
    }
}

pub fn to_text(v: &Value, loc: Locale) -> Result<Rc<str>, ErrorKind> {
    match v {
        Value::Text(s) => Ok(s.clone()),
        Value::Empty => Ok(Rc::from("")),
        Value::Number(n) => Ok(Rc::from(general(*n, loc))),
        Value::Bool(b) => Ok(Rc::from(loc.bool_name(*b))),
        Value::Error(k) => Err(*k),
        Value::Array(a) => match a.data.first() {
            Some(x) if a.data.len() == 1 => to_text(x, loc),
            _ => Err(ErrorKind::Value),
        },
    }
}

/// Número como texto no formato "Geral" de conversão do Excel: até 15
/// algarismos significativos, notação científica fora de 1E-9..1E15.
pub fn general(n: f64, loc: Locale) -> String {
    if n == 0.0 {
        return "0".into();
    }
    let s = format!("{:.14e}", n);
    let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let rounded: f64 = format!("{mant}e{exp}").parse().unwrap_or(n);
    let a = rounded.abs();
    let text = if (1e-9..1e15).contains(&a) {
        let mut t = format!("{rounded}");
        // `{}` pode sair com mais dígitos que 15 significativos.
        if t.chars().filter(char::is_ascii_digit).count() > 15 {
            let decimals = (14 - exp).max(0) as usize;
            t = format!("{rounded:.decimals$}");
            if t.contains('.') {
                t = t.trim_end_matches('0').trim_end_matches('.').to_string();
            }
        }
        t
    } else {
        let m = mant.trim_end_matches('0').trim_end_matches('.');
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{m}E{sign}{:02}", exp.abs())
    };
    match loc {
        Locale::En => text,
        Locale::PtBr => text.replace('.', ","),
    }
}

/// Texto que parece número: sinal, moeda (`$`, `R$`) na frente, dígitos com
/// separador de milhar do idioma em grupos de três, decimal do idioma,
/// expoente e `%` no fim. Espaços nas pontas são ignorados.
pub fn parse_number(s: &str, loc: Locale) -> Option<f64> {
    let t = s.trim();
    let (neg, t) = match t.strip_prefix('-') {
        Some(x) => (true, x.trim_start()),
        None => (false, t.strip_prefix('+').unwrap_or(t).trim_start()),
    };
    let currency = match loc {
        Locale::En => "$",
        Locale::PtBr => "R$",
    };
    let t = t.strip_prefix(currency).map_or(t, str::trim_start);
    if t.is_empty() {
        return None;
    }
    let (t, pct) = match t.strip_suffix('%') {
        Some(x) => (x.trim_end(), true),
        None => (t, false),
    };
    let dec = loc.decimal();
    let group = match loc {
        Locale::En => ',',
        Locale::PtBr => '.',
    };
    let (mant, exp) = match t.find(['e', 'E']) {
        Some(i) => (&t[..i], Some(&t[i + 1..])),
        None => (t, None),
    };
    let (int, frac) = match mant.split_once(dec) {
        Some((i, f)) => (i, Some(f)),
        None => (mant, None),
    };
    // Milhar: só na parte inteira, primeiro grupo de 1 a 3 dígitos e os
    // demais de exatamente 3.
    let groups: Vec<&str> = int.split(group).collect();
    let grouped = groups.len() > 1;
    for (i, g) in groups.iter().enumerate() {
        let ok = g.bytes().all(|b| b.is_ascii_digit())
            && if !grouped {
                true
            } else if i == 0 {
                (1..=3).contains(&g.len())
            } else {
                g.len() == 3
            };
        if !ok {
            return None;
        }
    }
    let int: String = groups.concat();
    let frac = frac.unwrap_or("");
    if !frac.bytes().all(|b| b.is_ascii_digit()) || int.len() + frac.len() == 0 {
        return None;
    }
    let mut norm = format!("{int}.{frac}");
    if norm == "." {
        return None;
    }
    if norm.starts_with('.') {
        norm.insert(0, '0');
    }
    if let Some(e) = exp {
        let digits = e.strip_prefix(['+', '-']).unwrap_or(e);
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        norm.push('e');
        norm.push_str(e);
    }
    let n: f64 = norm.trim_end_matches('.').parse().ok()?;
    let n = if neg { -n } else { n };
    let n = if pct { n / 100.0 } else { n };
    n.is_finite().then_some(n)
}

/// Texto que o Excel ainda converteria e o motor não sabe (data, hora,
/// negativo entre parênteses, outra moeda).
fn excel_would_convert(s: &str) -> bool {
    let t = s.trim();
    if !t.bytes().any(|b| b.is_ascii_digit()) {
        return false;
    }
    // Data: 2 ou 3 grupos de dígitos separados por `-`, `/` ou `.` (com hora
    // opcional depois de um espaço).
    let first = t.split_whitespace().next().unwrap_or("");
    let groups: Vec<&str> = first.split(['-', '/', '.']).collect();
    let date = (2..=3).contains(&groups.len())
        && first.contains(['-', '/'])
        && groups
            .iter()
            .all(|g| (1..=4).contains(&g.len()) && g.bytes().all(|b| b.is_ascii_digit()));
    // Hora: dígitos e `:` (com segundos, fração e AM/PM).
    let time = t.contains(':')
        && t.chars().all(|c| {
            c.is_ascii_digit()
                || matches!(c, ':' | '.' | ',' | ' ' | 'A' | 'P' | 'M' | 'a' | 'p' | 'm')
        });
    // Data com nome de mês ("15-jan-2024", "Jan 15, 2024", "15 de março").
    let low = t.to_lowercase();
    let month = low
        .split(|c: char| !c.is_alphabetic())
        .any(|w| MONTHS.contains(&w));
    if month {
        return true;
    }
    // Negativo entre parênteses e outras moedas.
    let paren = t.starts_with('(') && t.ends_with(')');
    let other_currency = t.contains(['€', '£', '¥', '$']);
    date || time || paren || other_currency || (t.contains(' ') && t.contains(':'))
}

/// Nomes de mês (inteiros e abreviados) em inglês e português.
const MONTHS: [&str; 46] = [
    "jan",
    "feb",
    "mar",
    "apr",
    "may",
    "jun",
    "jul",
    "aug",
    "sep",
    "sept",
    "oct",
    "nov",
    "dec",
    "january",
    "february",
    "march",
    "april",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "fev",
    "abr",
    "mai",
    "ago",
    "set",
    "out",
    "dez",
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
    "jan.",
    "fev.",
    "abr.",
];

/// `to_number` que marca `unsure` em vez de dar `#VALUE!` quando o Excel
/// converteria o texto e o motor não sabe.
pub fn number_or_flag(v: &Value, loc: Locale, unsure: &StdCell<bool>) -> Result<f64, ErrorKind> {
    let r = to_number(v, loc);
    if r.is_err() {
        if let Value::Text(s) = v {
            if excel_would_convert(s) {
                unsure.set(true);
            }
        }
    }
    r
}

/// Expansão de matrizes que passaria do teto de células.
pub fn too_big(vals: &[&Value]) -> bool {
    let (mut rows, mut cols) = (1usize, 1usize);
    for v in vals {
        if let Value::Array(a) = v {
            rows = rows.max(a.rows);
            cols = cols.max(a.cols);
        }
    }
    rows.saturating_mul(cols) > MAX_ARRAY_CELLS
}

/// Número com 15 algarismos significativos, como o Excel compara.
pub fn round15(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    format!("{x:.14e}").parse().unwrap_or(x)
}

// ---- Operadores ----

/// Aplica `f` a cada elemento (matriz) ou ao valor.
pub fn lift1(v: &Value, f: &mut dyn FnMut(&Value) -> Value) -> Value {
    match v {
        Value::Array(a) => Value::Array(Rc::new(Array::new(
            a.rows,
            a.cols,
            a.data.iter().map(&mut *f).collect(),
        ))),
        v => f(v),
    }
}

/// Aplica `f` elemento a elemento, com a expansão do Excel: escalar com
/// matriz repete o escalar; linha ou coluna únicas se repetem; fora do
/// tamanho comum dá `#N/A`.
pub fn lift2(a: &Value, b: &Value, f: &mut dyn FnMut(&Value, &Value) -> Value) -> Value {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            let rows = x.rows.max(y.rows);
            let cols = x.cols.max(y.cols);
            if rows.saturating_mul(cols) > MAX_ARRAY_CELLS {
                // Quem chama confere antes com `too_big`; aqui só não aloca.
                return Value::Error(ErrorKind::Num);
            }
            let pick = |m: &Array, r: usize, c: usize| -> Option<Value> {
                let rr = if m.rows == 1 { 0 } else { r };
                let cc = if m.cols == 1 { 0 } else { c };
                (rr < m.rows && cc < m.cols).then(|| m.get(rr, cc).clone())
            };
            let mut data = Vec::with_capacity(rows * cols);
            for r in 0..rows {
                for c in 0..cols {
                    data.push(match (pick(x, r, c), pick(y, r, c)) {
                        (Some(p), Some(q)) => f(&p, &q),
                        _ => Value::Error(ErrorKind::NA),
                    });
                }
            }
            Value::Array(Rc::new(Array::new(rows, cols, data)))
        }
        (Value::Array(x), s) => Value::Array(Rc::new(Array::new(
            x.rows,
            x.cols,
            x.data.iter().map(|v| f(v, s)).collect(),
        ))),
        (s, Value::Array(y)) => Value::Array(Rc::new(Array::new(
            y.rows,
            y.cols,
            y.data.iter().map(|v| f(s, v)).collect(),
        ))),
        (x, y) => f(x, y),
    }
}

fn binary(op: BinOp, a: &Value, b: &Value, loc: Locale, unsure: &StdCell<bool>) -> Value {
    match op {
        BinOp::Concat => {
            let x = match to_text(a, loc) {
                Ok(x) => x,
                Err(k) => return Value::Error(k),
            };
            let y = match to_text(b, loc) {
                Ok(y) => y,
                Err(k) => return Value::Error(k),
            };
            let mut s = String::with_capacity(x.len() + y.len());
            s.push_str(&x);
            s.push_str(&y);
            if s.chars().count() > 32_767 {
                return Value::Error(ErrorKind::Value);
            }
            Value::Text(Rc::from(s))
        }
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
            if let Value::Error(k) = a {
                return Value::Error(*k);
            }
            if let Value::Error(k) = b {
                return Value::Error(*k);
            }
            let ord = compare(a, b);
            Value::Bool(match op {
                BinOp::Eq => ord.is_eq(),
                BinOp::Ne => ord.is_ne(),
                BinOp::Lt => ord.is_lt(),
                BinOp::Le => ord.is_le(),
                BinOp::Gt => ord.is_gt(),
                _ => ord.is_ge(),
            })
        }
        _ => {
            let x = match number_or_flag(a, loc, unsure) {
                Ok(x) => x,
                Err(k) => return Value::Error(k),
            };
            let y = match number_or_flag(b, loc, unsure) {
                Ok(y) => y,
                Err(k) => return Value::Error(k),
            };
            match op {
                BinOp::Add => Value::num(x + y),
                BinOp::Sub => Value::num(x - y),
                BinOp::Mul => Value::num(x * y),
                BinOp::Div => {
                    if y == 0.0 {
                        Value::Error(ErrorKind::Div0)
                    } else {
                        Value::num(x / y)
                    }
                }
                _ => power(x, y),
            }
        }
    }
}

pub fn power(x: f64, y: f64) -> Value {
    if x == 0.0 && y == 0.0 {
        return Value::Error(ErrorKind::Num);
    }
    if x == 0.0 && y < 0.0 {
        return Value::Error(ErrorKind::Div0);
    }
    if x < 0.0 && y.fract() != 0.0 {
        // Raiz ímpar de negativo (1/3, 1/5…) o Excel aceita.
        let inv = 1.0 / y;
        if (inv.round() - inv).abs() < 1e-12 && (inv.round() as i64) % 2 != 0 {
            return Value::num(-(-x).powf(y));
        }
        return Value::Error(ErrorKind::Num);
    }
    Value::num(x.powf(y))
}

/// Ordem do Excel nas comparações: número < texto < lógico; vazio vale 0,
/// `""` ou FALSO conforme o outro lado; texto sem diferenciar maiúsculas.
pub fn compare(a: &Value, b: &Value) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    fn rank(v: &Value) -> u8 {
        match v {
            Value::Number(_) => 0,
            Value::Text(_) => 1,
            Value::Bool(_) => 2,
            _ => 3,
        }
    }
    let a = match (a, b) {
        (Value::Empty, Value::Number(_)) => &Value::Number(0.0),
        (Value::Empty, Value::Text(_)) => &Value::Text(Rc::from("")),
        (Value::Empty, Value::Bool(_)) => &Value::Bool(false),
        (Value::Empty, Value::Empty) => return Ordering::Equal,
        _ => a,
    };
    let b = match (a, b) {
        (Value::Number(_), Value::Empty) => &Value::Number(0.0),
        (Value::Text(_), Value::Empty) => &Value::Text(Rc::from("")),
        (Value::Bool(_), Value::Empty) => &Value::Bool(false),
        _ => b,
    };
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => round15(*x)
            .partial_cmp(&round15(*y))
            .unwrap_or(Ordering::Equal),
        (Value::Text(x), Value::Text(y)) => text_cmp(x, y),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        _ => rank(a).cmp(&rank(b)),
    }
}

/// Texto sem diferenciar maiúsculas (como o Excel ao comparar).
pub fn text_cmp(x: &str, y: &str) -> std::cmp::Ordering {
    let mut a = x.chars().flat_map(char::to_lowercase);
    let mut b = y.chars().flat_map(char::to_lowercase);
    loop {
        match (a.next(), b.next()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(p), Some(q)) if p != q => return p.cmp(&q),
            _ => {}
        }
    }
}
