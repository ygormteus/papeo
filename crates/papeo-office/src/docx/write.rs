//! Gravação por recorte do `.docx` (spec 50, etapa 2; R7–R9, R11, R14).
//!
//! O corpo é remontado a partir do XML original: blocos mantidos saem
//! copiados byte a byte, com os espaços e marcadores entre eles; blocos
//! reescritos partem do original (`from`) e só trocam o que a edição
//! mudou, com os filhos de `pPr`/`rPr`/`tcPr`/`trPr` na ordem do esquema.
//! As outras partes do pacote saem sem recomprimir; só mudam as que
//! ganham algo (relações, tipos, numeração, estilos, imagens).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Cursor, Write as _};

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::edit::*;
use super::model::*;
use super::props::{PPr, RPr};
use super::styles::TableStyle;
use super::Document;
use crate::error::{corrupt, Error};
use crate::package::{dir_of, rels_name, Package};
use crate::structure::{append_child, tag_with};
use crate::xml::{attr, escape};

const REL_IMAGE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
const REL_NUMBERING: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering";
const CT_NUMBERING: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";
const NS_W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

/// Imagens aceitas para inserir (R9): até 20 MB.
pub const MAX_IMAGE: usize = 20 * 1024 * 1024;

const PPR_ORDER: &[&str] = &[
    "pStyle",
    "keepNext",
    "keepLines",
    "pageBreakBefore",
    "framePr",
    "widowControl",
    "numPr",
    "suppressLineNumbers",
    "pBdr",
    "shd",
    "tabs",
    "suppressAutoHyphens",
    "kinsoku",
    "wordWrap",
    "overflowPunct",
    "topLinePunct",
    "autoSpaceDE",
    "autoSpaceDN",
    "bidi",
    "adjustRightInd",
    "snapToGrid",
    "spacing",
    "ind",
    "contextualSpacing",
    "mirrorIndents",
    "suppressOverlap",
    "jc",
    "textDirection",
    "textAlignment",
    "textboxTightWrap",
    "outlineLvl",
    "divId",
    "cnfStyle",
    "rPr",
    "sectPr",
    "pPrChange",
];

const RPR_ORDER: &[&str] = &[
    "rStyle",
    "rFonts",
    "b",
    "bCs",
    "i",
    "iCs",
    "caps",
    "smallCaps",
    "strike",
    "dstrike",
    "outline",
    "shadow",
    "emboss",
    "imprint",
    "noProof",
    "snapToGrid",
    "vanish",
    "webHidden",
    "color",
    "spacing",
    "w",
    "kern",
    "position",
    "sz",
    "szCs",
    "highlight",
    "u",
    "effect",
    "bdr",
    "shd",
    "fitText",
    "vertAlign",
    "rtl",
    "cs",
    "em",
    "lang",
    "eastAsianLayout",
    "specVanish",
    "oMath",
    "rPrChange",
];

const TCPR_ORDER: &[&str] = &[
    "cnfStyle",
    "tcW",
    "gridSpan",
    "hMerge",
    "vMerge",
    "tcBorders",
    "shd",
    "noWrap",
    "tcMar",
    "textDirection",
    "tcFitText",
    "vAlign",
    "hideMark",
    "headers",
    "cellIns",
    "cellDel",
    "cellMerge",
    "tcPrChange",
];

const TRPR_ORDER: &[&str] = &[
    "cnfStyle",
    "divId",
    "gridBefore",
    "gridAfter",
    "wBefore",
    "wAfter",
    "cantSplit",
    "trHeight",
    "tblHeader",
    "tblCellSpacing",
    "jc",
    "hidden",
    "ins",
    "del",
    "trPrChange",
];

fn bad(msg: impl Into<String>) -> Error {
    Error::BadEdit(msg.into())
}

/// Próximo id de um contador: o valor atual e avança. No limite do `u32`
/// (que pode já estar em uso, pois os contadores partem do maior id + 1
/// saturado) recusa a gravação em vez de repetir ids.
fn bump(counter: &mut u32) -> Result<u32, Error> {
    let id = *counter;
    if id == u32::MAX {
        return Err(bad("ids exhausted"));
    }
    *counter = id + 1;
    Ok(id)
}

/// Tipo e tamanho em pixels de uma imagem que pode ser inserida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageInfo {
    /// Extensão da parte (`png`, `jpeg`, `gif`).
    pub ext: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Reconhece PNG, JPEG e GIF pelo conteúdo (não pela extensão) e lê o
/// tamanho. `None` para qualquer outro formato ou arquivo quebrado.
pub fn image_info(b: &[u8]) -> Option<ImageInfo> {
    let be16 = |i: usize| -> Option<u32> {
        Some(u32::from(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?])))
    };
    let be32 =
        |i: usize| -> Option<u32> { Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?)) };
    let le16 = |i: usize| -> Option<u32> {
        Some(u32::from(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?])))
    };
    let info = if b.starts_with(b"\x89PNG\r\n\x1a\n") && b.get(12..16) == Some(b"IHDR") {
        ImageInfo {
            ext: "png",
            width: be32(16)?,
            height: be32(20)?,
        }
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        ImageInfo {
            ext: "gif",
            width: le16(6)?,
            height: le16(8)?,
        }
    } else if b.starts_with(&[0xFF, 0xD8]) {
        // Segmentos até o SOF (C0–CF, menos C4, C8 e CC).
        let mut i = 2;
        loop {
            while *b.get(i)? == 0xFF && *b.get(i + 1)? == 0xFF {
                i += 1;
            }
            if *b.get(i)? != 0xFF {
                return None;
            }
            let m = *b.get(i + 1)?;
            if matches!(m, 0xD0..=0xD9 | 0x01) {
                i += 2;
                continue;
            }
            let len = be16(i + 2)? as usize;
            if (0xC0..=0xCF).contains(&m) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
                break ImageInfo {
                    ext: "jpeg",
                    width: be16(i + 7)?,
                    height: be16(i + 5)?,
                };
            }
            i += 2 + len;
        }
    } else {
        return None;
    };
    (info.width > 0 && info.height > 0).then_some(info)
}

/// Filhos diretos do elemento no começo de `xml`: nome com prefixo
/// (`w:rPr`, `w14:shadow`) e intervalo.
fn kids(xml: &str) -> Result<Vec<(String, Span)>, Error> {
    let mut rd = Reader::from_str(xml);
    let mut out = Vec::new();
    match rd.read_event().map_err(corrupt)? {
        Event::Start(_) => {}
        _ => return Ok(out),
    }
    loop {
        let at = rd.buffer_position() as usize;
        match rd.read_event().map_err(corrupt)? {
            Event::Start(e) => {
                let name = e.name().as_ref().to_string();
                rd.read_to_end(e.name()).map_err(corrupt)?;
                out.push((name, at..rd.buffer_position() as usize));
            }
            Event::Empty(e) => {
                out.push((
                    e.name().as_ref().to_string(),
                    at..rd.buffer_position() as usize,
                ));
            }
            Event::End(_) | Event::Eof => return Ok(out),
            _ => {}
        }
    }
}

/// O filho `{p}{local}` do elemento no começo de `xml`.
fn kid<'x>(xml: &'x str, p: &str, local: &str) -> Result<Option<&'x str>, Error> {
    let want = format!("{p}{local}");
    Ok(kids(xml)?
        .into_iter()
        .find(|(n, _)| *n == want)
        .map(|(_, r)| &xml[r]))
}

/// Filhos de um elemento de propriedades, com o XML de cada um.
fn prop_kids(xml: &str) -> Result<Vec<(String, String)>, Error> {
    Ok(kids(xml)?
        .into_iter()
        .map(|(n, r)| (n, xml[r].to_string()))
        .collect())
}

/// Abertura do elemento no começo de `xml` (`<w:p …>`, nunca `/>`).
fn open_tag(xml: &str) -> Result<String, Error> {
    let mut rd = Reader::from_str(xml);
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Start(_) => return Ok(xml[..rd.buffer_position() as usize].to_string()),
            Event::Empty(_) => {
                let t = &xml[..rd.buffer_position() as usize];
                let t = t.trim_end_matches('>').trim_end_matches('/');
                return Ok(format!("{t}>"));
            }
            Event::Eof => return Err(corrupt("element expected")),
            _ => {}
        }
    }
}

/// Filhos de propriedades (`pPr`, `rPr`…) com trocas: `Some` põe ou troca,
/// `None` tira. Tudo na ordem do esquema; o que o Papeo não conhece fica
/// depois do vizinho conhecido que o precedia.
/// `old` traz os nomes com prefixo; só os do prefixo principal `p` contam
/// como do esquema (um `w14:shadow` não é o `w:shadow`).
fn merge_props(
    old: &[(String, String)],
    changes: &[(&str, Option<String>)],
    order: &[&str],
    p: &str,
) -> String {
    let rank = |n: &str| order.iter().position(|o| *o == n);
    let local = |q: &str| -> Option<String> {
        q.strip_prefix(p)
            .filter(|l| !l.contains(':'))
            .map(str::to_string)
    };
    let mut items: Vec<(usize, usize, String)> = Vec::new();
    let mut last = 0;
    for (i, (qname, xml)) in old.iter().enumerate() {
        let name = local(qname);
        if let Some(n) = &name {
            if changes.iter().any(|(c, _)| c == n) {
                continue;
            }
        }
        let r = name.as_deref().and_then(rank).unwrap_or(last);
        last = r;
        items.push((r * 2, i, xml.clone()));
    }
    for (k, (name, v)) in changes.iter().enumerate() {
        if let Some(x) = v {
            let r = rank(name).unwrap_or(order.len());
            items.push((r * 2 + 1, old.len() + k, x.clone()));
        }
    }
    items.sort_by_key(|(r, i, _)| (*r, *i));
    items.into_iter().map(|(_, _, x)| x).collect()
}

