//! Troca de texto limitada (spec 37 R21, R22). Lê o conteúdo da página com
//! um leitor de fluxo próprio (posição de cada operador nos bytes), segue o
//! estado gráfico e de texto e junta os operadores de texto de uma mesma
//! linha (mesma fonte, corpo e cor, na mesma linha de base) num "trecho".
//! Trocar um trecho reescreve só os operadores dele, no lugar: o resto do
//! conteúdo fica byte a byte. O texto novo usa a fonte, o corpo e a cor do
//! trecho e só caracteres que a fonte embutida já desenha nesta página
//! (códigos usados com essa fonte, lidos pelo `/ToUnicode` ou pela
//! codificação); espaço sem glifo vira um avanço no `TJ`. Fonte não
//! embutida, Type3, codificação que não é `Identity-H` nem de 1 byte, texto
//! invisível ou sem Unicode: recusa com o motivo (R22), e a interface
//! oferece cobrir e escrever por cima. Texto dentro de formulários
//! (`Do`) não aparece.

use super::font;
use super::geom::{Matrix, PageSpace};
use super::{add, object, page_resources, resolve, EditError, Point, Rgb};
use lopdf::{Dictionary, IncrementalDocument, Object, ObjectId, Stream};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

/// Bytes de conteúdo (sem compressão) de uma página.
const MAX_CONTENT: usize = 32 << 20;
/// Instruções de uma página.
const MAX_INSTRUCTIONS: usize = 400_000;
/// Aninhamento de listas no conteúdo.
const MAX_NESTING: usize = 32;
/// Trechos de uma página.
const MAX_RUNS: usize = 20_000;
/// Entradas de um `/ToUnicode` e de `/W`, e passos para lê-los (faixas
/// repetidas contam): um orçamento por fonte.
const MAX_CMAP: usize = 70_000;
const MAX_CMAP_STEPS: usize = 400_000;
/// Fontes lidas por página.
const MAX_FONTS: usize = 256;
/// Caracteres de um texto novo.
pub const MAX_REPLACE: usize = 1_000;

/// Um trecho de texto da página (coordenadas da tela, pontos).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextRun {
    /// Identifica o trecho na operação `replaceText`.
    pub index: usize,
    pub text: String,
    /// `[x0, y0, x1, y1]` na tela.
    pub rect: [f32; 4],
    /// Onde um texto novo por cima começa (canto da caixa da Helvetica do
    /// Papeo, na mesma linha de base), para cobrir e escrever (R22).
    pub at: Point,
    /// Corpo na tela.
    pub size: f32,
    pub color: Rgb,
    /// Na horizontal da tela (só então dá para escrever por cima).
    pub upright: bool,
    /// Caracteres que a troca aceita.
    pub chars: String,
    /// Por que não dá para trocar: `fontNotEmbedded`, `type3`,
    /// `encoding`, `noUnicode`, `invisible`.
    pub refusal: Option<&'static str>,
}

// ---------------------------------------------------------------- leitura

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Name(Vec<u8>),
    Str(Vec<u8>),
    Arr(Vec<Tok>),
    Other,
}

#[derive(Clone, Debug)]
struct Instr {
    op: Vec<u8>,
    args: Vec<Tok>,
    /// Fluxo e faixa de bytes (do primeiro operando ao fim do operador).
    stream: usize,
    span: (usize, usize),
    /// Posição da instrução no conteúdo original (as trocas mantêm).
    orig: usize,
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' | b'\0')
}

fn is_delim(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

struct Lexer<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Lexer<'_> {
    fn skip(&mut self) {
        while self.pos < self.data.len() {
            let b = self.data[self.pos];
            if is_space(b) {
                self.pos += 1;
            } else if b == b'%' {
                while self.pos < self.data.len() && !matches!(self.data[self.pos], b'\r' | b'\n') {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    fn word(&mut self) -> &[u8] {
        let start = self.pos;
        while self.pos < self.data.len()
            && !is_space(self.data[self.pos])
            && !is_delim(self.data[self.pos])
        {
            self.pos += 1;
        }
        &self.data[start..self.pos]
    }

    fn literal(&mut self) -> Option<Vec<u8>> {
        self.pos += 1;
        let mut out = Vec::new();
        let mut depth = 1;
        while self.pos < self.data.len() {
            let b = self.data[self.pos];
            self.pos += 1;
            match b {
                b'(' => {
                    depth += 1;
                    out.push(b);
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(out);
                    }
                    out.push(b);
                }
                b'\\' => {
                    let e = *self.data.get(self.pos)?;
                    self.pos += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'\r' => {
                            if self.data.get(self.pos) == Some(&b'\n') {
                                self.pos += 1;
                            }
                        }
                        b'\n' => {}
                        b'0'..=b'7' => {
                            let mut v = u32::from(e - b'0');
                            for _ in 0..2 {
                                match self.data.get(self.pos) {
                                    Some(&d @ b'0'..=b'7') => {
                                        v = v * 8 + u32::from(d - b'0');
                                        self.pos += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push((v & 0xFF) as u8);
                        }
                        other => out.push(other),
                    }
                }
                _ => out.push(b),
            }
        }
        None
    }

    fn hex(&mut self) -> Option<Vec<u8>> {
        self.pos += 1;
        let mut digits = Vec::new();
        loop {
            let b = *self.data.get(self.pos)?;
            self.pos += 1;
            match b {
                b'>' => break,
                b'0'..=b'9' => digits.push(b - b'0'),
                b'a'..=b'f' => digits.push(b - b'a' + 10),
                b'A'..=b'F' => digits.push(b - b'A' + 10),
                b if is_space(b) => {}
                _ => return None,
            }
        }
        if digits.len() % 2 == 1 {
            digits.push(0);
        }
        Some(digits.chunks(2).map(|p| p[0] << 4 | p[1]).collect())
    }

    /// Dicionário `<< … >>` (pulado inteiro).
    fn dict(&mut self, depth: usize) -> Option<()> {
        self.pos += 2;
        loop {
            self.skip();
            match self.data.get(self.pos..self.pos + 2) {
                Some(b">>") => {
                    self.pos += 2;
                    return Some(());
                }
                None if self.pos >= self.data.len() => return None,
                _ => {
                    self.value(depth + 1)?;
                }
            }
        }
    }

    /// Um operando; `None` se o fluxo está estragado.
    fn value(&mut self, depth: usize) -> Option<Tok> {
        if depth > MAX_NESTING {
            return None;
        }
        self.skip();
        let b = *self.data.get(self.pos)?;
        Some(match b {
            b'(' => Tok::Str(self.literal()?),
            b'<' if self.data.get(self.pos + 1) == Some(&b'<') => {
                self.dict(depth)?;
                Tok::Other
            }
            b'<' => Tok::Str(self.hex()?),
            b'[' => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.skip();
                    match self.data.get(self.pos)? {
                        b']' => {
                            self.pos += 1;
                            break;
                        }
                        _ => items.push(self.value(depth + 1)?),
                    }
                }
                Tok::Arr(items)
            }
            b'/' => {
                self.pos += 1;
                Tok::Name(unescape_name(self.word()))
            }
            b')' | b'>' | b']' | b'{' | b'}' => return None,
            _ => {
                let w = self.word();
                if w.is_empty() {
                    return None;
                }
                match std::str::from_utf8(w)
                    .ok()
                    .and_then(|s| s.parse::<f64>().ok())
                {
                    Some(n) if n.is_finite() => Tok::Num(n),
                    _ => Tok::Other,
                }
            }
        })
    }
}

/// Instruções de um fluxo (acrescentadas a `out`). `None`: fluxo que não
/// dá para ler com segurança.
fn parse(data: &[u8], stream: usize, out: &mut Vec<Instr>) -> Option<()> {
    let mut lx = Lexer { data, pos: 0 };
    let mut args = Vec::new();
    let mut start = None;
    loop {
        lx.skip();
        if lx.pos >= data.len() {
            return Some(());
        }
        let here = lx.pos;
        let b = data[here];
        let is_operator = !is_delim(b) && {
            let mut end = here;
            while end < data.len() && !is_space(data[end]) && !is_delim(data[end]) {
                end += 1;
            }
            let w = &data[here..end];
            !w.is_empty()
                && !w[0].is_ascii_digit()
                && !matches!(w[0], b'+' | b'-' | b'.')
                && !matches!(w, b"true" | b"false" | b"null")
        };
        if !is_operator {
            start.get_or_insert(here);
            args.push(lx.value(0)?);
            if args.len() > 64 {
                return None;
            }
            continue;
        }
        let op = lx.word().to_vec();
        if op == b"BI" {
            // Imagem embutida: até `ID`, os dados e o `EI` entre espaços.
            let rel = find(&data[lx.pos..], b"ID")?;
            let mut p = lx.pos + rel + 2;
            if p < data.len() && is_space(data[p]) {
                p += 1;
            }
            let mut end = None;
            let mut q = p;
            while q + 2 <= data.len() {
                if &data[q..q + 2] == b"EI"
                    && q > 0
                    && is_space(data[q - 1])
                    && data.get(q + 2).is_none_or(|&c| is_space(c))
                {
                    end = Some(q + 2);
                    break;
                }
                q += 1;
            }
            lx.pos = end?;
        }
        out.push(Instr {
            op,
            args: std::mem::take(&mut args),
            stream,
            span: (start.take().unwrap_or(here), lx.pos),
            orig: out.len(),
        });
        if out.len() > MAX_INSTRUCTIONS {
            return None;
        }
    }
}

/// `ID` entre espaços ou delimitadores (não dentro de um nome).
fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).enumerate().position(|(i, w)| {
        w == needle
            && (i == 0 || is_space(hay[i - 1]) || is_delim(hay[i - 1]))
            && hay.get(i + needle.len()).is_none_or(|&c| is_space(c))
    })
}

/// Nome com `#xx` decodificado.
fn unescape_name(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'#' {
            let hex = raw
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok());
            if let Some(b) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(raw[i]);
        i += 1;
    }
    out
}

