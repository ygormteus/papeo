//! Analisador de fórmulas (spec 35 R12). Lê a forma do arquivo (inglês) e a
//! da tela (inglês ou português), sem o `=` inicial.
//!
//! Precedência do Excel, da mais forte para a mais fraca: referência (`:`),
//! negação, `%`, `^`, `*` `/`, `+` `-`, `&`, comparações. A negação vem antes
//! da potência: `-2^2` dá 4. A potência associa à esquerda: `2^3^2` dá 64.
//!
//! Fora desta versão (dão erro de análise; no arquivo, a célula mantém o
//! valor gravado pelo Excel, R14): referências externas (`[1]Plan!A1`),
//! 3D (`Plan1:Plan3!A1`), estruturadas (`Tabela[Coluna]`), união e
//! interseção de faixas, e `:` entre funções (`A1:ÍNDICE(…)`).

use super::ast::{AreaKind, BinOp, Coord, Expr, Reference, UnOp};
use super::locale::Locale;
use super::ErrorKind;
use crate::xml::{MAX_COL, MAX_ROW};

/// Onde e por que a análise parou.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// Posição em bytes no texto.
    pub pos: usize,
    pub what: &'static str,
}

/// Altura máxima da árvore, contando cada operador encadeado (`1+1+…`),
/// porque avaliar, imprimir e liberar a árvore é recursivo. Acima disso, a
/// fórmula fica com o valor gravado (R14) ou é recusada na digitação.
const MAX_HEIGHT: u32 = 256;

/// Aninhamento máximo de parênteses, funções e unários (o Excel aceita 64
/// níveis de função).
const MAX_NEST: u32 = 100;

pub fn parse(src: &str, locale: Locale) -> Result<Expr, ParseError> {
    let mut p = Parser {
        s: src,
        i: 0,
        loc: locale,
        nest: 0,
        h: 0,
    };
    p.ws();
    if p.eof() {
        return Err(p.err("empty"));
    }
    let e = p.expr()?;
    p.ws();
    if !p.eof() {
        return Err(p.err("unexpected character"));
    }
    Ok(e)
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
    loc: Locale,
    /// Altura do último nó analisado (folha = 1).
    h: u32,
    /// Parênteses, funções e unários abertos (cada um custa vários quadros
    /// de pilha na análise e na avaliação).
    nest: u32,
}

/// Parte de uma referência antes de juntar com `:`.
enum Part {
    Cell(Coord),
    Col(u32, bool),
    Row(u32, bool),
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '\\' | '$' | '?')
}

impl<'a> Parser<'a> {
    fn err(&self, what: &'static str) -> ParseError {
        ParseError { pos: self.i, what }
    }

    fn eof(&self) -> bool {
        self.i >= self.s.len()
    }

    fn peek(&self) -> Option<char> {
        self.s[self.i..].chars().next()
    }

    fn peek2(&self) -> Option<char> {
        let mut it = self.s[self.i..].chars();
        it.next();
        it.next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += c.len_utf8();
        Some(c)
    }

    fn ws(&mut self) {
        while let Some(c) = self.peek() {
            if c == ' ' || c == '\n' || c == '\r' || c == '\t' {
                self.i += 1;
            } else {
                break;
            }
        }
    }

    fn eat(&mut self, s: &str) -> bool {
        if self.s[self.i..].starts_with(s) {
            self.i += s.len();
            true
        } else {
            false
        }
    }

    /// Altura do nó que acaba de ser montado.
    fn grow(&mut self, h: u32) -> Result<(), ParseError> {
        if h > MAX_HEIGHT {
            return Err(self.err("too deep"));
        }
        self.h = h;
        Ok(())
    }

    fn nest_in(&mut self) -> Result<(), ParseError> {
        self.nest += 1;
        if self.nest > MAX_NEST {
            return Err(self.err("too deep"));
        }
        Ok(())
    }