fn on_off(p: &str, name: &str, v: bool) -> String {
    if v {
        format!("<{p}{name}/>")
    } else {
        format!(r#"<{p}{name} {p}val="0"/>"#)
    }
}

/// Nome vindo da interface (estilo, fonte, idioma): sem caracteres de
/// controle e com tamanho limitado.
fn check_name(s: &str) -> Result<(), Error> {
    let ok = s.chars().count() <= 255
        && s.chars()
            .all(|c| c >= ' ' && !matches!(c, '\u{FFFE}' | '\u{FFFF}'));
    if ok {
        Ok(())
    } else {
        Err(bad("bad name"))
    }
}

/// Sublinhados aceitos por `w:u` (ST_Underline).
fn underline_kind(v: &str) -> &'static str {
    const OK: &[&str] = &[
        "single",
        "words",
        "double",
        "thick",
        "dotted",
        "dottedHeavy",
        "dash",
        "dashedHeavy",
        "dashLong",
        "dashLongHeavy",
        "dotDash",
        "dashDotHeavy",
        "dotDotDash",
        "dashDotDotHeavy",
        "wave",
        "wavyHeavy",
        "wavyDouble",
        "none",
    ];
    OK.iter().find(|k| **k == v).copied().unwrap_or("single")
}

/// Texto que cabe em XML 1.0 (sem caracteres de controle).
fn clean(s: &str) -> String {
    s.chars()
        .filter(|&c| c == '\t' || c == '\n' || c >= ' ')
        .filter(|&c| !matches!(c, '\u{FFFE}' | '\u{FFFF}'))
        .collect()
}

fn highlight_name(hex: &str) -> Option<&'static str> {
    Some(match hex.to_ascii_uppercase().as_str() {
        "FFFF00" => "yellow",
        "00FF00" => "green",
        "00FFFF" => "cyan",
        "FF00FF" => "magenta",
        "0000FF" => "blue",
        "FF0000" => "red",
        "000080" => "darkBlue",
        "008080" => "darkCyan",
        "008000" => "darkGreen",
        "800080" => "darkMagenta",
        "800000" => "darkRed",
        "808000" => "darkYellow",
        "808080" => "darkGray",
        "C0C0C0" => "lightGray",
        "000000" => "black",
        "FFFFFF" => "white",
        _ => return None,
    })
}

fn hex_ok(v: &str) -> bool {
    v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit())
}

/// O que o documento aberto tem, por id e por intervalo.
struct Index<'d> {
    blocks: HashMap<u32, (&'d Block, Option<&'d TableStyleRef>)>,
    top: HashMap<u32, usize>,
    /// Trechos de texto e tabulação: formatação resolvida.
    runs: HashMap<(usize, usize), &'d RunFmt>,
    /// Itens que podem ser copiados num parágrafo reescrito.
    keeps: HashMap<(usize, usize), Option<&'d RunFmt>>,
    images: HashSet<(usize, usize)>,
    /// Linhas e células: tabela de origem e se ela está travada.
    rows: HashMap<(usize, usize), (u32, bool, &'d Row)>,
    cells: HashMap<(usize, usize), (u32, bool, &'d Cell)>,
    /// Parágrafos (de qualquer nível) pelo intervalo, para os grupos de campo.
    paras: Vec<(u32, Span)>,
}

/// Estilo de tabela pelo qual um parágrafo de célula herda.
type TableStyleRef = Option<String>;

fn key(s: &Span) -> (usize, usize) {
    (s.start, s.end)
}

/// Edições aninhadas (tabela em célula) além disso são recusadas.
const MAX_EDIT_DEPTH: u32 = 32;
/// Maior medida de desenho aceita pelo Word (ST_PositiveCoordinate).
const MAX_EMU: u64 = 27_273_042_316_900;

impl<'d> Index<'d> {
    fn new(doc: &'d Document, styles: &'d HashMap<u32, TableStyleRef>) -> Index<'d> {
        let mut ix = Index {
            blocks: HashMap::new(),
            top: HashMap::new(),
            runs: HashMap::new(),
            keeps: HashMap::new(),
            images: HashSet::new(),
            rows: HashMap::new(),
            cells: HashMap::new(),
            paras: Vec::new(),
        };
        for (i, b) in doc.body.iter().enumerate() {
            ix.top.insert(b.id(), i);
        }
        ix.walk(&doc.body, None, styles);
        ix
    }

    fn walk(
        &mut self,
        blocks: &'d [Block],
        table: Option<&'d TableStyleRef>,
        styles: &'d HashMap<u32, TableStyleRef>,
    ) {
        for b in blocks {
            self.blocks.insert(b.id(), (b, table));
            match b {
                Block::Paragraph(p) => {
                    self.paras.push((p.id, p.src.clone()));
                    if p.lock.is_some() {
                        continue;
                    }
                    for it in &p.items {
                        match it {
                            Inline::Text { fmt, src, .. } | Inline::Tab { fmt, src } => {
                                self.runs.entry(key(src)).or_insert(fmt);
                            }
                            Inline::Image { src, .. } => {
                                self.images.insert(key(src));
                            }
                            Inline::NoteRef { fmt, src, .. } | Inline::Kept { fmt, src, .. } => {
                                self.keeps.insert(key(src), Some(fmt));
                            }
                            Inline::CommentRef { src, .. } | Inline::Mark { src, .. } => {
                                self.keeps.insert(key(src), None);
                            }
                            Inline::Break { .. } => {}
                        }
                    }
                }
                Block::Table(t) => {
                    let ts = styles.get(&t.id);
                    let locked = t.lock.is_some();
                    for r in &t.rows {
                        self.rows.insert(key(&r.src), (t.id, locked, r));
                        for c in &r.cells {
                            self.cells.insert(key(&c.src), (t.id, locked, c));
                            self.walk(&c.blocks, ts, styles);
                        }
                    }
                }
                Block::Kept(_) => {}
            }
        }
    }
}

/// Partes novas e alteradas fora do `document.xml`.
#[derive(Default)]
struct Extra {
    rels: String,
    next_rid: u32,
    used_rids: HashSet<String>,
    image_rels: HashMap<String, String>,
    media: BTreeMap<String, Vec<u8>>,
    exts: HashSet<&'static str>,
    next_doc_pr: u32,
    abs: String,
    nums: String,
    next_abs: u32,
    next_num: u32,
    lists: HashMap<u32, u32>,
    styles: Vec<&'static str>,
}

/// Trechos do original que a edição copia: um mesmo trecho não pode sair
/// duas vezes (ids de marcador, de imagem e de parágrafo repetidos).
#[derive(Default)]
struct Uses {
    /// Blocos, linhas e células copiados inteiros.
    blocks: Vec<Span>,
    /// Itens copiados dentro de parágrafos reescritos.
    items: Vec<Span>,
    /// Parágrafos de onde parágrafos reescritos partem.
    from: Vec<Span>,
}

struct Writer<'d> {
    doc: &'d Document,
    xml: &'d str,
    /// Prefixo do namespace principal no XML novo, com os dois-pontos (`w:`).
    p: String,
    /// O do XML original (difere de `p` só quando a raiz não tem prefixo).
    op: String,
    /// Declaração a pôr na raiz do `document.xml` (raiz sem prefixo).
    root_decl: Option<(usize, String)>,
    ix: Index<'d>,
    edit: &'d Edit,
    /// Quantas vezes cada parágrafo original ainda vai aparecer.
    left: HashMap<u32, usize>,
    started: HashSet<u32>,
    uses: Uses,
    x: Extra,
    package_names: HashSet<String>,
}

impl Document {
    /// Grava o documento com a edição (R11): o que a edição não mudou sai
    /// igual. Recusa edição inválida com [`Error::BadEdit`] sem gravar nada.
    pub fn save(&self, edit: &Edit) -> Result<Vec<u8>, Error> {
        let mut pkg = Package::open(&self.bytes, self.limit)?;
        let names: HashSet<String> = pkg.names().into_iter().collect();
        let main_xml = pkg.read(&self.main)?;
        let xml = std::str::from_utf8(&main_xml).map_err(corrupt)?;

        // Estilo de tabela de cada tabela, para a herança das células.
        let mut tstyles: HashMap<u32, TableStyleRef> = HashMap::new();
        fn collect(blocks: &[Block], out: &mut HashMap<u32, TableStyleRef>, def: Option<&str>) {
            for b in blocks {
                if let Block::Table(t) = b {
                    out.insert(t.id, t.style.clone().or(def.map(str::to_string)));
                    for r in &t.rows {
                        for c in &r.cells {
                            collect(&c.blocks, out, def);
                        }
                    }
                }
            }
        }
        collect(&self.body, &mut tstyles, self.style_defs.default_table());

        let ix = Index::new(self, &tstyles);
        let mut w = Writer {
            doc: self,
            xml,
            p: String::new(),
            op: String::new(),
            root_decl: None,
            ix,
            edit,
            left: HashMap::new(),
            started: HashSet::new(),
            uses: Uses::default(),
            x: Extra::default(),
            package_names: names,
        };
        w.validate()?;
        let unchanged = edit.images.is_empty()
            && edit.body.len() == self.body.len()
            && edit
                .body
                .iter()
                .zip(&self.body)
                .all(|(e, b)| *e == EditBlock::Keep(b.id()));
        if unchanged {
            return Ok(self.bytes.clone());
        }
        w.prepare(&mut pkg)?;
        let body = w.body()?;
        let mut changed: HashMap<String, Vec<u8>> = HashMap::new();
        changed.insert(self.main.clone(), body.into_bytes());
        w.finish(&mut pkg, &mut changed)?;
        drop(pkg);
        repack(&self.bytes, &changed)
    }
}

/// Novo zip: partes alteradas regravadas, as outras copiadas sem
/// recomprimir, as novas no fim em ordem estável.
fn repack(bytes: &[u8], changed: &HashMap<String, Vec<u8>>) -> Result<Vec<u8>, Error> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(corrupt)?;
    let mut out = ZipWriter::new(Cursor::new(Vec::with_capacity(bytes.len() + 4096)));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut seen = HashSet::new();
    for i in 0..zip.len() {
        let name = zip
            .by_index_raw(i)
            .map_err(corrupt)?
            .name()
            .map_err(corrupt)?
            .to_string();
        seen.insert(name.clone());
        match changed.get(&name) {
            Some(data) => {
                out.start_file(name.as_str(), opts).map_err(corrupt)?;
                out.write_all(data).map_err(corrupt)?;
            }
            None => out
                .raw_copy_file(zip.by_index_raw(i).map_err(corrupt)?)
                .map_err(corrupt)?,
        }
    }
    let mut new: Vec<&String> = changed.keys().filter(|k| !seen.contains(*k)).collect();
    new.sort();
    for name in new {
        out.start_file(name.as_str(), opts).map_err(corrupt)?;
        out.write_all(&changed[name]).map_err(corrupt)?;
    }
    Ok(out.finish().map_err(corrupt)?.into_inner())
}