// ---------------------------------------------------------------- fontes

#[derive(Debug)]
struct Font {
    two_byte: bool,
    widths: HashMap<u32, f32>,
    default_width: f32,
    to_unicode: HashMap<u32, String>,
    refusal: Option<&'static str>,
}

impl Font {
    fn width(&self, code: u32) -> f32 {
        self.widths
            .get(&code)
            .copied()
            .unwrap_or(self.default_width)
    }

    fn codes(&self, bytes: &[u8]) -> Vec<u32> {
        if self.two_byte {
            bytes
                .chunks(2)
                .map(|c| u32::from(c[0]) << 8 | u32::from(*c.get(1).unwrap_or(&0)))
                .collect()
        } else {
            bytes.iter().map(|&b| u32::from(b)).collect()
        }
    }
}

fn get<'a>(inc: &'a IncrementalDocument, d: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    d.get(key).ok().and_then(|o| resolve(inc, o))
}

fn num(o: &Object) -> Option<f32> {
    match o {
        Object::Integer(i) => Some(*i as f32),
        Object::Real(r) => Some(*r),
        _ => None,
    }
}

/// Dados do fluxo sem compressão, até `MAX_CONTENT` (descomprime com o teto
/// já valendo: uma bomba de compressão para no teto). Só `FlateDecode`.
fn stream_data(inc: &IncrementalDocument, o: &Object) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let s = resolve(inc, o)?.as_stream().ok()?;
    let filter = match s.dict.get(b"Filter").ok().and_then(|f| resolve(inc, f)) {
        None => None,
        Some(Object::Name(n)) => Some(n.as_slice()),
        Some(Object::Array(a)) if a.len() == 1 => a[0].as_name().ok(),
        Some(_) => return None,
    };
    if s.dict.has(b"DecodeParms") {
        return None;
    }
    let data = match filter {
        None => s.content.clone(),
        Some(b"FlateDecode") => {
            let mut out = Vec::new();
            flate2::read::ZlibDecoder::new(s.content.as_slice())
                .take(MAX_CONTENT as u64 + 1)
                .read_to_end(&mut out)
                .ok()?;
            out
        }
        Some(_) => return None,
    };
    (data.len() <= MAX_CONTENT).then_some(data)
}

fn load_font(inc: &IncrementalDocument, dict: &Dictionary) -> Font {
    let subtype = get(inc, dict, b"Subtype")
        .and_then(|s| s.as_name().ok())
        .unwrap_or(b"");
    let mut font = Font {
        two_byte: false,
        widths: HashMap::new(),
        default_width: 500.0,
        to_unicode: HashMap::new(),
        refusal: None,
    };
    let descriptor = if subtype == b"Type0" {
        font.two_byte = true;
        font.default_width = 1000.0;
        let enc = get(inc, dict, b"Encoding").and_then(|e| e.as_name().ok());
        if enc != Some(b"Identity-H".as_slice()) {
            font.refusal = Some("encoding");
        }
        let desc = get(inc, dict, b"DescendantFonts")
            .and_then(|a| a.as_array().ok())
            .and_then(|a| a.first())
            .and_then(|d| resolve(inc, d))
            .and_then(|d| d.as_dict().ok());
        if let Some(desc) = desc {
            if let Some(dw) = get(inc, desc, b"DW").and_then(num) {
                font.default_width = dw;
            }
            if let Some(w) = get(inc, desc, b"W").and_then(|w| w.as_array().ok()) {
                cid_widths(inc, w, &mut font.widths);
            }
        }
        desc.and_then(|d| get(inc, d, b"FontDescriptor"))
    } else {
        if subtype == b"Type3" {
            font.refusal = Some("type3");
        }
        let first = get(inc, dict, b"FirstChar").and_then(num).unwrap_or(0.0) as u32;
        if let Some(w) = get(inc, dict, b"Widths").and_then(|w| w.as_array().ok()) {
            for (i, v) in w.iter().take(256).enumerate() {
                if let (Some(v), Some(c)) =
                    (resolve(inc, v).and_then(num), first.checked_add(i as u32))
                {
                    font.widths.insert(c, v);
                }
            }
        } else {
            // Fonte padrão sem larguras: as da Helvetica bastam para a caixa.
            for b in 0..=255u8 {
                font.widths.insert(u32::from(b), font::code_width(b));
            }
        }
        simple_encoding(inc, dict, &mut font.to_unicode);
        get(inc, dict, b"FontDescriptor")
    };
    let embedded = descriptor
        .and_then(|d| d.as_dict().ok())
        .is_some_and(|d| d.has(b"FontFile") || d.has(b"FontFile2") || d.has(b"FontFile3"));
    let simple_unknown =
        !font.two_byte && !dict.has(b"Encoding") && !dict.has(b"ToUnicode") && embedded;
    if simple_unknown {
        // Subconjunto embutido com códigos próprios: o ASCII seria chute.
        font.to_unicode.clear();
    }
    if let Some(cmap) = dict
        .get(b"ToUnicode")
        .ok()
        .and_then(|c| stream_data(inc, c))
    {
        // O `/ToUnicode` vale por cima da codificação.
        parse_cmap(&cmap, font.two_byte, &mut font.to_unicode);
    }
    if font.refusal.is_none() && !embedded {
        font.refusal = Some("fontNotEmbedded");
    }
    font
}