    fn nest_out(&mut self) {
        self.nest -= 1;
    }

    fn expr(&mut self) -> Result<Expr, ParseError> {
        self.nest_in()?;
        let e = self.comparison();
        self.nest_out();
        e
    }

    /// Junta `left op right` e confere a altura.
    fn join(
        &mut self,
        op: BinOp,
        left: Expr,
        lh: u32,
        right: Expr,
    ) -> Result<(Expr, u32), ParseError> {
        let h = lh.max(self.h) + 1;
        self.grow(h)?;
        Ok((Expr::Binary(op, Box::new(left), Box::new(right)), h))
    }

    fn comparison(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.concat()?;
        let mut h = self.h;
        loop {
            self.ws();
            let op = if self.eat("<>") {
                BinOp::Ne
            } else if self.eat("<=") {
                BinOp::Le
            } else if self.eat(">=") {
                BinOp::Ge
            } else if self.eat("=") {
                BinOp::Eq
            } else if self.eat("<") {
                BinOp::Lt
            } else if self.eat(">") {
                BinOp::Gt
            } else {
                self.h = h;
                return Ok(left);
            };
            let right = self.concat()?;
            (left, h) = self.join(op, left, h, right)?;
        }
    }

    fn concat(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.additive()?;
        let mut h = self.h;
        loop {
            self.ws();
            if !self.eat("&") {
                self.h = h;
                return Ok(left);
            }
            let right = self.additive()?;
            (left, h) = self.join(BinOp::Concat, left, h, right)?;
        }
    }

    fn additive(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.multiplicative()?;
        let mut h = self.h;
        loop {
            self.ws();
            let op = match self.peek() {
                Some('+') => BinOp::Add,
                Some('-') => BinOp::Sub,
                _ => {
                    self.h = h;
                    return Ok(left);
                }
            };
            self.i += 1;
            let right = self.multiplicative()?;
            (left, h) = self.join(op, left, h, right)?;
        }
    }

    fn multiplicative(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.power()?;
        let mut h = self.h;
        loop {
            self.ws();
            let op = match self.peek() {
                Some('*') => BinOp::Mul,
                Some('/') => BinOp::Div,
                _ => {
                    self.h = h;
                    return Ok(left);
                }
            };
            self.i += 1;
            let right = self.power()?;
            (left, h) = self.join(op, left, h, right)?;
        }
    }

    fn power(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.unary()?;
        let mut h = self.h;
        loop {
            self.ws();
            if !self.eat("^") {
                self.h = h;
                return Ok(left);
            }
            let right = self.unary()?;
            (left, h) = self.join(BinOp::Pow, left, h, right)?;
        }
    }

    fn unary(&mut self) -> Result<Expr, ParseError> {
        self.ws();
        let op = match self.peek() {
            Some('-') => UnOp::Neg,
            Some('+') => UnOp::Plus,
            _ => return self.postfix(),
        };
        self.i += 1;
        self.nest_in()?;
        let e = self.unary()?;
        self.nest_out();
        self.grow(self.h + 1)?;
        Ok(Expr::Unary(op, Box::new(e)))
    }

    fn postfix(&mut self) -> Result<Expr, ParseError> {
        let mut e = self.primary()?;
        // `A2#`: toda a área derramada de A2 (spec 45, R5). Só logo depois de
        // uma referência de célula; vira `ANCHORARRAY(A2)`, como no arquivo.
        if matches!(
            e,
            Expr::Ref {
                r: Reference::Cell(_),
                ..
            }
        ) && self.peek() == Some('#')
        {
            self.i += 1;
            self.grow(self.h + 1)?;
            e = Expr::Call {
                name: "ANCHORARRAY".into(),
                args: vec![e],
            };
        }
        loop {
            self.ws();
            if !self.eat("%") {
                return Ok(e);
            }
            self.grow(self.h + 1)?;
            e = Expr::Percent(Box::new(e));
        }
    }