/// Intervalos sem sobreposição entre si (ordenados por início).
fn disjoint(spans: &mut [Span]) -> bool {
    spans.sort_by_key(|s| (s.start, s.end));
    spans.windows(2).all(|w| w[0].end <= w[1].start)
}

/// Algum intervalo de `sorted` (ordenado e sem sobreposição) cruza `s`.
fn hits(sorted: &[Span], s: &Span) -> bool {
    let i = sorted.partition_point(|b| b.end <= s.start);
    sorted.get(i).is_some_and(|b| b.start < s.end)
}

impl<'d> Writer<'d> {
    // ---------------------------------------------------------------- validação

    fn validate(&mut self) -> Result<(), Error> {
        let mut last_top: Option<usize> = None;
        let body = &self.edit.body;
        for b in body {
            let top = match b {
                EditBlock::Keep(id) => Some(
                    *self
                        .ix
                        .top
                        .get(id)
                        .ok_or_else(|| bad(format!("block {id} is not in the body")))?,
                ),
                EditBlock::Paragraph(p) => p.from.and_then(|f| self.ix.top.get(&f).copied()),
                EditBlock::Table(t) => t.from.and_then(|f| self.ix.top.get(&f).copied()),
            };
            if let Some(t) = top {
                if last_top.is_some_and(|l| t < l) {
                    return Err(bad("blocks out of the original order"));
                }
                last_top = Some(t);
            }
            self.check_block(b, 0)?;
        }
        // Nada do original sai duas vezes.
        let uses = std::mem::take(&mut self.uses);
        let mut blocks = uses.blocks;
        if !disjoint(&mut blocks) {
            return Err(bad("an original block is used twice"));
        }
        let mut all: Vec<Span> = blocks
            .iter()
            .cloned()
            .chain(uses.items.iter().cloned())
            .collect();
        if !disjoint(&mut all) {
            return Err(bad("an original item is used twice"));
        }
        if uses.from.iter().any(|f| hits(&blocks, f)) {
            return Err(bad("a block is both kept and rewritten"));
        }
        // Campo que atravessa parágrafos: o grupo sai inteiro ou fica inteiro.
        let mut groups: HashMap<u32, (usize, usize)> = HashMap::new();
        for (id, span) in &self.ix.paras {
            if let Some(g) = self.doc.field_groups.get(id) {
                let present = hits(&blocks, span);
                let e = groups.entry(*g).or_default();
                e.0 += 1;
                e.1 += usize::from(present);
            }
        }
        if groups.values().any(|&(n, kept)| kept != 0 && kept != n) {
            return Err(bad(
                "a field that spans paragraphs must be kept or removed whole",
            ));
        }
        Ok(())
    }

    fn block_span(&self, id: u32) -> Option<Span> {
        self.ix.blocks.get(&id).map(|(b, _)| block_src(b))
    }

    fn check_block(&mut self, b: &EditBlock, depth: u32) -> Result<(), Error> {
        if depth > MAX_EDIT_DEPTH {
            return Err(bad("tables nested too deep"));
        }
        match b {
            EditBlock::Keep(id) => {
                let span = self
                    .block_span(*id)
                    .ok_or_else(|| bad(format!("unknown block {id}")))?;
                self.uses.blocks.push(span);
            }
            EditBlock::Paragraph(p) => {
                if let Some(f) = p.from {
                    match self.ix.blocks.get(&f).map(|(b, _)| *b) {
                        Some(Block::Paragraph(o)) if o.lock.is_none() => {
                            self.uses.from.push(o.src.clone());
                        }
                        Some(Block::Paragraph(_)) => {
                            return Err(bad(format!("paragraph {f} is locked")));
                        }
                        _ => return Err(bad(format!("{f} is not a paragraph"))),
                    }
                    *self.left.entry(f).or_default() += 1;
                }
                if let Some(s) = &p.style {
                    check_name(s)?;
                }
                let num = match p.list {
                    Some(ListRef::Num { num_id, .. })
                    | Some(ListRef::New {
                        restart_of: Some(num_id),
                        ..
                    }) => Some(num_id),
                    _ => None,
                };
                if let Some(n) = num.filter(|n| self.doc.numbering.abstract_id(*n).is_none()) {
                    return Err(bad(format!("unknown list {n}")));
                }
                for it in &p.items {
                    self.check_inline(it)?;
                }
            }
            EditBlock::Table(t) => self.check_table(t, depth)?,
        }
        Ok(())
    }

    fn check_fmt(&self, f: Option<&RunFmt>) -> Result<(), Error> {
        if let Some(f) = f {
            for s in [&f.style, &f.font, &f.lang].into_iter().flatten() {
                check_name(s)?;
            }
        }
        Ok(())
    }

    fn check_inline(&mut self, it: &EditInline) -> Result<(), Error> {
        match it {
            EditInline::Text {
                from, link, fmt, ..
            } => {
                if let Some(s) = from {
                    if !self.ix.runs.contains_key(&key(s)) {
                        return Err(bad("text from an unknown run"));
                    }
                }
                if let Some(l) = link {
                    self.check_link(*l)?;
                }
                self.check_fmt(fmt.as_ref())?;
            }
            EditInline::Tab { from, fmt } => {
                if let Some(s) = from {
                    if !self.ix.runs.contains_key(&key(s)) {
                        return Err(bad("text from an unknown run"));
                    }
                }
                self.check_fmt(fmt.as_ref())?;
            }
            EditInline::Keep(s) => {
                if !self.ix.keeps.contains_key(&key(s)) {
                    return Err(bad("kept item is not in an editable paragraph"));
                }
                self.uses.items.push(s.clone());
            }
            EditInline::Image {
                src,
                part,
                width_emu,
                height_emu,
                link,
                ..
            } => {
                if !(1..=MAX_EMU).contains(width_emu) || !(1..=MAX_EMU).contains(height_emu) {
                    return Err(bad("image size out of range"));
                }
                if let Some(l) = link {
                    self.check_link(*l)?;
                }
                match src {
                    Some(s) if !self.ix.images.contains(&key(s)) => {
                        return Err(bad("unknown image"));
                    }
                    Some(s) => self.uses.items.push(s.clone()),
                    None => {
                        if let Some(n) = part.strip_prefix("new:") {
                            let i: usize = n.parse().map_err(|_| bad("bad image ref"))?;
                            let data = self
                                .edit
                                .images
                                .get(i)
                                .ok_or_else(|| bad("bad image ref"))?;
                            if data.len() > MAX_IMAGE || image_info(data).is_none() {
                                return Err(bad("image is not PNG, JPEG or GIF up to 20 MB"));
                            }
                        } else if !self.doc.images.contains(part) {
                            return Err(bad("unknown image part"));
                        }
                    }
                }
            }
            EditInline::Break(_) => {}
        }
        Ok(())
    }

    /// Só links do corpo: os de cabeçalhos e notas apontam para relações
    /// de outra parte.
    fn check_link(&self, l: u32) -> Result<(), Error> {
        match self.doc.link_spans.get(l as usize) {
            Some(Some(_)) => Ok(()),
            _ => Err(bad(format!("unknown link {l}"))),
        }
    }

    fn check_table(&mut self, t: &EditTable, depth: u32) -> Result<(), Error> {
        if let Some(f) = t.from {
            match self.ix.blocks.get(&f).map(|(b, _)| *b) {
                // A tabela reescrita contém as linhas mantidas: não conta.
                Some(Block::Table(o)) if o.lock.is_none() => {}
                Some(Block::Table(_)) => return Err(bad(format!("table {f} is locked"))),
                _ => return Err(bad(format!("{f} is not a table"))),
            }
        }
        if t.grid.is_empty() || t.rows.is_empty() {
            return Err(bad("table without columns or rows"));
        }
        if t.grid.iter().any(|w| *w > 31_680) {
            return Err(bad("column too wide"));
        }
        let cols = t.grid.len() as u64;
        // (início, colunas, mescla) das células de cada linha.
        let mut prev: Vec<(u64, u64, VMerge)> = Vec::new();
        for r in &t.rows {
            let (before, cells): (u64, Vec<(u64, VMerge)>) = match r {
                EditRow::Keep(s) => {
                    let (tid, _, row) = *self
                        .ix
                        .rows
                        .get(&key(s))
                        .ok_or_else(|| bad("unknown row"))?;
                    if Some(tid) != t.from {
                        return Err(bad("row from another table"));
                    }
                    self.uses.blocks.push(s.clone());
                    (
                        u64::from(row.grid_before),
                        row.cells
                            .iter()
                            .map(|c| (u64::from(c.grid_span), c.v_merge))
                            .collect(),
                    )
                }
                EditRow::New {
                    like,
                    grid_before,
                    cells,
                } => {
                    if let Some(s) = like {
                        match self.ix.rows.get(&key(s)) {
                            Some((_, false, _)) => {}
                            Some(_) => return Err(bad("row of a locked table")),
                            None => return Err(bad("unknown row")),
                        }
                    }
                    let mut v = Vec::new();
                    for c in cells {
                        match c {
                            EditCell::Keep(s) => {
                                let (tid, _, cell) = *self
                                    .ix
                                    .cells
                                    .get(&key(s))
                                    .ok_or_else(|| bad("unknown cell"))?;
                                if Some(tid) != t.from {
                                    return Err(bad("cell from another table"));
                                }
                                self.uses.blocks.push(s.clone());
                                v.push((u64::from(cell.grid_span), cell.v_merge));
                            }
                            EditCell::New {
                                like,
                                grid_span,
                                v_merge,
                                blocks,
                                width,
                            } => {
                                if let Some(s) = like {
                                    match self.ix.cells.get(&key(s)) {
                                        Some((_, false, _)) => {}
                                        Some(_) => return Err(bad("cell of a locked table")),
                                        None => return Err(bad("unknown cell")),
                                    }
                                }
                                if *grid_span == 0 {
                                    return Err(bad("cell without columns"));
                                }
                                if width.is_some_and(|w| w > 31_680) {
                                    return Err(bad("cell too wide"));
                                }
                                for b in blocks {
                                    self.check_block(b, depth + 1)?;
                                }
                                v.push((u64::from(*grid_span), *v_merge));
                            }
                        }
                    }
                    (u64::from(*grid_before), v)
                }
            };
            if cells.is_empty() {
                return Err(bad("row without cells"));
            }
            let mut at = before;
            let mut row = Vec::new();
            for (span, m) in cells {
                row.push((at, span, m));
                at = at.saturating_add(span);
            }
            if at > cols {
                return Err(bad("row wider than the table grid"));
            }
            for &(start, span, m) in &row {
                if m == VMerge::Continue
                    && !prev
                        .iter()
                        .any(|&(s, n, pm)| s == start && n == span && pm != VMerge::None)
                {
                    return Err(bad("vertical merge without a cell above"));
                }
            }
            prev = row;
        }
        Ok(())
    }