fn cid_widths(inc: &IncrementalDocument, w: &[Object], out: &mut HashMap<u32, f32>) {
    let mut i = 0;
    let mut steps = 0usize;
    while i < w.len() && out.len() < MAX_CMAP && steps < MAX_CMAP_STEPS {
        let Some(first) = resolve(inc, &w[i]).and_then(num) else {
            return;
        };
        match w.get(i + 1).and_then(|o| resolve(inc, o)) {
            Some(Object::Array(list)) => {
                for (k, v) in list.iter().take(MAX_CMAP).enumerate() {
                    steps += 1;
                    if steps > MAX_CMAP_STEPS {
                        return;
                    }
                    let Some(c) = (first as u32).checked_add(k as u32) else {
                        return;
                    };
                    if let Some(v) = resolve(inc, v).and_then(num) {
                        out.insert(c, v);
                    }
                }
                i += 2;
            }
            Some(last) => {
                let (Some(last), Some(v)) = (
                    num(last),
                    w.get(i + 2).and_then(|o| resolve(inc, o)).and_then(num),
                ) else {
                    return;
                };
                let (a, b) = (first as u32, last as u32);
                for c in a..=b.min(a.saturating_add(MAX_CMAP as u32)) {
                    steps += 1;
                    if steps > MAX_CMAP_STEPS {
                        return;
                    }
                    out.insert(c, v);
                }
                i += 3;
            }
            None => return,
        }
    }
}

/// Codificação de fonte simples: base (WinAnsi; as outras, só ASCII) e
/// `/Differences` com nomes de glifo conhecidos.
fn simple_encoding(inc: &IncrementalDocument, dict: &Dictionary, out: &mut HashMap<u32, String>) {
    let enc = get(inc, dict, b"Encoding");
    let (base, diffs) = match enc {
        Some(Object::Name(n)) => (Some(n.as_slice()), None),
        Some(Object::Dictionary(d)) => (
            get(inc, d, b"BaseEncoding").and_then(|b| b.as_name().ok()),
            get(inc, d, b"Differences").and_then(|a| a.as_array().ok()),
        ),
        _ => (None, None),
    };
    for b in 0..=255u8 {
        let c = match base {
            Some(b"WinAnsiEncoding") => font::decode_byte(b),
            _ if (0x20..0x7F).contains(&b) && b != b'\'' && b != b'`' => Some(char::from(b)),
            _ => None,
        };
        if let Some(c) = c {
            out.insert(u32::from(b), c.to_string());
        }
    }
    if let Some(diffs) = diffs {
        let mut code = 0u32;
        for d in diffs {
            match resolve(inc, d) {
                Some(Object::Integer(n)) => code = (*n).clamp(0, 255) as u32,
                Some(Object::Name(name)) => {
                    match glyph_unicode(name) {
                        Some(s) => out.insert(code, s),
                        None => out.remove(&code),
                    };
                    code += 1;
                }
                _ => {}
            }
        }
    }
}

/// Unicode de um nome de glifo: `uniXXXX`, `uXXXX`, uma letra ou dígito e
/// os nomes comuns do ASCII e das ligaduras.
fn glyph_unicode(name: &[u8]) -> Option<String> {
    let name = std::str::from_utf8(name).ok()?;
    let base = name.split('.').next()?;
    if base.len() == 1 && base.as_bytes()[0].is_ascii_alphanumeric() {
        return Some(base.to_string());
    }
    let hex = |h: &str| u32::from_str_radix(h, 16).ok().and_then(char::from_u32);
    if let Some(h) = base.strip_prefix("uni") {
        if h.len() == 4 {
            return hex(h).map(String::from);
        }
    }
    if let Some(h) = base.strip_prefix('u') {
        if (4..=6).contains(&h.len()) {
            return hex(h).map(String::from);
        }
    }
    const NAMES: &[(&str, &str)] = &[
        ("space", " "),
        ("exclam", "!"),
        ("quotedbl", "\""),
        ("numbersign", "#"),
        ("dollar", "$"),
        ("percent", "%"),
        ("ampersand", "&"),
        ("quotesingle", "'"),
        ("quoteright", "\u{2019}"),
        ("quoteleft", "\u{2018}"),
        ("parenleft", "("),
        ("parenright", ")"),
        ("asterisk", "*"),
        ("plus", "+"),
        ("comma", ","),
        ("hyphen", "-"),
        ("period", "."),
        ("slash", "/"),
        ("zero", "0"),
        ("one", "1"),
        ("two", "2"),
        ("three", "3"),
        ("four", "4"),
        ("five", "5"),
        ("six", "6"),
        ("seven", "7"),
        ("eight", "8"),
        ("nine", "9"),
        ("colon", ":"),
        ("semicolon", ";"),
        ("less", "<"),
        ("equal", "="),
        ("greater", ">"),
        ("question", "?"),
        ("at", "@"),
        ("bracketleft", "["),
        ("backslash", "\\"),
        ("bracketright", "]"),
        ("underscore", "_"),
        ("braceleft", "{"),
        ("bar", "|"),
        ("braceright", "}"),
        ("endash", "\u{2013}"),
        ("emdash", "\u{2014}"),
        ("bullet", "\u{2022}"),
        ("fi", "fi"),
        ("fl", "fl"),
        ("ff", "ff"),
        ("ffi", "ffi"),
        ("ffl", "ffl"),
    ];
    NAMES
        .iter()
        .find(|(n, _)| *n == base)
        .map(|(_, s)| s.to_string())
}