    fn primary(&mut self) -> Result<Expr, ParseError> {
        self.ws();
        let Some(c) = self.peek() else {
            return Err(self.err("missing operand"));
        };
        // Folha, salvo parênteses, função e matriz, que ajustam a altura.
        self.h = 1;
        match c {
            '(' => {
                self.i += 1;
                let e = self.expr()?;
                self.ws();
                if !self.eat(")") {
                    return Err(self.err("missing )"));
                }
                self.grow(self.h + 1)?;
                Ok(Expr::Paren(Box::new(e)))
            }
            '"' => Ok(Expr::Text(self.string()?)),
            '{' => self.array(),
            '#' => Ok(Expr::Error(self.error_literal()?)),
            '\'' => {
                let sheet = self.quoted_sheet()?;
                let r = self.reference()?;
                Ok(Expr::Ref {
                    sheet: Some(sheet),
                    r,
                })
            }
            '[' => Err(self.err("external reference")),
            c if c.is_ascii_digit()
                || (c == self.loc.decimal()
                    && self.peek2().is_some_and(|d| d.is_ascii_digit())) =>
            {
                // `1:3` (linhas inteiras) ou número.
                if c.is_ascii_digit() {
                    let start = self.i;
                    if let Ok(r @ Reference::Area(_, _, AreaKind::Rows)) = self.reference() {
                        return Ok(Expr::Ref { sheet: None, r });
                    }
                    self.i = start;
                }
                Ok(Expr::Number(self.number()?))
            }
            c if is_ident(c) => self.word(),
            _ => Err(self.err("unexpected character")),
        }
    }