    // ------------------------------------------------------------- preparação

    fn prepare(&mut self, pkg: &mut Package) -> Result<(), Error> {
        // Prefixo do namespace principal, pelo `w:body`.
        let mut rd = Reader::from_str(self.xml);
        loop {
            match rd.read_event().map_err(corrupt)? {
                Event::Start(e) if e.local_name().as_ref() == "body" => {
                    let name = e.name();
                    let n: &str = name.as_ref();
                    self.p = n
                        .rsplit_once(':')
                        .map(|(p, _)| format!("{p}:"))
                        .unwrap_or_default();
                    break;
                }
                Event::Eof => return Err(Error::NotDocx),
                _ => {}
            }
        }
        // Namespace principal sem prefixo: o XML novo usa `w:`, declarado
        // na raiz (atributo sem prefixo não fica no namespace).
        self.op = self.p.clone();
        if self.p.is_empty() {
            let (at, decl) = prefix_decl(self.xml.as_bytes())?;
            self.root_decl = decl.map(|d| (at, d));
            self.p = "w:".into();
        }
        // Ids de relação e de `docPr` livres.
        let mut max_rid = 0u32;
        for r in &self.doc.rels {
            self.x.used_rids.insert(r.id.clone());
            if let Some(n) = r.id.strip_prefix("rId").and_then(|n| n.parse::<u32>().ok()) {
                max_rid = max_rid.max(n);
            }
        }
        self.x.next_rid = max_rid.saturating_add(1);
        let mut max_pr = 0u32;
        // Em todas as partes XML do Word (corpo, cabeçalhos, notas…).
        let dir = dir_slash(&self.doc.main);
        let mut parts: Vec<String> = self
            .package_names
            .iter()
            .filter(|n| n.starts_with(&dir) && n.ends_with(".xml"))
            .cloned()
            .collect();
        parts.sort();
        for part in parts {
            let data = if part == self.doc.main {
                self.xml.as_bytes().to_vec()
            } else if pkg.has(&part) {
                pkg.read(&part)?
            } else {
                continue;
            };
            let s = String::from_utf8_lossy(&data);
            let mut rd = Reader::from_str(&s);
            loop {
                match rd.read_event() {
                    Ok(Event::Start(e) | Event::Empty(e)) if e.local_name().as_ref() == "docPr" => {
                        if let Some(n) = attr(&e, "id").and_then(|v| v.trim().parse::<u32>().ok()) {
                            max_pr = max_pr.max(n);
                        }
                    }
                    Ok(Event::Eof) | Err(_) => break,
                    _ => {}
                }
            }
        }
        self.x.next_doc_pr = max_pr.saturating_add(1);
        let (a, n) = self.doc.numbering.next_ids();
        self.x.next_abs = a;
        self.x.next_num = n;
        Ok(())
    }

    fn rid(&mut self) -> Result<String, Error> {
        loop {
            let id = format!("rId{}", bump(&mut self.x.next_rid)?);
            if self.x.used_rids.insert(id.clone()) {
                return Ok(id);
            }
        }
    }

    // ------------------------------------------------------------------- corpo

    fn body(&mut self) -> Result<String, Error> {
        let xml = self.xml;
        let blocks = &self.doc.body;
        let mut rd = Reader::from_str(xml);
        let body_start = loop {
            match rd.read_event().map_err(corrupt)? {
                Event::Start(e) if e.local_name().as_ref() == "body" => {
                    break rd.buffer_position() as usize;
                }
                Event::Eof => return Err(Error::NotDocx),
                _ => {}
            }
        };
        // Espaço antes de cada bloco original e o fim depois do último.
        let mut gaps: Vec<Span> = Vec::with_capacity(blocks.len());
        let mut end = body_start;
        for b in blocks {
            let s = block_src(b);
            gaps.push(end..s.start);
            end = s.end;
        }
        let tail = end;
        let mut out = String::with_capacity(xml.len() + 1024);
        match &self.root_decl {
            Some((at, decl)) => {
                out.push_str(&xml[..*at]);
                out.push_str(decl);
                out.push_str(&xml[*at..body_start]);
            }
            None => out.push_str(&xml[..body_start]),
        }
        let mut next = 0usize;
        let mut last_para = false;
        let mut any = false;
        let edit = self.edit;
        for b in &edit.body {
            let top = match b {
                EditBlock::Keep(id) => self.ix.top.get(id).copied(),
                EditBlock::Paragraph(p) => p
                    .from
                    .filter(|f| !self.started.contains(f))
                    .and_then(|f| self.ix.top.get(&f).copied()),
                EditBlock::Table(t) => t.from.and_then(|f| self.ix.top.get(&f).copied()),
            };
            if let Some(i) = top.filter(|&i| i >= next) {
                // Espaços (com marcadores) dos excluídos e deste.
                for g in &gaps[next..=i] {
                    out.push_str(&xml[g.clone()]);
                }
                next = i + 1;
            }
            last_para = self.block(b, None, &mut out)?;
            any = true;
        }
        for g in &gaps[next..] {
            out.push_str(&xml[g.clone()]);
        }
        if !any || !last_para {
            // O Word quer um parágrafo no fim do corpo.
            out.push_str(&format!("<{}p/>", self.p));
        }
        out.push_str(&xml[tail..]);
        Ok(out)
    }

    /// Grava um bloco; devolve se foi um parágrafo.
    fn block(
        &mut self,
        b: &EditBlock,
        table: Option<&TableStyle>,
        out: &mut String,
    ) -> Result<bool, Error> {
        match b {
            EditBlock::Keep(id) => {
                let (blk, _) = self.ix.blocks[id];
                out.push_str(&self.xml[block_src(blk)]);
                Ok(matches!(blk, Block::Paragraph(_)))
            }
            EditBlock::Paragraph(p) => {
                self.paragraph(p, table, out)?;
                Ok(true)
            }
            EditBlock::Table(t) => {
                self.table(t, out)?;
                Ok(false)
            }
        }
    }