/// `/ToUnicode`: `bfchar` e `bfrange` (com destino único ou lista).
fn parse_cmap(data: &[u8], two_byte: bool, out: &mut HashMap<u32, String>) {
    let mut lx = Lexer { data, pos: 0 };
    let mut toks: Vec<Tok> = Vec::new();
    let code = |b: &[u8]| -> Option<u32> {
        (b.len() <= 4).then(|| b.iter().fold(0u32, |a, &x| a << 8 | u32::from(x)))
    };
    let text = |b: &[u8]| -> Option<String> {
        let units: Vec<u16> = b
            .chunks(2)
            .map(|c| u16::from(c[0]) << 8 | u16::from(*c.get(1).unwrap_or(&0)))
            .collect();
        String::from_utf16(&units).ok()
    };
    let _ = two_byte;
    let mut steps = 0usize;
    loop {
        lx.skip();
        if lx.pos >= data.len() || out.len() > MAX_CMAP || steps > MAX_CMAP_STEPS {
            return;
        }
        let b = data[lx.pos];
        if b.is_ascii_alphabetic() {
            let w = lx.word().to_vec();
            match w.as_slice() {
                b"endbfchar" => {
                    for pair in toks.chunks(2) {
                        steps += 1;
                        if let [Tok::Str(src), Tok::Str(dst)] = pair {
                            if let (Some(c), Some(t)) = (code(src), text(dst)) {
                                out.insert(c, t);
                            }
                        }
                    }
                    toks.clear();
                }
                b"endbfrange" => {
                    for tri in toks.chunks(3) {
                        if steps > MAX_CMAP_STEPS {
                            break;
                        }
                        steps += 1;
                        let [Tok::Str(lo), Tok::Str(hi), dst] = tri else {
                            continue;
                        };
                        let (Some(lo), Some(hi)) = (code(lo), code(hi)) else {
                            continue;
                        };
                        if hi < lo || hi - lo > MAX_CMAP as u32 {
                            continue;
                        }
                        match dst {
                            Tok::Str(d) => {
                                let Some(start) = text(d) else { continue };
                                let mut chars: Vec<char> = start.chars().collect();
                                for c in lo..=hi {
                                    steps += 1;
                                    if steps > MAX_CMAP_STEPS {
                                        break;
                                    }
                                    out.insert(c, chars.iter().collect());
                                    // Só o último caractere avança.
                                    if let Some(last) = chars.last_mut() {
                                        *last = char::from_u32(*last as u32 + 1).unwrap_or(*last);
                                    }
                                }
                            }
                            Tok::Arr(list) => {
                                for (k, d) in list.iter().enumerate() {
                                    steps += 1;
                                    let Some(c) = lo.checked_add(k as u32) else {
                                        break;
                                    };
                                    if let Tok::Str(d) = d {
                                        if let Some(t) = text(d) {
                                            out.insert(c, t);
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    toks.clear();
                }
                _ => toks.clear(),
            }
        } else {
            match lx.value(0) {
                Some(t) => toks.push(t),
                None => return,
            }
        }
    }
}

// ---------------------------------------------------------------- leitura da página

#[derive(Clone)]
struct GState {
    ctm: Matrix,
    fill: Rgb,
    fill_space: u8, // 1 cinza, 3 rgb, 4 cmyk, 0 outro
    font: Option<Vec<u8>>,
    size: f64,
    char_space: f64,
    word_space: f64,
    scale: f64,
    leading: f64,
    rise: f64,
    render: i64,
}

impl Default for GState {
    fn default() -> GState {
        GState {
            ctm: Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
            fill: Rgb {
                r: 0.0,
                g: 0.0,
                b: 0.0,
            },
            fill_space: 1,
            font: None,
            size: 0.0,
            char_space: 0.0,
            word_space: 0.0,
            scale: 1.0,
            leading: 0.0,
            rise: 0.0,
            render: 0,
        }
    }
}

fn mul(a: &Matrix, b: &Matrix) -> Matrix {
    let [a0, a1, a2, a3, a4, a5] = a.0;
    let [b0, b1, b2, b3, b4, b5] = b.0;
    Matrix([
        a0 * b0 + a1 * b2,
        a0 * b1 + a1 * b3,
        a2 * b0 + a3 * b2,
        a2 * b1 + a3 * b3,
        a4 * b0 + a5 * b2 + b4,
        a4 * b1 + a5 * b3 + b5,
    ])
}

fn translate(x: f64, y: f64) -> Matrix {
    Matrix([1.0, 0.0, 0.0, 1.0, x, y])
}

/// Um operador que mostra texto, com o que ele desenhou.
#[derive(Clone, Debug)]
struct Shown {
    /// Posição no conteúdo original.
    orig: usize,
    /// Bloco `BT` em que está.
    block: usize,
    font: Vec<u8>,
    size: f64,
    color: Rgb,
    render: i64,
    /// Linha de base: início e fim no espaço do PDF; vetor "para cima"
    /// (o corpo).
    start: (f64, f64),
    end: (f64, f64),
    up: (f64, f64),
    text: String,
    codes: Vec<u32>,
    unknown: bool,
}

struct Page {
    /// Dados de cada fluxo do `/Contents` e a referência dele.
    streams: Vec<(Option<ObjectId>, Vec<u8>)>,
    /// Instruções do original (guardadas só quando há troca).
    original: Option<Vec<Instr>>,
    /// Instruções com as trocas aplicadas.
    instrs: Vec<Instr>,
    fonts: HashMap<Vec<u8>, Font>,
}

fn contents(inc: &IncrementalDocument, page: ObjectId) -> Option<Vec<(Option<ObjectId>, Vec<u8>)>> {
    let dict = object(inc, page)?.as_dict().ok()?;
    let list: Vec<Object> = match dict.get(b"Contents").ok()? {
        Object::Reference(id) => match object(inc, *id)? {
            Object::Array(a) => a.clone(),
            _ => vec![Object::Reference(*id)],
        },
        Object::Array(a) => a.clone(),
        _ => return None,
    };
    let mut out = Vec::new();
    let mut total = 0usize;
    for o in &list {
        let id = o.as_reference().ok();
        let data = stream_data(inc, o)?;
        total += data.len();
        if total > MAX_CONTENT {
            return None;
        }
        out.push((id, data));
    }
    Some(out)
}

fn load_page(inc: &IncrementalDocument, page: ObjectId) -> Result<Page, EditError> {
    let streams = contents(inc, page).ok_or(EditError::Unsupported)?;
    let mut instrs = Vec::new();
    for (i, (_, data)) in streams.iter().enumerate() {
        parse(data, i, &mut instrs).ok_or(EditError::Unsupported)?;
        // `orig` contínuo entre os fluxos.
    }
    for (k, ins) in instrs.iter_mut().enumerate() {
        ins.orig = k;
    }
    let res = page_resources(inc, page);
    let mut fonts = HashMap::new();
    let used: std::collections::HashSet<&[u8]> = instrs
        .iter()
        .filter(|i| i.op == b"Tf")
        .filter_map(|i| match i.args.first() {
            Some(Tok::Name(n)) => Some(n.as_slice()),
            _ => None,
        })
        .collect();
    if let Some(list) = get(inc, &res, b"Font").and_then(|f| f.as_dict().ok()) {
        for (name, f) in list.iter() {
            if !used.contains(name.as_slice()) || fonts.len() >= MAX_FONTS {
                continue;
            }
            if let Some(d) = resolve(inc, f).and_then(|d| d.as_dict().ok()) {
                fonts.insert(name.clone(), load_font(inc, d));
            }
        }
    }
    Ok(Page {
        streams,
        original: None,
        instrs,
        fonts,
    })
}

fn nums(args: &[Tok]) -> Vec<f64> {
    args.iter()
        .filter_map(|a| match a {
            Tok::Num(n) => Some(*n),
            _ => None,
        })
        .collect()
}

fn cmyk(c: f64, m: f64, y: f64, k: f64) -> Rgb {
    let f = |v: f64| ((1.0 - v) * (1.0 - k)).clamp(0.0, 1.0) as f32;
    Rgb {
        r: f(c),
        g: f(m),
        b: f(y),
    }
}

fn set_fill(g: &mut GState, v: &[f64]) {
    let c = |x: f64| x.clamp(0.0, 1.0) as f32;
    match (g.fill_space, v) {
        (1, [x]) => {
            g.fill = Rgb {
                r: c(*x),
                g: c(*x),
                b: c(*x),
            }
        }
        (3, [r, gg, b]) => {
            g.fill = Rgb {
                r: c(*r),
                g: c(*gg),
                b: c(*b),
            }
        }
        (4, [cc, m, y, k]) => g.fill = cmyk(*cc, *m, *y, *k),
        _ => {}
    }
}

/// Segue o conteúdo e devolve o que cada operador de texto mostrou, com a
/// indicação de instrução "solta" (que quebra o trecho).
fn interpret(page: &Page) -> Vec<(Shown, bool)> {
    let mut out: Vec<(Shown, bool)> = Vec::new();
    let mut stack: Vec<GState> = Vec::new();
    let mut g = GState::default();
    let mut tm = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let mut tlm = tm;
    let mut block = 0usize;
    // Algo que não é texto aconteceu desde o último texto mostrado.
    let mut broke = true;
    for ins in &page.instrs {
        let v = nums(&ins.args);
        match ins.op.as_slice() {
            b"q" => {
                if stack.len() < 256 {
                    stack.push(g.clone());
                }
            }
            b"Q" => {
                if let Some(s) = stack.pop() {
                    g = s;
                }
                broke = true;
            }
            b"cm" if v.len() == 6 => {
                g.ctm = mul(&Matrix([v[0], v[1], v[2], v[3], v[4], v[5]]), &g.ctm);
                broke = true;
            }
            b"g" => {
                g.fill_space = 1;
                set_fill(&mut g, &v);
                broke = true;
            }
            b"rg" => {
                g.fill_space = 3;
                set_fill(&mut g, &v);
                broke = true;
            }
            b"k" => {
                g.fill_space = 4;
                set_fill(&mut g, &v);
                broke = true;
            }
            b"cs" => {
                g.fill_space = match ins.args.first() {
                    Some(Tok::Name(n)) if n == b"DeviceGray" => 1,
                    Some(Tok::Name(n)) if n == b"DeviceRGB" => 3,
                    Some(Tok::Name(n)) if n == b"DeviceCMYK" => 4,
                    _ => 0,
                };
                g.fill = Rgb {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                };
                broke = true;
            }
            b"sc" | b"scn" => {
                set_fill(&mut g, &v);
                broke = true;
            }
            b"BT" => {
                tm = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
                tlm = tm;
                block += 1;
                broke = true;
            }
            b"ET" => broke = true,
            b"Tf" => {
                if let (Some(Tok::Name(n)), Some(s)) = (ins.args.first(), v.first()) {
                    g.font = Some(n.clone());
                    g.size = *s;
                }
            }
            b"Tc" if v.len() == 1 => g.char_space = v[0],
            b"Tw" if v.len() == 1 => g.word_space = v[0],
            b"Tz" if v.len() == 1 => g.scale = v[0] / 100.0,
            b"TL" if v.len() == 1 => g.leading = v[0],
            b"Ts" if v.len() == 1 => g.rise = v[0],
            b"Tr" if v.len() == 1 => g.render = v[0] as i64,
            b"Td" if v.len() == 2 => {
                tlm = mul(&translate(v[0], v[1]), &tlm);
                tm = tlm;
            }
            b"TD" if v.len() == 2 => {
                g.leading = -v[1];
                tlm = mul(&translate(v[0], v[1]), &tlm);
                tm = tlm;
            }
            b"Tm" if v.len() == 6 => {
                tlm = Matrix([v[0], v[1], v[2], v[3], v[4], v[5]]);
                tm = tlm;
            }
            b"T*" => {
                tlm = mul(&translate(0.0, -g.leading), &tlm);
                tm = tlm;
            }
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                if ins.op == b"'" || ins.op == b"\"" {
                    if ins.op == b"\"" && v.len() >= 2 {
                        g.word_space = v[0];
                        g.char_space = v[1];
                    }
                    tlm = mul(&translate(0.0, -g.leading), &tlm);
                    tm = tlm;
                }
                let Some(name) = g.font.clone() else {
                    continue;
                };
                let Some(font) = page.fonts.get(&name) else {
                    continue;
                };
                let parts: Vec<Tok> = match ins.op.as_slice() {
                    b"TJ" => match ins.args.first() {
                        Some(Tok::Arr(a)) => a.clone(),
                        _ => continue,
                    },
                    _ => match ins.args.last() {
                        Some(t @ Tok::Str(_)) => vec![t.clone()],
                        _ => continue,
                    },
                };
                let start_tm = tm;
                let trm = |tm: &Matrix| mul(tm, &g.ctm);
                let m0 = trm(&start_tm);
                let mut x = 0.0f64;
                let mut text = String::new();
                let mut codes = Vec::new();
                let mut unknown = false;
                for p in &parts {
                    match p {
                        Tok::Str(bytes) => {
                            for code in font.codes(bytes) {
                                let w = f64::from(font.width(code)) / 1000.0;
                                let space = if !font.two_byte && code == 32 {
                                    g.word_space
                                } else {
                                    0.0
                                };
                                x += (w * g.size + g.char_space + space) * g.scale;
                                codes.push(code);
                                match font.to_unicode.get(&code) {
                                    Some(s) => text.push_str(s),
                                    None => {
                                        unknown = true;
                                        text.push('\u{FFFD}');
                                    }
                                }
                            }
                        }
                        Tok::Num(n) => {
                            let adv = -n / 1000.0 * g.size * g.scale;
                            // Recuo grande no `TJ`: um espaço entre palavras.
                            if -n > 180.0 && !text.ends_with(' ') && !text.is_empty() {
                                text.push(' ');
                            }
                            x += adv;
                        }
                        _ => {}
                    }
                }
                tm = mul(&translate(x, 0.0), &tm);
                let start = m0.apply(0.0, g.rise);
                let end = m0.apply(x, g.rise);
                let up = m0.apply_vec(0.0, g.size);
                out.push((
                    Shown {
                        orig: ins.orig,
                        block,
                        font: name,
                        size: g.size,
                        color: g.fill,
                        render: g.render,
                        start,
                        end,
                        up,
                        text,
                        codes,
                        unknown,
                    },
                    broke,
                ));
                broke = false;
            }
            b"Do" | b"re" | b"m" | b"l" | b"c" | b"v" | b"y" | b"h" | b"f" | b"F" | b"f*"
            | b"S" | b"s" | b"B" | b"B*" | b"b" | b"b*" | b"n" | b"BI" | b"sh" | b"gs" => {
                broke = true;
            }
            _ => {}
        }
    }
    out
}

/// Junta os operadores de uma mesma linha.
fn group(shown: &[(Shown, bool)]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (k, (s, broke)) in shown.iter().enumerate() {
        let joins = !broke
            && groups.last().is_some_and(|g| {
                let p = &shown[*g.last().unwrap()].0;
                let len = |v: (f64, f64)| v.0.hypot(v.1);
                let h = len(p.up).max(1e-6);
                let dir = (p.end.0 - p.start.0, p.end.1 - p.start.1);
                let dl = len(dir);
                // Distância de `s.start` à linha de base de `p` e avanço ao
                // longo dela.
                let (vx, vy) = (s.start.0 - p.end.0, s.start.1 - p.end.1);
                let (along, across) = if dl > 1e-9 {
                    (
                        (vx * dir.0 + vy * dir.1) / dl,
                        (vx * dir.1 - vy * dir.0).abs() / dl,
                    )
                } else {
                    (len((vx, vy)), 0.0)
                };
                p.block == s.block
                    && p.font == s.font
                    && (p.size - s.size).abs() < 1e-6
                    && p.color == s.color
                    && p.render == s.render
                    && across < 0.2 * h
                    && along > -0.5 * h
                    && along < 0.6 * h
            });
        if joins {
            groups.last_mut().unwrap().push(k);
        } else {
            groups.push(vec![k]);
        }
    }
    groups
}

/// Caracteres que cada fonte já desenha na página: caractere → código.
fn available(page: &Page, shown: &[(Shown, bool)]) -> HashMap<Vec<u8>, BTreeMap<char, u32>> {
    let mut out: HashMap<Vec<u8>, BTreeMap<char, u32>> = HashMap::new();
    for (s, _) in shown {
        let Some(font) = page.fonts.get(&s.font) else {
            continue;
        };
        let map = out.entry(s.font.clone()).or_default();
        for &code in &s.codes {
            if let Some(t) = font.to_unicode.get(&code) {
                let mut it = t.chars();
                if let (Some(c), None) = (it.next(), it.next()) {
                    if !c.is_control() {
                        map.entry(c).or_insert(code);
                    }
                }
            }
        }
    }
    out
}

struct Listing {
    page: Page,
    shown: Vec<(Shown, bool)>,
    groups: Vec<Vec<usize>>,
    chars: HashMap<Vec<u8>, BTreeMap<char, u32>>,
}

fn list(page: Page) -> Listing {
    let shown = interpret(&page);
    let groups = group(&shown);
    let chars = available(&page, &shown);
    Listing {
        page,
        shown,
        groups,
        chars,
    }
}

impl Listing {
    fn refusal(&self, g: &[usize]) -> Option<&'static str> {
        let first = &self.shown[g[0]].0;
        let font = self.page.fonts.get(&first.font)?;
        if let Some(r) = font.refusal {
            return Some(r);
        }
        if first.render == 3 || first.render == 7 {
            return Some("invisible");
        }
        if g.iter().any(|&k| self.shown[k].0.unknown) {
            return Some("noUnicode");
        }
        None
    }

    fn run(&self, g: &[usize], space: &PageSpace) -> TextRun {
        let first = &self.shown[g[0]].0;
        let mut text = String::new();
        let mut prev: Option<&Shown> = None;
        let mut corners = Vec::new();
        for &k in g {
            let s = &self.shown[k].0;
            if let Some(p) = prev {
                let h = p.up.0.hypot(p.up.1);
                let gap = (s.start.0 - p.end.0).hypot(s.start.1 - p.end.1);
                if gap > 0.2 * h && !text.ends_with(' ') && !s.text.starts_with(' ') {
                    text.push(' ');
                }
            }
            text.push_str(&s.text);
            for (base, k) in [
                (s.start, 0.8),
                (s.end, 0.8),
                (s.start, -0.25),
                (s.end, -0.25),
            ] {
                corners.push((base.0 + s.up.0 * k, base.1 + s.up.1 * k));
            }
            prev = Some(s);
        }
        let d = space.display();
        let screen: Vec<(f64, f64)> = corners.iter().map(|&(x, y)| d.apply(x, y)).collect();
        let b = super::geom::bbox(&screen, 0.0);
        let up = d.apply_vec(first.up.0, first.up.1);
        let size = up.0.hypot(up.1);
        let last = &self.shown[*g.last().unwrap()].0;
        let (s0, s1) = (
            d.apply(first.start.0, first.start.1),
            d.apply(last.end.0, last.end.1),
        );
        let upright = up.1 < 0.0 && up.0.abs() < 0.02 * size && (s1.0 >= s0.0 - 0.01);
        let chars = self
            .chars
            .get(&first.font)
            .map(|m| m.keys().take(4_096).collect())
            .unwrap_or_default();
        TextRun {
            index: first.orig,
            text: text.trim_end().to_string(),
            rect: [b[0] as f32, b[1] as f32, b[2] as f32, b[3] as f32],
            at: Point {
                x: s0.0 as f32,
                y: (s0.1 - size * f64::from(font::ASCENT)) as f32,
            },
            size: size as f32,
            color: first.color,
            upright,
            chars,
            refusal: self.refusal(g),
        }
    }
}

/// Corpo novo de cada instrução trocada, pela posição no original.
type Bodies = BTreeMap<usize, Vec<u8>>;

impl Page {
    /// Refaz a lista de instruções com os corpos trocados.
    fn materialize(&mut self, bodies: &Bodies) {
        let original = self.original.get_or_insert_with(|| self.instrs.clone());
        let mut out = Vec::with_capacity(original.len());
        for ins in original.iter() {
            match bodies.get(&ins.orig) {
                Some(body) => {
                    let mut extra = Vec::new();
                    // Corpo montado por nós: sempre lê.
                    let _ = parse(body, ins.stream, &mut extra);
                    for e in extra {
                        out.push(Instr {
                            stream: ins.stream,
                            span: ins.span,
                            orig: ins.orig,
                            ..e
                        });
                    }
                }
                None => out.push(ins.clone()),
            }
        }
        self.instrs = out;
    }
}

impl Listing {
    /// Corpos novos para o trecho `run` mostrar `text`.
    fn replacement(&self, run: usize, text: &str) -> Result<Bodies, EditError> {
        let g = self
            .groups
            .iter()
            .find(|g| self.shown[g[0]].0.orig == run)
            .ok_or(EditError::Invalid("text run"))?;
        if let Some(r) = self.refusal(g) {
            return Err(EditError::TextLocked(r));
        }
        let first = &self.shown[g[0]].0;
        let font = &self.page.fonts[&first.font];
        let chars = self.chars.get(&first.font).cloned().unwrap_or_default();
        // Texto em pedaços de códigos; espaço sem glifo vira avanço de um
        // terço do corpo.
        let mut parts: Vec<Tok> = Vec::new();
        let mut cur: Vec<u8> = Vec::new();
        for c in text.chars() {
            let c = if c == '\t' { ' ' } else { c };
            match chars.get(&c) {
                Some(&code) => {
                    if font.two_byte {
                        cur.extend_from_slice(&[(code >> 8) as u8, code as u8]);
                    } else {
                        cur.push(code as u8);
                    }
                }
                None if c == ' ' => {
                    if !cur.is_empty() {
                        parts.push(Tok::Str(std::mem::take(&mut cur)));
                    }
                    parts.push(Tok::Num(-333.0));
                }
                None => return Err(EditError::Charset(c)),
            }
        }
        if !cur.is_empty() {
            parts.push(Tok::Str(cur));
        }
        let mut bodies = Bodies::new();
        let mut content = Some(parts);
        for &k in g {
            let orig = self.shown[k].0.orig;
            if bodies.contains_key(&orig) {
                continue;
            }
            let ins = self
                .page
                .original
                .as_ref()
                .and_then(|o| o.get(orig))
                .or_else(|| self.page.instrs.iter().find(|i| i.orig == orig))
                .ok_or(EditError::Invalid("text run"))?;
            let shown = Tok::Arr(content.take().unwrap_or_default());
            let body = match ins.op.as_slice() {
                b"'" | b"\"" => {
                    // Mudam de linha: ficam (operandos do `"` mantidos), sem
                    // texto, com o `TJ` logo depois.
                    let mut args = ins.args.clone();
                    if let Some(last) = args.last_mut() {
                        *last = Tok::Str(Vec::new());
                    }
                    let mut body = serialize(&ins.op, &args);
                    body.push(b' ');
                    body.extend_from_slice(&serialize(b"TJ", &[shown]));
                    body
                }
                _ => serialize(b"TJ", &[shown]),
            };
            bodies.insert(orig, body);
        }
        Ok(bodies)
    }
}

/// Aplica as trocas em ordem; devolve a página com os corpos de todas.
fn replaced(
    inc: &IncrementalDocument,
    page: ObjectId,
    replaces: &[(usize, &str)],
) -> Result<(Listing, Bodies), EditError> {
    let mut p = load_page(inc, page)?;
    let mut bodies = Bodies::new();
    for &(run, text) in replaces {
        let l = list(p);
        bodies.extend(l.replacement(run, text)?);
        p = l.page;
        p.materialize(&bodies);
    }
    Ok((list(p), bodies))
}

/// Trechos de texto da página `page` com as trocas da lista já aplicadas.
pub(crate) fn runs(
    inc: &IncrementalDocument,
    page: ObjectId,
    space: &PageSpace,
    replaces: &[(usize, &str)],
) -> Result<Vec<TextRun>, EditError> {
    let (l, _) = replaced(inc, page, replaces)?;
    Ok(l.groups
        .iter()
        .filter(|g| !g.iter().all(|&k| l.shown[k].0.text.trim().is_empty()))
        .take(MAX_RUNS)
        .map(|g| l.run(g, space))
        .collect())
}

fn serialize(op: &[u8], args: &[Tok]) -> Vec<u8> {
    let mut out = Vec::new();
    for a in args {
        tok_bytes(a, &mut out);
        out.push(b' ');
    }
    out.extend_from_slice(op);
    out
}

fn tok_bytes(t: &Tok, out: &mut Vec<u8>) {
    match t {
        Tok::Num(n) => out.extend_from_slice(super::annot::num(*n).as_bytes()),
        Tok::Name(n) => {
            out.push(b'/');
            for &b in n {
                if b.is_ascii_graphic() && !is_delim(b) && b != b'#' {
                    out.push(b);
                } else {
                    out.extend_from_slice(format!("#{b:02X}").as_bytes());
                }
            }
        }
        Tok::Str(s) => {
            out.push(b'<');
            for b in s {
                out.extend_from_slice(format!("{b:02X}").as_bytes());
            }
            out.push(b'>');
        }
        Tok::Arr(items) => {
            out.push(b'[');
            for (i, it) in items.iter().enumerate() {
                if i > 0 {
                    out.push(b' ');
                }
                tok_bytes(it, out);
            }
            out.push(b']');
        }
        Tok::Other => out.extend_from_slice(b"null"),
    }
}

/// Monta o `/Contents` novo da página com as trocas, na ordem da lista.
/// Só os fluxos que mudaram viram objetos novos; o resto dos bytes fica.
pub(crate) fn rewrite(
    inc: &mut IncrementalDocument,
    page: ObjectId,
    replaces: &[(usize, &str)],
) -> Result<Vec<Object>, EditError> {
    let (l, bodies) = replaced(inc, page, replaces)?;
    let mut p = l.page;
    let original = match p.original.take() {
        Some(o) => o,
        None => std::mem::take(&mut p.instrs),
    };
    let mut list: Vec<Object> = Vec::new();
    for (k, (id, data)) in p.streams.iter().enumerate() {
        let mine: Vec<(&usize, &Vec<u8>)> = bodies
            .iter()
            .filter(|(i, _)| original[**i].stream == k)
            .collect();
        if mine.is_empty() {
            list.push(Object::Reference(id.ok_or(EditError::Unsupported)?));
            continue;
        }
        let mut out = Vec::with_capacity(data.len() + 256);
        let mut at = 0;
        for (i, body) in mine {
            let (s, e) = original[*i].span;
            out.extend_from_slice(&data[at..s]);
            out.extend_from_slice(body);
            at = e;
        }
        out.extend_from_slice(&data[at..]);
        let mut s = Stream::new(Dictionary::new(), out);
        let _ = s.compress();
        list.push(Object::Reference(add(inc, s)?));
    }
    Ok(list)
}

/// Cor de fundo em volta de cada retângulo (tela), na imagem da página em
/// escala 1: a mais comum num anel de 2 pontos por fora.
pub fn backgrounds(pixels: &crate::Rendered, rects: &[[f32; 4]]) -> Vec<Rgb> {
    rects
        .iter()
        .map(|r| {
            let mut counts: HashMap<(u8, u8, u8), (u32, [u32; 3])> = HashMap::new();
            let (w, h) = (i64::from(pixels.width), i64::from(pixels.height));
            if w == 0 || h == 0 || !r.iter().all(|v| v.is_finite()) {
                return Rgb {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                };
            }
            let clamp = |v: f32, max: i64| (v as i64).clamp(0, max - 1);
            let (x0, y0) = (
                clamp((r[0] - 2.0).floor(), w),
                clamp((r[1] - 2.0).floor(), h),
            );
            let (x1, y1) = (clamp((r[2] + 2.0).ceil(), w), clamp((r[3] + 2.0).ceil(), h));
            let mut take = |x: i64, y: i64| {
                if x < 0 || y < 0 || x >= w || y >= h {
                    return;
                }
                let i = ((y * w + x) * 4) as usize;
                let px = &pixels.rgba[i..i + 3];
                let e = counts
                    .entry((px[0] >> 4, px[1] >> 4, px[2] >> 4))
                    .or_insert((0, [0; 3]));
                e.0 += 1;
                for c in 0..3 {
                    e.1[c] += u32::from(px[c]);
                }
            };
            for x in x0..=x1 {
                for y in [y0, y0 + 1, y1 - 1, y1] {
                    take(x, y);
                }
            }
            for y in y0..=y1 {
                for x in [x0, x0 + 1, x1 - 1, x1] {
                    take(x, y);
                }
            }
            counts
                .values()
                .max_by_key(|(n, _)| *n)
                .map(|(n, sum)| Rgb {
                    r: sum[0] as f32 / *n as f32 / 255.0,
                    g: sum[1] as f32 / *n as f32 / 255.0,
                    b: sum[2] as f32 / *n as f32 / 255.0,
                })
                .unwrap_or(Rgb {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_operators_with_spans() {
        let data =
            b"BT /F1 12 Tf 10 20 Td (a\\)b) Tj [<0041> -200 (c)] TJ ET % fim\nq 1 0 0 1 0 0 cm Q";
        let mut out = Vec::new();
        parse(data, 0, &mut out).unwrap();
        let ops: Vec<&[u8]> = out.iter().map(|i| i.op.as_slice()).collect();
        assert_eq!(
            ops,
            [
                &b"BT"[..],
                b"Tf",
                b"Td",
                b"Tj",
                b"TJ",
                b"ET",
                b"q",
                b"cm",
                b"Q"
            ]
        );
        let tj = &out[3];
        assert_eq!(tj.args, vec![Tok::Str(b"a)b".to_vec())]);
        assert_eq!(&data[tj.span.0..tj.span.1], b"(a\\)b) Tj");
    }

    #[test]
    fn skips_inline_images_and_refuses_garbage() {
        let data = b"q BI /W 2 /H 1 /BPC 8 /CS /G ID \x00EI\x01 EI Q";
        let mut out = Vec::new();
        parse(data, 0, &mut out).unwrap();
        let ops: Vec<&[u8]> = out.iter().map(|i| i.op.as_slice()).collect();
        assert_eq!(ops, [&b"q"[..], b"BI", b"Q"]);
        assert!(parse(b"(sem fim", 0, &mut Vec::new()).is_none());
        assert!(parse(b"] Tj", 0, &mut Vec::new()).is_none());
    }

    #[test]
    fn cmap_reads_chars_and_ranges() {
        let cmap = b"2 beginbfchar <0001> <0041> <0002> <00660069> endbfchar
            1 beginbfrange <0010> <0012> <0061> endbfrange
            1 beginbfrange <0020> <0021> [<03A9> <0416>] endbfrange";
        let mut out = HashMap::new();
        parse_cmap(cmap, true, &mut out);
        assert_eq!(out[&1], "A");
        assert_eq!(out[&2], "fi");
        assert_eq!(out[&0x12], "c");
        assert_eq!(out[&0x21], "Ж");
    }

    fn page_of(content: &[u8]) -> Page {
        let mut instrs = Vec::new();
        parse(content, 0, &mut instrs).unwrap();
        let mut fonts = HashMap::new();
        fonts.insert(
            b"F1".to_vec(),
            Font {
                two_byte: false,
                widths: HashMap::new(),
                default_width: 500.0,
                to_unicode: [(0x61, "a"), (0x62, "b"), (0x63, "c")]
                    .into_iter()
                    .map(|(c, s)| (c, s.to_string()))
                    .collect(),
                refusal: None,
            },
        );
        Page {
            streams: vec![(None, content.to_vec())],
            original: None,
            instrs,
            fonts,
        }
    }

    #[test]
    fn quote_keeps_the_line_change_and_spaces_become_gaps() {
        let l = list(page_of(b"BT /F1 10 Tf 12 TL 0 100 Td (ab) Tj (c) ' ET"));
        // Duas linhas: dois trechos.
        assert_eq!(l.groups.len(), 2);
        let second = l.shown[l.groups[1][0]].0.orig;
        let bodies = l.replacement(second, "b a").unwrap();
        // Sem glifo de espaço na página: avanço no `TJ`.
        assert_eq!(bodies[&second], b"<> ' [<62> -333 <61>] TJ".to_vec());
        assert_eq!(l.replacement(second, "z"), Err(EditError::Charset('z')));
        let start = l.shown[l.groups[1][0]].0.start;
        let mut p = l.page;
        p.materialize(&bodies);
        let again = list(p);
        let texts: Vec<String> = again
            .groups
            .iter()
            .map(|g| g.iter().map(|&k| again.shown[k].0.text.clone()).collect())
            .collect();
        assert_eq!(texts, ["ab", "b a"]);
        // O trecho continua com o mesmo índice e a mesma linha de base.
        assert_eq!(again.shown[again.groups[1][0]].0.orig, second);
        assert_eq!(again.shown[again.groups[1][0]].0.start, start);
    }

    #[test]
    fn words_split_in_one_line_join_and_are_emptied() {
        // Duas palavras em operadores separados, na mesma linha.
        let l = list(page_of(b"BT /F1 10 Tf 0 100 Td (ab) Tj 15 0 Td (c) Tj ET"));
        assert_eq!(l.groups.len(), 1);
        let run = l.shown[0].0.orig;
        let bodies = l.replacement(run, "cab").unwrap();
        let ops: Vec<&Vec<u8>> = bodies.values().collect();
        assert_eq!(ops, [&b"[<636162>] TJ".to_vec(), &b"[] TJ".to_vec()]);
    }

    #[test]
    fn columns_on_one_baseline_stay_apart() {
        // Rótulo e valor a 6 corpos de distância: dois trechos.
        let l = list(page_of(b"BT /F1 10 Tf 0 100 Td (ab) Tj 60 0 Td (c) Tj ET"));
        assert_eq!(l.groups.len(), 2);
    }

    #[test]
    fn names_are_unescaped_and_id_needs_a_word_boundary() {
        let mut out = Vec::new();
        parse(b"/F#31 12 Tf", 0, &mut out).unwrap();
        assert_eq!(out[0].args[0], Tok::Name(b"F1".to_vec()));
        // `ID` dentro de um nome do dicionário da imagem não abre os dados.
        let mut out = Vec::new();
        parse(b"BI /W 1 /H 1 /XID 1 ID \x00 EI Q", 0, &mut out).unwrap();
        let ops: Vec<&[u8]> = out.iter().map(|i| i.op.as_slice()).collect();
        assert_eq!(ops, [&b"BI"[..], b"Q"]);
    }

    #[test]
    fn background_ring_is_clamped_to_the_image() {
        let pixels = crate::Rendered {
            width: 4,
            height: 4,
            rgba: vec![255; 64],
        };
        let t = std::time::Instant::now();
        let bg = backgrounds(
            &pixels,
            &[[-1e30, -1e30, 1e30, 1e30], [f32::NAN, 0.0, 1.0, 1.0]],
        );
        assert!(t.elapsed().as_secs() < 1);
        assert_eq!(bg.len(), 2);
        assert!(bg.iter().all(|c| c.r > 0.99));
    }

    #[test]
    fn glyph_names() {
        assert_eq!(glyph_unicode(b"a").as_deref(), Some("a"));
        assert_eq!(glyph_unicode(b"uni00E9").as_deref(), Some("é"));
        assert_eq!(glyph_unicode(b"comma").as_deref(), Some(","));
        assert_eq!(glyph_unicode(b"A.sc").as_deref(), Some("A"));
        assert_eq!(glyph_unicode(b"weird"), None);
    }
}