    /// Nome de função, aba, referência, verdadeiro/falso ou nome definido.
    fn word(&mut self) -> Result<Expr, ParseError> {
        let start = self.i;
        while self.peek().is_some_and(is_ident) {
            self.bump();
        }
        let word = &self.s[start..self.i];
        match self.peek() {
            Some('!') => {
                if word.contains('$') || word.is_empty() {
                    return Err(self.err("bad sheet name"));
                }
                self.i += 1;
                let r = self.reference()?;
                return Ok(Expr::Ref {
                    sheet: Some(word.to_string()),
                    r,
                });
            }
            Some('(') => {
                if word.contains('$') {
                    return Err(self.err("bad function name"));
                }
                self.i += 1;
                return self.call(word);
            }
            _ => {}
        }
        self.i = start;
        if let Ok(r) = self.reference() {
            return Ok(Expr::Ref { sheet: None, r });
        }
        self.i = start + word.len();
        if let Some(b) = self.loc.parse_bool(word) {
            return Ok(Expr::Bool(b));
        }
        if word.contains('$') || word.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            return Err(ParseError {
                pos: start,
                what: "bad name",
            });
        }
        Ok(Expr::Name(word.to_string()))
    }

    fn call(&mut self, word: &str) -> Result<Expr, ParseError> {
        self.nest_in()?;
        let name = match self.loc.function_to_en(word) {
            Some(en) => en.to_string(),
            None => word.to_string(),
        };
        let sep = self.loc.arg_sep();
        let mut args = Vec::new();
        let mut h = 1;
        self.ws();
        if !self.eat(")") {
            loop {
                self.ws();
                let arg = match self.peek() {
                    Some(c) if c == sep || c == ')' => Expr::Missing,
                    _ => {
                        let e = self.expr()?;
                        h = h.max(self.h);
                        e
                    }
                };
                args.push(arg);
                self.ws();
                match self.bump() {
                    Some(c) if c == sep => continue,
                    Some(')') => break,
                    _ => return Err(self.err("expected separator or )")),
                }
            }
        }
        self.nest_out();
        self.grow(h + 1)?;
        Ok(Expr::Call { name, args })
    }

    fn string(&mut self) -> Result<String, ParseError> {
        self.i += 1; // "
        let mut out = String::new();
        loop {
            match self.bump() {
                None => return Err(self.err("unterminated text")),
                Some('"') => {
                    if self.peek() == Some('"') {
                        self.i += 1;
                        out.push('"');
                    } else {
                        return Ok(out);
                    }
                }
                Some(c) => out.push(c),
            }
        }
    }

    fn error_literal(&mut self) -> Result<ErrorKind, ParseError> {
        let rest = &self.s[self.i..];
        // O nome mais longo primeiro (`#N/A` antes de um prefixo qualquer).
        let mut best: Option<(ErrorKind, usize)> = None;
        for e in ErrorKind::ALL {
            for name in [e.en(), e.pt()] {
                let n = name.len();
                let hit = rest.get(..n).is_some_and(|r| r.to_uppercase() == name);
                if hit && best.is_none_or(|(_, m)| n > m) {
                    best = Some((e, n));
                }
            }
        }
        match best {
            Some((e, n)) => {
                self.i += n;
                Ok(e)
            }
            None => Err(self.err("unknown error")),
        }
    }

    fn number(&mut self) -> Result<f64, ParseError> {
        let dec = self.loc.decimal();
        let mut text = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                text.push(c);
                self.i += 1;
            } else {
                break;
            }
        }
        if self.peek() == Some(dec)
            && self
                .peek2()
                .is_none_or(|c| c.is_ascii_digit() || !is_ident(c))
        {
            self.i += dec.len_utf8();
            text.push('.');
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() {
                    text.push(c);
                    self.i += 1;
                } else {
                    break;
                }
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            let save = self.i;
            self.i += 1;
            let mut exp = String::from("e");
            if let Some(s @ ('+' | '-')) = self.peek() {
                exp.push(s);
                self.i += 1;
            }
            let digits = self.i;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                exp.push(self.bump().unwrap_or('0'));
            }
            if self.i == digits {
                self.i = save;
            } else {
                text.push_str(&exp);
            }
        }
        let n: f64 = text.parse().map_err(|_| self.err("bad number"))?;
        if !n.is_finite() {
            return Err(self.err("number too large"));
        }
        if self.peek().is_some_and(|c| c.is_alphabetic()) {
            return Err(self.err("bad number"));
        }
        Ok(n)
    }

    fn quoted_sheet(&mut self) -> Result<String, ParseError> {
        self.i += 1; // '
        let mut out = String::new();
        loop {
            match self.bump() {
                None => return Err(self.err("unterminated sheet name")),
                Some('\'') => {
                    if self.peek() == Some('\'') {
                        self.i += 1;
                        out.push('\'');
                    } else {
                        break;
                    }
                }
                Some(c) => out.push(c),
            }
        }
        if out.is_empty() || !self.eat("!") {
            return Err(self.err("expected !"));
        }
        if out.starts_with('[') {
            return Err(self.err("external reference"));
        }
        Ok(out)
    }

    /// `A1`, `$A$1:B2`, `A:C`, `1:3`. Depois dela não pode vir letra, dígito
    /// nem `(` (senão era um nome, como `LOG10(`).
    fn reference(&mut self) -> Result<Reference, ParseError> {
        let start = self.i;
        let first = self.part().ok_or_else(|| self.err("bad reference"))?;
        let r = if self.peek() == Some(':') {
            self.i += 1;
            let second = self.part().ok_or_else(|| self.err("bad reference"))?;
            match (first, second) {
                (Part::Cell(a), Part::Cell(b)) => Reference::Area(a, b, AreaKind::Cells),
                (Part::Col(a, aa), Part::Col(b, ba)) => Reference::Area(
                    Coord {
                        row: 1,
                        col: a,
                        row_abs: false,
                        col_abs: aa,
                    },
                    Coord {
                        row: MAX_ROW,
                        col: b,
                        row_abs: false,
                        col_abs: ba,
                    },
                    AreaKind::Cols,
                ),
                (Part::Row(a, aa), Part::Row(b, ba)) => Reference::Area(
                    Coord {
                        row: a,
                        col: 1,
                        row_abs: aa,
                        col_abs: false,
                    },
                    Coord {
                        row: b,
                        col: MAX_COL,
                        row_abs: ba,
                        col_abs: false,
                    },
                    AreaKind::Rows,
                ),
                _ => {
                    self.i = start;
                    return Err(self.err("bad reference"));
                }
            }
        } else {
            match first {
                Part::Cell(c) => Reference::Cell(c),
                _ => {
                    self.i = start;
                    return Err(self.err("bad reference"));
                }
            }
        };
        if self
            .peek()
            .is_some_and(|c| is_ident(c) || c == '(' || c == '!')
        {
            self.i = start;
            return Err(self.err("bad reference"));
        }
        Ok(r)
    }

    fn part(&mut self) -> Option<Part> {
        let col_abs = self.eat("$");
        let mut col: u32 = 0;
        let mut letters = 0;
        while let Some(c) = self.peek().filter(|c| c.is_ascii_alphabetic()) {
            letters += 1;
            if letters > 3 {
                return None;
            }
            col = col * 26 + u32::from(c.to_ascii_uppercase() as u8 - b'A' + 1);
            self.i += 1;
        }
        let row_abs = self.eat("$");
        let mut row: u64 = 0;
        let mut digits = 0;
        while let Some(c) = self.peek().filter(|c| c.is_ascii_digit()) {
            digits += 1;
            if digits > 7 {
                return None;
            }
            row = row * 10 + u64::from(c as u8 - b'0');
            self.i += 1;
        }
        let row_ok = (1..=u64::from(MAX_ROW)).contains(&row);
        let col_ok = (1..=MAX_COL).contains(&col);
        match (letters > 0, digits > 0) {
            (true, true) if row_ok && col_ok => Some(Part::Cell(Coord {
                row: row as u32,
                col,
                row_abs,
                col_abs,
            })),
            (true, false) if col_ok && !row_abs => Some(Part::Col(col, col_abs)),
            (false, true) if row_ok && !col_abs => Some(Part::Row(row as u32, row_abs)),
            _ => None,
        }
    }

    fn array(&mut self) -> Result<Expr, ParseError> {
        self.i += 1; // {
        let col_sep = self.loc.array_col_sep();
        let row_sep = self.loc.array_row_sep();
        let mut rows = vec![Vec::new()];
        loop {
            self.ws();
            let neg = match self.peek() {
                Some('-') => {
                    self.i += 1;
                    true
                }
                Some('+') => {
                    self.i += 1;
                    false
                }
                _ => false,
            };
            self.ws();
            let item = match self.peek() {
                Some('"') if !neg => Expr::Text(self.string()?),
                Some('#') if !neg => Expr::Error(self.error_literal()?),
                Some(c) if c.is_ascii_digit() || c == self.loc.decimal() => {
                    let n = self.number()?;
                    Expr::Number(if neg { -n } else { n })
                }
                Some(c) if c.is_alphabetic() && !neg => {
                    let start = self.i;
                    while self.peek().is_some_and(|c| c.is_alphabetic()) {
                        self.bump();
                    }
                    match self.loc.parse_bool(&self.s[start..self.i]) {
                        Some(b) => Expr::Bool(b),
                        None => return Err(self.err("bad array item")),
                    }
                }
                _ => return Err(self.err("bad array item")),
            };
            if let Some(last) = rows.last_mut() {
                last.push(item);
            }
            self.ws();
            match self.bump() {
                Some('}') => break,
                Some(c) if c == col_sep => {}
                Some(c) if c == row_sep => rows.push(Vec::new()),
                _ => return Err(self.err("bad array")),
            }
        }
        let width = rows[0].len();
        if rows.iter().any(|r| r.len() != width) {
            return Err(self.err("ragged array"));
        }
        self.h = 2;
        Ok(Expr::Array(rows))
    }
}
