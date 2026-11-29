//! Valores de cálculo.

use std::rc::Rc;

/// Erros do Excel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    Null,
    Div0,
    Value,
    Ref,
    Name,
    Num,
    NA,
    GettingData,
    Spill,
    Calc,
}

impl ErrorKind {
    pub const ALL: [ErrorKind; 10] = [
        ErrorKind::Null,
        ErrorKind::Div0,
        ErrorKind::Value,
        ErrorKind::Ref,
        ErrorKind::Name,
        ErrorKind::Num,
        ErrorKind::NA,
        ErrorKind::GettingData,
        ErrorKind::Spill,
        ErrorKind::Calc,
    ];

    /// Como o arquivo grava (inglês).
    pub fn en(self) -> &'static str {
        match self {
            ErrorKind::Null => "#NULL!",
            ErrorKind::Div0 => "#DIV/0!",
            ErrorKind::Value => "#VALUE!",
            ErrorKind::Ref => "#REF!",
            ErrorKind::Name => "#NAME?",
            ErrorKind::Num => "#NUM!",
            ErrorKind::NA => "#N/A",
            ErrorKind::GettingData => "#GETTING_DATA",
            ErrorKind::Spill => "#SPILL!",
            ErrorKind::Calc => "#CALC!",
        }
    }

    /// Como o Excel em português do Brasil mostra.
    pub fn pt(self) -> &'static str {
        match self {
            ErrorKind::Null => "#NULO!",
            ErrorKind::Div0 => "#DIV/0!",
            ErrorKind::Value => "#VALOR!",
            ErrorKind::Ref => "#REF!",
            ErrorKind::Name => "#NOME?",
            ErrorKind::Num => "#NÚM!",
            ErrorKind::NA => "#N/D",
            ErrorKind::GettingData => "#OBTENDO_DADOS",
            ErrorKind::Spill => "#DESPEJAR!",
            ErrorKind::Calc => "#CALC!",
        }
    }

    /// Lê o texto de erro em qualquer dos dois idiomas.
    pub fn parse(s: &str) -> Option<ErrorKind> {
        let up = s.to_uppercase();
        ErrorKind::ALL
            .into_iter()
            .find(|e| e.en() == up || e.pt() == up)
    }

    /// Código usado por `ERROR.TYPE` / `TIPO.ERRO`.
    pub fn code(self) -> f64 {
        match self {
            ErrorKind::Null => 1.0,
            ErrorKind::Div0 => 2.0,
            ErrorKind::Value => 3.0,
            ErrorKind::Ref => 4.0,
            ErrorKind::Name => 5.0,
            ErrorKind::Num => 6.0,
            ErrorKind::NA => 7.0,
            ErrorKind::GettingData => 8.0,
            ErrorKind::Spill => 9.0,
            ErrorKind::Calc => 14.0,
        }
    }
}

/// Matriz de valores (constante `{1,2;3,4}` ou resultado de faixa).
#[derive(Clone, Debug, PartialEq)]
pub struct Array {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<Value>,
}

impl Array {
    pub fn new(rows: usize, cols: usize, data: Vec<Value>) -> Array {
        debug_assert_eq!(rows * cols, data.len());
        Array { rows, cols, data }
    }

    pub fn get(&self, r: usize, c: usize) -> &Value {
        self.data.get(r * self.cols + c).unwrap_or(&Value::Empty)
    }
}

/// Valor de uma célula ou de uma expressão.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Empty,
    Number(f64),
    Text(Rc<str>),
    Bool(bool),
    Error(ErrorKind),
    Array(Rc<Array>),
}

impl Value {
    pub fn text(s: impl AsRef<str>) -> Value {
        Value::Text(Rc::from(s.as_ref()))
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Value::Error(_))
    }

    /// Número válido do Excel: finito; senão `#NUM!`.
    pub fn num(n: f64) -> Value {
        if n.is_finite() {
            Value::Number(n)
        } else {
            Value::Error(ErrorKind::Num)
        }
    }
}