    fn orig_para(&self, id: u32) -> Option<&'d Paragraph> {
        match self.ix.blocks.get(&id).map(|(b, _)| *b) {
            Some(Block::Paragraph(p)) => Some(p),
            _ => None,
        }
    }

    /// Formatação herdada (padrões, tabela, estilo) de um parágrafo.
    fn base(&self, style: Option<&str>, table: Option<&TableStyle>) -> (PPr, RPr) {
        let st = &self.doc.style_defs;
        let mut p = st.default_ppr.clone();
        let mut r = st.default_rpr.clone();
        if let Some(t) = table {
            p.merge(&t.ppr);
            r.merge(&t.rpr);
        }
        if let Some(id) = st.para_id(style) {
            let (sp, sr) = st.para(id);
            p.merge(&sp);
            r.merge(&sr);
        }
        (p, r)
    }

    /// `pPr` do nível de uma lista (existente ou nova).
    fn list_ppr(&self, list: Option<&ListRef>) -> Option<PPr> {
        match list? {
            ListRef::Num { num_id, level } => self
                .doc
                .numbering
                .level(&self.doc.style_defs, *num_id, *level)
                .map(|l| l.ppr.clone()),
            ListRef::New { level, .. } => {
                let (left, hanging) = new_list_indent(*level);
                Some(PPr {
                    ind_left: Some(left),
                    ind_first: Some(-hanging),
                    ..PPr::default()
                })
            }
        }
    }

    fn paragraph(
        &mut self,
        e: &EditPara,
        table: Option<&TableStyle>,
        out: &mut String,
    ) -> Result<(), Error> {
        let p = self.p.clone();
        let orig = e.from.and_then(|f| self.orig_para(f));
        let first = e.from.is_some_and(|f| self.started.insert(f));
        let last = match e.from {
            Some(f) => {
                let n = self.left.get_mut(&f).expect("counted in validate");
                *n -= 1;
                *n == 0
            }
            None => true,
        };
        // Tabela que vale para a herança: a da edição ou a do original.
        let owned;
        let table = match (table, e.from.and_then(|f| self.ix.blocks.get(&f))) {
            (Some(t), _) => Some(t),
            (None, Some((_, Some(Some(sid))))) => {
                owned = self.doc.style_defs.table(sid);
                Some(&owned)
            }
            _ => None,
        };
        let src = orig.map(|o| &self.xml[o.src.clone()]);
        match (src, first) {
            (Some(s), true) => out.push_str(&retag(&open_tag(s)?, &self.op, &p)),
            _ => out.push_str(&format!("<{p}p>")),
        }
        let ppr = self.ppr(e, orig, src, table, last)?;
        out.push_str(&ppr);
        // Itens, agrupados por link.
        let (_, base_r) = self.base(e.style.as_deref(), table);
        let links: Vec<Option<u32>> = e.items.iter().map(|it| self.item_link(it)).collect();
        let mut open_link: Option<u32> = None;
        for (i, it) in e.items.iter().enumerate() {
            // Quebra de linha fica no link aberto se ele continua depois.
            let link = match it {
                EditInline::Break(_) => open_link.filter(|l| {
                    links[i + 1..]
                        .iter()
                        .find(|x| x.is_some())
                        .is_some_and(|x| *x == Some(*l))
                }),
                _ => links[i],
            };
            if link != open_link {
                if let Some(l) = open_link {
                    out.push_str(&close_of(&self.doc.link_tags[l as usize]));
                }
                if let Some(l) = link {
                    out.push_str(&self.doc.link_tags[l as usize]);
                }
                open_link = link;
            }
            self.inline(it, &base_r, out)?;
        }
        if let Some(l) = open_link {
            out.push_str(&close_of(&self.doc.link_tags[l as usize]));
        }
        out.push_str(&format!("</{p}p>"));
        Ok(())
    }

    /// Link de um item: o próprio (texto, imagem) ou, para tabulação e
    /// itens copiados, o link do corpo que os continha.
    fn item_link(&self, it: &EditInline) -> Option<u32> {
        let inside = |s: &Span| -> Option<u32> {
            self.doc
                .link_spans
                .iter()
                .enumerate()
                .filter_map(|(i, l)| l.as_ref().map(|l| (i, l)))
                .filter(|(_, l)| l.start <= s.start && s.end <= l.end)
                .max_by_key(|(_, l)| l.start)
                .map(|(i, _)| i as u32)
        };
        match it {
            EditInline::Text { link, .. } | EditInline::Image { link, .. } => *link,
            EditInline::Tab { from: Some(s), .. } | EditInline::Keep(s) => inside(s),
            _ => None,
        }
    }

    fn ppr(
        &mut self,
        e: &EditPara,
        orig: Option<&Paragraph>,
        src: Option<&str>,
        table: Option<&TableStyle>,
        last: bool,
    ) -> Result<String, Error> {
        let p = self.p.clone();
        // `w:pPr` original e seus filhos.
        let mut old_ppr: Option<String> = None;
        let mut old: Vec<(String, String)> = Vec::new();
        let op = self.op.clone();
        if let Some(s) = src {
            if let Some(x) = kid(s, &op, "pPr")? {
                old = prop_kids(x)?;
                old_ppr = Some(x.to_string());
            }
        }
        let mut ch: Vec<(&str, Option<String>)> = Vec::new();
        // Estilo.
        let orig_style = orig.and_then(|o| o.style.clone());
        if e.style != orig_style || orig.is_none() {
            if let Some(s) = &e.style {
                ch.push((
                    "pStyle",
                    Some(format!(r#"<{p}pStyle {p}val="{}"/>"#, escape(s))),
                ));
                if self.doc.style_defs.get(s).is_none() {
                    if let Some(b) = builtin_style_name(s) {
                        if !self.x.styles.contains(&b) {
                            self.x.styles.push(b);
                        }
                    }
                }
            } else {
                ch.push(("pStyle", None));
            }
        }
        // Lista.
        let orig_list = orig
            .and_then(|o| o.list.as_ref())
            .map(|l| (l.num_id, l.level));
        let want = match e.list {
            Some(ListRef::Num { num_id, level }) => Some((num_id, level)),
            Some(ListRef::New {
                key,
                bullet,
                level,
                restart_of,
            }) => Some((self.new_list(key, bullet, restart_of)?, level)),
            None => None,
        };
        if want != orig_list || (orig.is_none() && want.is_some()) {
            let style_has_list = {
                let (bp, _) = self.base(e.style.as_deref(), table);
                bp.num.and_then(|n| n.num_id).is_some_and(|n| n != 0)
            };
            ch.push((
                "numPr",
                match want {
                    Some((id, lvl)) => Some(format!(
                        r#"<{p}numPr><{p}ilvl {p}val="{}"/><{p}numId {p}val="{id}"/></{p}numPr>"#,
                        lvl.min(8)
                    )),
                    None if style_has_list => {
                        Some(format!(r#"<{p}numPr><{p}numId {p}val="0"/></{p}numPr>"#))
                    }
                    None => None,
                },
            ));
        }
        // Formatação: o que mudou em relação à referência.
        if let Some(want_fmt) = &e.fmt {
            let reference = match orig {
                Some(o) => o.fmt.clone(),
                None => {
                    let (mut bp, _) = self.base(e.style.as_deref(), table);
                    if let Some(l) = self.list_ppr(e.list.as_ref()) {
                        bp.merge(&l);
                    }
                    bp.resolve()
                }
            };
            para_changes(&p, want_fmt, &reference, &mut ch);
        }
        if !last && old.iter().any(|(n, _)| *n == format!("{op}sectPr")) {
            // Parágrafo dividido: a quebra de seção fica com a última parte.
            ch.push(("sectPr", None));
        }
        if ch.is_empty() {
            return Ok(old_ppr.unwrap_or_default());
        }
        let inner = merge_props(&old, &ch, PPR_ORDER, &op);
        Ok(if inner.is_empty() {
            String::new()
        } else {
            format!("<{p}pPr>{inner}</{p}pPr>")
        })
    }

    /// Lista nova (uma por `key`): `w:num` novo e, sem `restart_of`, uma
    /// definição abstrata nova.
    fn new_list(&mut self, key: u32, bullet: bool, restart_of: Option<u32>) -> Result<u32, Error> {
        if let Some(n) = self.x.lists.get(&key) {
            return Ok(*n);
        }
        let p = self.p.clone();
        let num = bump(&mut self.x.next_num)?;
        let mut overrides = String::new();
        let abs = match restart_of.and_then(|r| self.doc.numbering.abstract_id(r).map(|a| (r, a))) {
            Some((r, a)) => {
                for i in 0..9u8 {
                    let start = self
                        .doc
                        .numbering
                        .level(&self.doc.style_defs, r, i)
                        .map_or(1, |l| l.start);
                    overrides.push_str(&format!(
                        r#"<{p}lvlOverride {p}ilvl="{i}"><{p}startOverride {p}val="{start}"/></{p}lvlOverride>"#
                    ));
                }
                a
            }
            None => {
                let a = bump(&mut self.x.next_abs)?;
                self.x.abs.push_str(&abstract_xml(&p, a, bullet));
                a
            }
        };
        self.x.nums.push_str(&format!(
            r#"<{p}num {p}numId="{num}"><{p}abstractNumId {p}val="{abs}"/>{overrides}</{p}num>"#
        ));
        self.x.lists.insert(key, num);
        Ok(num)
    }

    fn inline(&mut self, it: &EditInline, base_r: &RPr, out: &mut String) -> Result<(), Error> {
        let p = self.p.clone();
        match it {
            EditInline::Text {
                text, fmt, from, ..
            } => {
                let rpr = self.rpr(fmt.as_ref(), from.as_ref(), base_r)?;
                let text = clean(text);
                if text.is_empty() {
                    return Ok(());
                }
                out.push_str(&format!("<{p}r>{rpr}"));
                let mut first = true;
                for line in text.split('\n') {
                    if !first {
                        out.push_str(&format!("<{p}br/>"));
                    }
                    first = false;
                    let mut ft = true;
                    for piece in line.split('\t') {
                        if !ft {
                            out.push_str(&format!("<{p}tab/>"));
                        }
                        ft = false;
                        if !piece.is_empty() {
                            out.push_str(&format!(
                                r#"<{p}t xml:space="preserve">{}</{p}t>"#,
                                escape(piece)
                            ));
                        }
                    }
                }
                out.push_str(&format!("</{p}r>"));
            }
            EditInline::Tab { fmt, from } => {
                let rpr = self.rpr(fmt.as_ref(), from.as_ref(), base_r)?;
                out.push_str(&format!("<{p}r>{rpr}<{p}tab/></{p}r>"));
            }
            EditInline::Break(kind) => {
                let ty = match kind {
                    BreakKind::Line => String::new(),
                    BreakKind::Page => format!(r#" {p}type="page""#),
                    BreakKind::Column => format!(r#" {p}type="column""#),
                };
                out.push_str(&format!("<{p}r><{p}br{ty}/></{p}r>"));
            }
            EditInline::Keep(s) => {
                let x = &self.xml[s.clone()];
                match self.doc.in_run.get(&s.start) {
                    Some(rpr) => {
                        let rpr = rpr.as_ref().map_or("", |r| &self.xml[r.clone()]);
                        out.push_str(&format!("<{p}r>{rpr}{x}</{p}r>"));
                    }
                    None => out.push_str(x),
                }
            }
            EditInline::Image {
                src,
                part,
                width_emu,
                height_emu,
                alt,
                ..
            } => {
                let (drawing, rpr) = match src {
                    Some(s) => (
                        resize(&self.xml[s.clone()], *width_emu, *height_emu)?,
                        self.doc
                            .in_run
                            .get(&s.start)
                            .and_then(|r| r.as_ref())
                            .map_or("", |r| &self.xml[r.clone()]),
                    ),
                    None => {
                        let rid = self.image_rel(part)?;
                        let id = bump(&mut self.x.next_doc_pr)?;
                        (new_drawing(&p, &rid, id, *width_emu, *height_emu, alt), "")
                    }
                };
                out.push_str(&format!("<{p}r>{rpr}{drawing}</{p}r>"));
            }
        }
        Ok(())
    }

    /// `w:rPr` de um trecho: o original quando nada mudou, senão o original
    /// com as diferenças trocadas.
    fn rpr(
        &self,
        fmt: Option<&RunFmt>,
        from: Option<&Span>,
        base_r: &RPr,
    ) -> Result<String, Error> {
        let p = &self.p;
        let mut old_rpr = None;
        let mut old: Vec<(String, String)> = Vec::new();
        if let Some(s) = from {
            if let Some(r) = kid(&self.xml[s.clone()], &self.op, "rPr")? {
                old = prop_kids(r)?;
                old_rpr = Some(r.to_string());
            }
        }
        let Some(want) = fmt else {
            return Ok(old_rpr.unwrap_or_default());
        };
        let theme = &self.doc.theme;
        let reference = match from {
            Some(s) => self.ix.runs[&key(s)].clone(),
            None => {
                let mut r = base_r.clone();
                if let Some(cs) = &want.style {
                    r.merge(&self.doc.style_defs.character(cs));
                }
                let mut f = r.resolve(theme);
                f.style = None;
                f
            }
        };
        if *want == reference {
            return Ok(old_rpr.unwrap_or_default());
        }
        let mut ch: Vec<(&str, Option<String>)> = Vec::new();
        run_changes(p, want, &reference, &mut ch);
        if ch.is_empty() {
            return Ok(old_rpr.unwrap_or_default());
        }
        let inner = merge_props(&old, &ch, RPR_ORDER, &self.op);
        Ok(if inner.is_empty() {
            String::new()
        } else {
            format!("<{p}rPr>{inner}</{p}rPr>")
        })
    }

    fn image_rel(&mut self, part: &str) -> Result<String, Error> {
        if let Some(r) = self.x.image_rels.get(part) {
            return Ok(r.clone());
        }
        let target_part = if let Some(n) = part.strip_prefix("new:") {
            let i: usize = n.parse().map_err(|_| bad("bad image ref"))?;
            let data = &self.edit.images[i];
            let info = image_info(data).ok_or_else(|| bad("bad image"))?;
            let dir = dir_slash(&self.doc.main);
            let mut k = 1;
            let name = loop {
                let name = format!("{dir}media/papeo{k}.{}", info.ext);
                if !self.package_names.contains(&name) && !self.x.media.contains_key(&name) {
                    break name;
                }
                k += 1;
            };
            self.x.media.insert(name.clone(), data.clone());
            self.x.exts.insert(info.ext);
            name
        } else {
            // Imagem que já está no pacote: a relação dela, se houver.
            if let Some(r) = self
                .doc
                .rels
                .iter()
                .find(|r| !r.external && r.kind.ends_with("/image") && r.target == part)
            {
                self.x.image_rels.insert(part.to_string(), r.id.clone());
                return Ok(r.id.clone());
            }
            part.to_string()
        };
        let rid = self.rid()?;
        let target = relative(&self.doc.main, &target_part);
        self.x.rels.push_str(&format!(
            r#"<Relationship Id="{rid}" Type="{REL_IMAGE}" Target="{}"/>"#,
            escape(&target)
        ));
        self.x.image_rels.insert(part.to_string(), rid.clone());
        Ok(rid)
    }

    fn table(&mut self, t: &EditTable, out: &mut String) -> Result<(), Error> {
        let p = self.p.clone();
        let orig: Option<&'d Table> =
            t.from
                .and_then(|f| match self.ix.blocks.get(&f).map(|(b, _)| *b) {
                    Some(Block::Table(o)) => Some(o),
                    _ => None,
                });
        let st = &self.doc.style_defs;
        let style_id = match orig {
            Some(o) => o.style.clone().or(st.default_table().map(str::to_string)),
            None => st.default_table().map(str::to_string),
        };
        let ts = style_id.map(|s| st.table(&s)).unwrap_or_default();
        let src = orig.map(|o| &self.xml[o.src.clone()]);
        let parts = match src {
            Some(s) => kids(s)?,
            None => Vec::new(),
        };
        let part = |name: &str| -> Option<&str> {
            let s = src?;
            let want = format!("{}{name}", self.op);
            parts
                .iter()
                .find(|(n, _)| *n == want)
                .map(|(_, r)| &s[r.clone()])
        };
        match src {
            Some(s) => out.push_str(&retag(&open_tag(s)?, &self.op, &p)),
            None => out.push_str(&format!("<{p}tbl>")),
        }
        match part("tblPr") {
            Some(x) => out.push_str(x),
            None => {
                let b = |n: &str| {
                    format!(r#"<{p}{n} {p}val="single" {p}sz="4" {p}space="0" {p}color="auto"/>"#)
                };
                out.push_str(&format!(
                    r#"<{p}tblPr><{p}tblW {p}w="0" {p}type="auto"/><{p}tblBorders>{}{}{}{}{}{}</{p}tblBorders><{p}tblLook {p}val="04A0" {p}firstRow="1" {p}lastRow="0" {p}firstColumn="1" {p}lastColumn="0" {p}noHBand="0" {p}noVBand="1"/></{p}tblPr>"#,
                    b("top"),
                    b("left"),
                    b("bottom"),
                    b("right"),
                    b("insideH"),
                    b("insideV")
                ));
            }
        }
        match (orig, part("tblGrid")) {
            (Some(o), Some(x)) if o.grid == t.grid => out.push_str(x),
            _ => {
                out.push_str(&format!("<{p}tblGrid>"));
                for w in &t.grid {
                    out.push_str(&format!(r#"<{p}gridCol {p}w="{w}"/>"#));
                }
                out.push_str(&format!("</{p}tblGrid>"));
            }
        }
        for r in &t.rows {
            match r {
                EditRow::Keep(s) => out.push_str(&self.xml[s.clone()]),
                EditRow::New {
                    like,
                    grid_before,
                    cells,
                } => {
                    // Abertura simples: a da linha modelo repetiria `w14:paraId`.
                    out.push_str(&format!("<{p}tr>"));
                    let mut old = Vec::new();
                    if let Some(s) = like {
                        if let Some(tr) = kid(&self.xml[s.clone()], &self.op, "trPr")? {
                            old = prop_kids(tr)?;
                        }
                    }
                    let gb = (*grid_before > 0)
                        .then(|| format!(r#"<{p}gridBefore {p}val="{grid_before}"/>"#));
                    let inner = merge_props(
                        &old,
                        &[
                            ("gridBefore", gb),
                            ("wBefore", None),
                            ("ins", None),
                            ("del", None),
                            ("trPrChange", None),
                        ],
                        TRPR_ORDER,
                        &self.op,
                    );
                    if !inner.is_empty() {
                        out.push_str(&format!("<{p}trPr>{inner}</{p}trPr>"));
                    }
                    for c in cells {
                        self.cell(c, &ts, out)?;
                    }
                    out.push_str(&format!("</{p}tr>"));
                }
            }
        }
        out.push_str(&format!("</{p}tbl>"));
        Ok(())
    }

    fn cell(&mut self, c: &EditCell, ts: &TableStyle, out: &mut String) -> Result<(), Error> {
        let p = self.p.clone();
        match c {
            EditCell::Keep(s) => out.push_str(&self.xml[s.clone()]),
            EditCell::New {
                like,
                width,
                grid_span,
                v_merge,
                blocks,
            } => {
                out.push_str(&format!("<{p}tc>"));
                let mut old = Vec::new();
                if let Some(s) = like {
                    if let Some(tc) = kid(&self.xml[s.clone()], &self.op, "tcPr")? {
                        old = prop_kids(tc)?;
                    }
                }
                let mut ch: Vec<(&str, Option<String>)> = vec![
                    (
                        "gridSpan",
                        (*grid_span > 1).then(|| format!(r#"<{p}gridSpan {p}val="{grid_span}"/>"#)),
                    ),
                    ("hMerge", None),
                    ("cellIns", None),
                    ("cellDel", None),
                    ("cellMerge", None),
                    ("tcPrChange", None),
                    (
                        "vMerge",
                        match v_merge {
                            VMerge::None => None,
                            VMerge::Restart => Some(format!(r#"<{p}vMerge {p}val="restart"/>"#)),
                            VMerge::Continue => Some(format!("<{p}vMerge/>")),
                        },
                    ),
                ];
                if let Some(w) = width {
                    ch.push((
                        "tcW",
                        Some(format!(r#"<{p}tcW {p}w="{w}" {p}type="dxa"/>"#)),
                    ));
                }
                let inner = merge_props(&old, &ch, TCPR_ORDER, &self.op);
                if !inner.is_empty() {
                    out.push_str(&format!("<{p}tcPr>{inner}</{p}tcPr>"));
                }
                // A célula termina sempre num parágrafo.
                let mut last_para = false;
                for b in blocks {
                    last_para = self.block(b, Some(ts), out)?;
                }
                if !last_para {
                    out.push_str(&format!("<{p}p/>"));
                }
                out.push_str(&format!("</{p}tc>"));
            }
        }
        Ok(())
    }

    // ------------------------------------------------------- partes de apoio

    fn finish(
        &mut self,
        pkg: &mut Package,
        changed: &mut HashMap<String, Vec<u8>>,
    ) -> Result<(), Error> {
        let main = self.doc.main.clone();
        let rels_part = rels_name(&main);
        // Numeração.
        if !self.x.abs.is_empty() || !self.x.nums.is_empty() {
            let numbering_part = self
                .doc
                .rels
                .iter()
                .find(|r| !r.external && r.kind.ends_with("/numbering"))
                .map(|r| r.target.clone())
                .filter(|t| pkg.has(t));
            match numbering_part {
                Some(part) => {
                    // Escritas com o prefixo do documento; a parte pode usar outro.
                    let (xml, np) = with_prefix(&pkg.read(&part)?)?;
                    let abs = reprefix(&self.x.abs, &self.p, &np);
                    let nums = reprefix(&self.x.nums, &self.p, &np);
                    changed.insert(part, add_numbering(&xml, &abs, &nums)?);
                }
                None => {
                    let dir = dir_slash(&main);
                    let mut k = 1;
                    let part = loop {
                        let name = if k == 1 {
                            format!("{dir}numbering.xml")
                        } else {
                            format!("{dir}numbering{k}.xml")
                        };
                        if !self.package_names.contains(&name) {
                            break name;
                        }
                        k += 1;
                    };
                    let xml = format!(
                        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>{}<w:numbering xmlns:w="{NS_W}">{}{}</w:numbering>"#,
                        "\n",
                        reprefix(&self.x.abs, &self.p, "w:"),
                        reprefix(&self.x.nums, &self.p, "w:"),
                    );
                    let rid = self.rid()?;
                    self.x.rels.push_str(&format!(
                        r#"<Relationship Id="{rid}" Type="{REL_NUMBERING}" Target="{}"/>"#,
                        relative(&main, &part)
                    ));
                    let ct = match changed.remove("[Content_Types].xml") {
                        Some(x) => x,
                        None => pkg.read("[Content_Types].xml")?,
                    };
                    changed.insert(
                        "[Content_Types].xml".into(),
                        append_child(
                            &ct,
                            &format!(
                                r#"<Override PartName="/{part}" ContentType="{CT_NUMBERING}"/>"#
                            ),
                        )?,
                    );
                    changed.insert(part, xml.into_bytes());
                }
            }
        }
        // Estilos usados pela primeira vez.
        if !self.x.styles.is_empty() {
            if let Some(part) = self
                .doc
                .rels
                .iter()
                .find(|r| !r.external && r.kind.ends_with("/styles"))
                .map(|r| r.target.clone())
                .filter(|t| pkg.has(t))
            {
                let (mut xml, sp) = with_prefix(&pkg.read(&part)?)?;
                for s in &self.x.styles {
                    xml = append_child(&xml, &super::blank::style_xml(s, &sp))?;
                }
                changed.insert(part, xml);
            }
        }
        // Imagens novas.
        for (name, data) in std::mem::take(&mut self.x.media) {
            changed.insert(name, data);
        }
        if !self.x.exts.is_empty() {
            let mut ct = match changed.remove("[Content_Types].xml") {
                Some(x) => x,
                None => pkg.read("[Content_Types].xml")?,
            };
            let have = content_defaults(&ct)?;
            let mut exts: Vec<&str> = self.x.exts.iter().copied().collect();
            exts.sort();
            for ext in exts {
                if !have.contains(ext) {
                    ct = append_child(
                        &ct,
                        &format!(r#"<Default Extension="{ext}" ContentType="image/{ext}"/>"#),
                    )?;
                }
            }
            changed.insert("[Content_Types].xml".into(), ct);
        }
        // Relações.
        if !self.x.rels.is_empty() {
            let xml = if pkg.has(&rels_part) {
                append_child(&pkg.read(&rels_part)?, &self.x.rels)?
            } else {
                format!(
                    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>{}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}</Relationships>"#,
                    "\n", self.x.rels
                )
                .into_bytes()
            };
            changed.insert(rels_part, xml);
        }
        Ok(())
    }
}

/// Troca o prefixo de XML gerado pelo Papeo (sem texto livre dentro).
/// Os dois prefixos nunca são vazios (ver [`with_prefix`]).
fn reprefix(x: &str, from: &str, to: &str) -> String {
    if from == to || from.is_empty() || to.is_empty() {
        return x.to_string();
    }
    x.replace(&format!("</{from}"), &format!("</{to}"))
        .replace(&format!("<{from}"), &format!("<{to}"))
        .replace(&format!(" {from}"), &format!(" {to}"))
}

/// Raiz cujo namespace é o padrão (sem prefixo): onde pôr a declaração de
/// `xmlns:w` com o mesmo endereço, para o XML novo usar `w:`. `None` quando
/// `w` já está declarado com esse endereço; erro se `w` aponta outro.
fn prefix_decl(xml: &[u8]) -> Result<(usize, Option<String>), Error> {
    let s = std::str::from_utf8(xml).map_err(corrupt)?;
    let mut rd = Reader::from_str(s);
    loop {
        let at = rd.buffer_position() as usize;
        match rd.read_event().map_err(corrupt)? {
            Event::Start(e) | Event::Empty(e) => {
                let uri = attr_raw(&e, "xmlns").unwrap_or_else(|| NS_W.to_string());
                if let Some(w) = attr_raw(&e, "xmlns:w") {
                    return if w == uri {
                        Ok((0, None))
                    } else {
                        Err(bad("unsupported namespace prefixes"))
                    };
                }
                let name_end = at + 1 + e.name().as_ref().len();
                return Ok((name_end, Some(format!(r#" xmlns:w="{}""#, escape(&uri)))));
            }
            Event::Eof => return Err(corrupt("empty part")),
            _ => {}
        }
    }
}

/// Abertura original com o prefixo do XML novo (`<p …>` → `<w:p …>`).
fn retag(tag: &str, from: &str, to: &str) -> String {
    match tag.strip_prefix('<').and_then(|t| t.strip_prefix(from)) {
        Some(rest) if from != to => format!("<{to}{rest}"),
        _ => tag.to_string(),
    }
}

/// Atributo pelo nome exato (com prefixo).
fn attr_raw(e: &BytesStart, name: &str) -> Option<String> {
    e.attributes()
        .with_checks(false)
        .flatten()
        .find(|a| a.key.as_ref() == name)
        .and_then(|a| {
            a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(|v| v.into_owned())
        })
}

/// A parte e o prefixo do namespace principal dela; raiz sem prefixo
/// ganha a declaração de `w:`.
fn with_prefix(xml: &[u8]) -> Result<(Vec<u8>, String), Error> {
    let p = root_prefix(xml)?;
    if !p.is_empty() {
        return Ok((xml.to_vec(), p));
    }
    let (at, decl) = prefix_decl(xml)?;
    let mut out = xml.to_vec();
    if let Some(d) = decl {
        out.splice(at..at, d.into_bytes());
    }
    Ok((out, "w:".into()))
}

fn block_src(b: &Block) -> Span {
    match b {
        Block::Paragraph(p) => p.src.clone(),
        Block::Table(t) => t.src.clone(),
        Block::Kept(k) => k.src.clone(),
    }
}

/// Fechamento de um elemento pela abertura (`<w:hyperlink …>`).
fn close_of(tag: &str) -> String {
    let name: String = tag[1..]
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '>' && *c != '/')
        .collect();
    format!("</{name}>")
}

/// Prefixo do elemento raiz de uma parte (`w:`).
fn root_prefix(xml: &[u8]) -> Result<String, Error> {
    let s = std::str::from_utf8(xml).map_err(corrupt)?;
    let mut rd = Reader::from_str(s);
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Start(e) | Event::Empty(e) => {
                let name = e.name();
                let n: &str = name.as_ref();
                return Ok(n
                    .rsplit_once(':')
                    .map(|(p, _)| format!("{p}:"))
                    .unwrap_or_default());
            }
            Event::Eof => return Err(corrupt("empty part")),
            _ => {}
        }
    }
}

/// Extensões com `Default` no `[Content_Types].xml` (minúsculas).
fn content_defaults(xml: &[u8]) -> Result<HashSet<String>, Error> {
    let s = std::str::from_utf8(xml).map_err(corrupt)?;
    let mut rd = Reader::from_str(s);
    let mut out = HashSet::new();
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "Default" => {
                if let Some(x) = attr(&e, "Extension") {
                    out.insert(x.to_ascii_lowercase());
                }
            }
            Event::Eof => return Ok(out),
            _ => {}
        }
    }
}

/// Pasta de uma parte com a barra (`word/`), ou nada na raiz.
fn dir_slash(part: &str) -> String {
    match dir_of(part) {
        "" => String::new(),
        d => format!("{d}/"),
    }
}

/// Alvo de relação relativo à pasta da parte de origem.
fn relative(from_part: &str, target: &str) -> String {
    let dir = dir_slash(from_part);
    match target.strip_prefix(dir.as_str()) {
        Some(rest) if !dir.is_empty() => rest.to_string(),
        _ if dir.is_empty() => target.to_string(),
        _ => format!("/{target}"),
    }
}

/// Recuo de um nível de lista nova (twips): esquerda e deslocamento.
fn new_list_indent(level: u8) -> (i32, i32) {
    (720 * (i32::from(level.min(8)) + 1), 360)
}

fn abstract_xml(p: &str, id: u32, bullet: bool) -> String {
    let mut s = format!(
        r#"<{p}abstractNum {p}abstractNumId="{id}"><{p}multiLevelType {p}val="hybridMultilevel"/>"#
    );
    for i in 0..9u8 {
        let (left, hanging) = new_list_indent(i);
        let (fmt, text) = if bullet {
            ("bullet", ["•", "◦", "▪"][usize::from(i % 3)].to_string())
        } else {
            (
                ["decimal", "lowerLetter", "lowerRoman"][usize::from(i % 3)],
                format!("%{}.", i + 1),
            )
        };
        s.push_str(&format!(
            r#"<{p}lvl {p}ilvl="{i}"><{p}start {p}val="1"/><{p}numFmt {p}val="{fmt}"/><{p}lvlText {p}val="{text}"/><{p}lvlJc {p}val="left"/><{p}pPr><{p}ind {p}left="{left}" {p}hanging="{hanging}"/></{p}pPr></{p}lvl>"#
        ));
    }
    s.push_str(&format!("</{p}abstractNum>"));
    s
}

/// Acrescenta definições e listas: `abstractNum` antes do primeiro `num`
/// (ordem do esquema), `num` antes de `numIdMacAtCleanup` ou do fim.
fn add_numbering(xml: &[u8], abs: &str, nums: &str) -> Result<Vec<u8>, Error> {
    let s = std::str::from_utf8(xml).map_err(corrupt)?;
    let mut rd = Reader::from_str(s);
    let mut first_num = None;
    let mut cleanup = None;
    let mut root_end = None;
    let mut depth = 0;
    loop {
        let at = rd.buffer_position() as usize;
        match rd.read_event().map_err(corrupt)? {
            Event::Start(e) => {
                depth += 1;
                if depth == 2 {
                    match e.local_name().as_ref() {
                        "num" if first_num.is_none() => first_num = Some(at),
                        "numIdMacAtCleanup" if cleanup.is_none() => cleanup = Some(at),
                        _ => {}
                    }
                }
            }
            Event::Empty(e) => {
                if depth == 1 {
                    match e.local_name().as_ref() {
                        "num" if first_num.is_none() => first_num = Some(at),
                        "numIdMacAtCleanup" if cleanup.is_none() => cleanup = Some(at),
                        _ => {}
                    }
                }
            }
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    root_end = Some(at);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let end = root_end.ok_or_else(|| corrupt("numbering not closed"))?;
    let num_at = cleanup.unwrap_or(end);
    let abs_at = first_num.unwrap_or(num_at);
    let mut out = String::with_capacity(s.len() + abs.len() + nums.len());
    out.push_str(&s[..abs_at]);
    out.push_str(abs);
    out.push_str(&s[abs_at..num_at]);
    out.push_str(nums);
    out.push_str(&s[num_at..]);
    Ok(out.into_bytes())
}

/// Imagem original com o tamanho trocado (`wp:extent` e `a:ext` do
/// `a:xfrm`). VML fica como está.
fn resize(x: &str, cx: u64, cy: u64) -> Result<String, Error> {
    let mut rd = Reader::from_str(x);
    let mut out = String::with_capacity(x.len());
    let mut last = 0;
    let mut stack: Vec<String> = Vec::new();
    loop {
        let at = rd.buffer_position() as usize;
        let ev = rd.read_event().map_err(corrupt)?;
        let end = rd.buffer_position() as usize;
        let (e, empty): (BytesStart, bool) = match &ev {
            Event::Start(e) => (e.clone(), false),
            Event::Empty(e) => (e.clone(), true),
            Event::End(_) => {
                stack.pop();
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        let name = e.local_name().as_ref().to_string();
        let swap = name == "extent" || (name == "ext" && stack.last().is_some_and(|p| p == "xfrm"));
        if swap {
            out.push_str(&x[last..at]);
            out.push_str(&tag_with(
                &e,
                &[("cx", Some(cx.to_string())), ("cy", Some(cy.to_string()))],
                empty,
            ));
            last = end;
        }
        if !empty {
            stack.push(name);
        }
    }
    out.push_str(&x[last..]);
    Ok(out)
}

fn new_drawing(p: &str, rid: &str, id: u32, cx: u64, cy: u64, alt: &str) -> String {
    // Em atributo, tabulação e quebra de linha viram espaço no leitor de XML:
    // saem como referência de caractere para chegarem intactas.
    let alt = escape(&clean(alt))
        .replace('\n', "&#10;")
        .replace('\t', "&#9;");
    format!(
        concat!(
            r#"<{p}drawing><wp:inline distT="0" distB="0" distL="0" distR="0" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing">"#,
            r#"<wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/>"#,
            r#"<wp:docPr id="{id}" name="Imagem {id}" descr="{alt}"/>"#,
            r#"<wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" noChangeAspect="1"/></wp:cNvGraphicFramePr>"#,
            r#"<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
            r#"<pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="0" name="Imagem {id}"/><pic:cNvPicPr/></pic:nvPicPr>"#,
            r#"<pic:blipFill><a:blip r:embed="{rid}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>"#,
            r#"<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>"#,
            r#"</pic:pic></a:graphicData></a:graphic></wp:inline></{p}drawing>"#
        ),
        p = p,
        cx = cx,
        cy = cy,
        id = id,
        alt = alt,
        rid = rid
    )
}

/// Estilos do Word que o Papeo sabe criar quando o documento não os tem.
fn builtin_style_name(id: &str) -> Option<&'static str> {
    super::blank::BUILTIN.iter().copied().find(|b| *b == id)
}

/// Diferenças de parágrafo viram filhos do `pPr`.
fn para_changes(
    p: &str,
    want: &ParaFmt,
    r: &ParaFmt,
    ch: &mut Vec<(&'static str, Option<String>)>,
) {
    if want.align != r.align {
        let v = match want.align {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
            Align::Justify => "both",
        };
        ch.push(("jc", Some(format!(r#"<{p}jc {p}val="{v}"/>"#))));
    }
    let tw = |v: i32| v.clamp(-31_680, 31_680);
    let sp = |v: u32| v.min(31_680);
    if (want.ind_left, want.ind_right, want.ind_first) != (r.ind_left, r.ind_right, r.ind_first) {
        let first = if want.ind_first < 0 {
            format!(r#"{p}hanging="{}""#, tw(want.ind_first).unsigned_abs())
        } else {
            format!(r#"{p}firstLine="{}""#, tw(want.ind_first))
        };
        ch.push((
            "ind",
            Some(format!(
                r#"<{p}ind {p}left="{}" {p}right="{}" {first}/>"#,
                tw(want.ind_left),
                tw(want.ind_right)
            )),
        ));
    }
    if (want.space_before, want.space_after, want.line) != (r.space_before, r.space_after, r.line) {
        let (line, rule) = match want.line {
            Some((v, LineRule::Auto)) => (v.clamp(1, 31_680), "auto"),
            Some((v, LineRule::AtLeast)) => (v.clamp(1, 31_680), "atLeast"),
            Some((v, LineRule::Exact)) => (v.clamp(1, 31_680), "exact"),
            None => (240, "auto"),
        };
        ch.push((
            "spacing",
            Some(format!(
                r#"<{p}spacing {p}before="{}" {p}after="{}" {p}line="{line}" {p}lineRule="{rule}"/>"#,
                sp(want.space_before),
                sp(want.space_after)
            )),
        ));
    }
    let toggles: [(&'static str, bool, bool); 5] = [
        ("keepNext", want.keep_next, r.keep_next),
        ("keepLines", want.keep_lines, r.keep_lines),
        (
            "pageBreakBefore",
            want.page_break_before,
            r.page_break_before,
        ),
        ("widowControl", want.widow_control, r.widow_control),
        ("bidi", want.bidi, r.bidi),
    ];
    for (name, w, o) in toggles {
        if w != o {
            ch.push((name, Some(on_off(p, name, w))));
        }
    }
    if want.outline != r.outline {
        let v = want.outline.map_or(9, |o| o.min(9));
        ch.push((
            "outlineLvl",
            Some(format!(r#"<{p}outlineLvl {p}val="{v}"/>"#)),
        ));
    }
    if want.shading != r.shading {
        ch.push((
            "shd",
            Some(match want.shading.as_deref().filter(|v| hex_ok(v)) {
                Some(v) => format!(r#"<{p}shd {p}val="clear" {p}color="auto" {p}fill="{v}"/>"#),
                None => format!(r#"<{p}shd {p}val="clear" {p}color="auto" {p}fill="auto"/>"#),
            }),
        ));
    }
}

/// Diferenças de caractere viram filhos do `rPr`.
fn run_changes(p: &str, want: &RunFmt, r: &RunFmt, ch: &mut Vec<(&'static str, Option<String>)>) {
    if want.style != r.style {
        ch.push((
            "rStyle",
            want.style
                .as_ref()
                .map(|s| format!(r#"<{p}rStyle {p}val="{}"/>"#, escape(s))),
        ));
    }
    if want.font != r.font {
        ch.push((
            "rFonts",
            want.font.as_ref().map(|f| {
                let f = escape(f);
                format!(
                    r#"<{p}rFonts {p}ascii="{f}" {p}hAnsi="{f}" {p}eastAsia="{f}" {p}cs="{f}"/>"#
                )
            }),
        ));
    }
    if want.size != r.size {
        match want.size.map(|s| s.clamp(2, 3276)) {
            Some(s) => {
                ch.push(("sz", Some(format!(r#"<{p}sz {p}val="{s}"/>"#))));
                ch.push(("szCs", Some(format!(r#"<{p}szCs {p}val="{s}"/>"#))));
            }
            None => {
                ch.push(("sz", None));
                ch.push(("szCs", None));
            }
        }
    }
    let pairs: [(&'static str, &'static str, bool, bool); 2] = [
        ("b", "bCs", want.bold, r.bold),
        ("i", "iCs", want.italic, r.italic),
    ];
    for (a, b, w, o) in pairs {
        if w != o {
            ch.push((a, Some(on_off(p, a, w))));
            ch.push((b, Some(on_off(p, b, w))));
        }
    }
    let toggles: [(&'static str, bool, bool); 5] = [
        ("strike", want.strike, r.strike),
        ("dstrike", want.double_strike, r.double_strike),
        ("caps", want.caps, r.caps),
        ("smallCaps", want.small_caps, r.small_caps),
        ("vanish", want.hidden, r.hidden),
    ];
    for (name, w, o) in toggles {
        if w != o {
            ch.push((name, Some(on_off(p, name, w))));
        }
    }
    if want.underline != r.underline {
        let v = underline_kind(want.underline.as_deref().unwrap_or("none"));
        ch.push(("u", Some(format!(r#"<{p}u {p}val="{v}"/>"#))));
    }
    if want.color != r.color {
        let v = want
            .color
            .as_deref()
            .filter(|v| hex_ok(v))
            .unwrap_or("auto");
        ch.push(("color", Some(format!(r#"<{p}color {p}val="{v}"/>"#))));
    }
    if want.highlight != r.highlight {
        match want.highlight.as_deref().filter(|v| hex_ok(v)) {
            Some(v) => match highlight_name(v) {
                Some(n) => {
                    ch.push((
                        "highlight",
                        Some(format!(r#"<{p}highlight {p}val="{n}"/>"#)),
                    ));
                    ch.push(("shd", None));
                }
                None => {
                    ch.push(("highlight", None));
                    ch.push((
                        "shd",
                        Some(format!(
                            r#"<{p}shd {p}val="clear" {p}color="auto" {p}fill="{v}"/>"#
                        )),
                    ));
                }
            },
            None => {
                ch.push((
                    "highlight",
                    Some(format!(r#"<{p}highlight {p}val="none"/>"#)),
                ));
                ch.push(("shd", None));
            }
        }
    }
    if want.vert != r.vert {
        let v = match want.vert {
            VertAlign::Baseline => "baseline",
            VertAlign::Super => "superscript",
            VertAlign::Sub => "subscript",
        };
        ch.push((
            "vertAlign",
            Some(format!(r#"<{p}vertAlign {p}val="{v}"/>"#)),
        ));
    }
    if want.lang != r.lang {
        ch.push((
            "lang",
            want.lang
                .as_ref()
                .map(|l| format!(r#"<{p}lang {p}val="{}"/>"#, escape(l))),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_refuse_to_wrap_at_the_u32_limit() {
        let mut n = u32::MAX - 2;
        assert_eq!(bump(&mut n).unwrap(), u32::MAX - 2);
        assert_eq!(bump(&mut n).unwrap(), u32::MAX - 1);
        // O limite pode já estar em uso (os contadores saturam): recusa.
        assert!(matches!(bump(&mut n), Err(Error::BadEdit(_))));
        assert_eq!(n, u32::MAX);
        assert!(bump(&mut n).is_err());
    }

    #[test]
    fn image_alt_keeps_tabs_and_line_breaks_in_the_attribute() {
        let xml = new_drawing("w:", "rId9", 7, 10, 10, "a\nb\tc <d>");
        assert!(xml.contains(r#"descr="a&#10;b&#9;c &lt;d&gt;""#), "{xml}");
        assert!(!xml.contains('\n') && !xml.contains('\t'));
    }
}
