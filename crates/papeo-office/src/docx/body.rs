//! Histórias do documento (corpo, cabeçalhos, rodapés, notas, comentários):
//! blocos, parágrafos e itens com o intervalo de origem de cada um.

use std::collections::{HashMap, HashSet};

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use super::model::*;
use super::numbering::{symbol_char, Counter, Numbering};
use super::props::{borders, children, local, num, on_off, skip, twips, PPr, RPr, SectRaw};
use super::styles::{Styles, TableStyle};
use super::Theme;
use crate::error::{corrupt, Error};
use crate::package::Rel;
use crate::xml::{attr, push_ref};

type Rd<'a> = Reader<&'a [u8]>;

/// Teto de colunas de grade de uma célula ou recuo de linha (o Word usa até
/// 63; arquivo hostil não aloca uma grade gigante).
const MAX_GRID: u32 = 1000;

/// Profundidade máxima de tabelas e blocos aninhados (arquivo hostil).
const MAX_DEPTH: u32 = 64;

/// Teto do nome de marcador guardado (o Word usa até 40 caracteres).
const MAX_BOOKMARK_NAME: usize = 256;

/// O que as histórias acumulam juntas.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    pub links: Vec<LinkTarget>,
    /// Abertura original de cada link (`<w:hyperlink …>`), para regravar.
    pub link_tags: Vec<String>,
    /// Início dos itens do corpo que ficam dentro de um `w:r` (imagem,
    /// chamada de nota…) → o `w:rPr` desse trecho: regravados dentro de um
    /// trecho novo com a mesma formatação.
    pub in_run: HashMap<usize, Option<Span>>,
    /// Intervalo de cada link no corpo (`None`: link de outra parte).
    pub link_spans: Vec<Option<Span>>,
    /// Campo que atravessa parágrafos do corpo: parágrafo → grupo (o id do
    /// primeiro parágrafo do campo).
    pub field_groups: HashMap<u32, u32>,
    pub next_id: u32,
    pub footnotes: u32,
    pub endnotes: u32,
    pub sections: Vec<SectRaw>,
    pub images: HashSet<String>,
    /// Número mostrado de cada nota, pela ordem da chamada no corpo.
    pub note_numbers: HashMap<(bool, i64), u32>,
}

#[derive(Debug)]
struct Field {
    instr: String,
    result: String,
    in_result: bool,
    fmt: Option<RunFmt>,
    start: usize,
    /// Contêiner do `begin` (link, revisão…), pelo número único dele.
    cont: u32,
    /// Parágrafo onde começou; `u32::MAX` depois que atravessou um.
    para: u32,
}

/// Estado de um parágrafo em leitura.
struct PState {
    id: u32,
    items: Vec<Inline>,
    /// Formatação de base dos trechos (padrões, tabela e estilo).
    base: RPr,
    lock: Option<Lock>,
}

#[derive(Clone, Default)]
struct Wrap {
    link: Option<u32>,
    rev: Option<Revision>,
}

pub(crate) struct Story<'a> {
    pub styles: &'a Styles,
    pub numbering: &'a Numbering,
    pub theme: &'a Theme,
    pub rels: HashMap<String, Rel>,
    pub shared: &'a mut Shared,
    /// Corpo (conta notas e guarda seções) ou outra história.
    pub body: bool,
    /// Nota em leitura (para `footnoteRef`).
    pub note: Option<(NoteKind, i64)>,
    counter: Counter,
    fields: Vec<Field>,
    table: Option<TableStyle>,
    depth: u32,
    /// Contêiner em linha atual e o último número dado (um por entrada).
    cont: u32,
    conts: u32,
    /// Grupo do campo aberto que atravessa parágrafos.
    group: u32,
}

/// Texto de um elemento aberto (`w:t`, `w:instrText`).
fn text_of(rd: &mut Rd, open: bool) -> Result<String, Error> {
    let mut s = String::new();
    if !open {
        return Ok(s);
    }
    let mut depth = 1u32;
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Text(t) => s.push_str(&t.xml10_content()),
            Event::CData(t) => s.push_str(&t.xml10_content()),
            Event::GeneralRef(r) => push_ref(&mut s, &r),
            Event::Start(_) => depth += 1,
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    return Ok(s);
                }
            }
            Event::Eof => return Err(corrupt("unexpected end of XML")),
            _ => {}
        }
    }
}

/// Varredura de um elemento opaco (desenho, VML, controle, equação).
#[derive(Default)]
struct Scan {
    text: String,
    embed: Option<String>,
    link: Option<String>,
    uri: String,
    cx: u64,
    cy: u64,
    anchor: bool,
    descr: String,
    title: String,
    textbox: bool,
    vml_image: Option<String>,
    vml_size: Option<(f64, f64)>,
    chart: bool,
}

/// `width:72pt;height:36pt` → (72, 36) em pontos.
fn vml_size(style: &str) -> Option<(f64, f64)> {
    let mut w = None;
    let mut h = None;
    for decl in style.split(';') {
        let Some((k, v)) = decl.split_once(':') else {
            continue;
        };
        let v = v.trim();
        let pt = if let Some(n) = v.strip_suffix("pt") {
            n.trim().parse::<f64>().ok()
        } else if let Some(n) = v.strip_suffix("in") {
            n.trim().parse::<f64>().ok().map(|x| x * 72.0)
        } else if let Some(n) = v.strip_suffix("px") {
            n.trim().parse::<f64>().ok().map(|x| x * 0.75)
        } else {
            None
        };
        match k.trim() {
            "width" => w = pt,
            "height" => h = pt,
            _ => {}
        }
    }
    Some((w?, h?))
}

fn scan(rd: &mut Rd, open: bool, first: &BytesStart, s: &mut Scan) -> Result<(), Error> {
    scan_elem(first, s);
    if !open {
        return Ok(());
    }
    let mut depth = 1u32;
    let mut in_t = 0u32;
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Start(e) => {
                let name = e.local_name();
                match name.as_ref() {
                    "Fallback" | "sdtPr" | "sdtEndPr" | "rPr" | "pPr" | "rt" | "instrText"
                    | "delText" => {
                        skip(rd)?;
                        continue;
                    }
                    "t" => in_t += 1,
                    _ => scan_elem(&e, s),
                }
                depth += 1;
            }
            Event::Empty(e) => {
                match e.local_name().as_ref() {
                    "tab" if !s.text.is_empty() => s.text.push('\t'),
                    "br" | "cr" if !s.text.is_empty() => s.text.push('\n'),
                    _ => {}
                }
                scan_elem(&e, s)
            }
            Event::Text(t) if in_t > 0 => s.text.push_str(&t.xml10_content()),
            Event::GeneralRef(r) if in_t > 0 => push_ref(&mut s.text, &r),
            Event::End(e) => {
                match e.local_name().as_ref() {
                    "t" => in_t = in_t.saturating_sub(1),
                    "p" if !s.text.is_empty() && !s.text.ends_with('\n') => s.text.push('\n'),
                    _ => {}
                }
                depth -= 1;
                if depth == 0 {
                    while s.text.ends_with('\n') {
                        s.text.pop();
                    }
                    return Ok(());
                }
            }
            Event::Eof => return Err(corrupt("unexpected end of XML")),
            _ => {}
        }
    }
}

fn scan_elem(e: &BytesStart, s: &mut Scan) {
    match e.local_name().as_ref() {
        "anchor" => s.anchor = true,
        "extent" if s.cx == 0 => {
            s.cx = num(e, "cx").unwrap_or(0);
            s.cy = num(e, "cy").unwrap_or(0);
        }
        "docPr" => {
            s.descr = attr(e, "descr").unwrap_or_default();
            s.title = attr(e, "title").unwrap_or_default();
        }
        "graphicData" if s.uri.is_empty() => s.uri = attr(e, "uri").unwrap_or_default(),
        "blip" => {
            if s.embed.is_none() {
                s.embed = attr(e, "embed").filter(|v| !v.is_empty());
            }
            if s.link.is_none() {
                s.link = attr(e, "link").filter(|v| !v.is_empty());
            }
        }
        "txbx" | "txbxContent" | "textbox" => s.textbox = true,
        "chart" => s.chart = true,
        "imagedata" if s.vml_image.is_none() => s.vml_image = attr(e, "id"),
        _ => {
            if s.vml_size.is_none() {
                if let Some(st) = attr(e, "style") {
                    s.vml_size = vml_size(&st);
                }
            }
        }
    }
}

impl<'a> Story<'a> {
    /// Começo de uma nota ou comentário: campo aberto não passa adiante.
    pub fn reset_fields(&mut self) {
        self.fields.clear();
    }

    pub fn new(
        styles: &'a Styles,
        numbering: &'a Numbering,
        theme: &'a Theme,
        rels: Vec<Rel>,
        shared: &'a mut Shared,
        body: bool,
    ) -> Story<'a> {
        Story {
            styles,
            numbering,
            theme,
            rels: rels.into_iter().map(|r| (r.id.clone(), r)).collect(),
            shared,
            body,
            note: None,
            counter: Counter::default(),
            fields: Vec::new(),
            table: None,
            depth: 0,
            cont: 0,
            conts: 0,
            group: 0,
        }
    }

    fn id(&mut self) -> u32 {
        self.shared.next_id += 1;
        self.shared.next_id
    }

    /// Blocos dentro de um elemento aberto (corpo, célula, `sdtContent`…).
    pub fn blocks(&mut self, rd: &mut Rd) -> Result<Vec<Block>, Error> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(corrupt("nesting too deep"));
        }
        let mut out = Vec::new();
        loop {
            let at = rd.buffer_position() as usize;
            let (e, open) = match rd.read_event().map_err(corrupt)? {
                Event::Start(e) => (e.into_owned(), true),
                Event::Empty(e) => (e.into_owned(), false),
                Event::End(_) => break,
                Event::Eof => return Err(corrupt("unexpected end of XML")),
                _ => continue,
            };
            match e.local_name().as_ref() {
                "p" => out.push(Block::Paragraph(self.paragraph(rd, at, open)?)),
                "tbl" if open => out.push(Block::Table(self.table(rd, at)?)),
                "sdt" if open => {
                    let id = self.id();
                    let blocks = self.sdt_blocks(rd)?;
                    let end = rd.buffer_position() as usize;
                    out.push(Block::Kept(KeptBlock {
                        id,
                        src: at..end,
                        kind: KeptKind::ContentControl,
                        blocks,
                    }));
                }
                "customXml" | "smartTag" if open => {
                    let inner = self.blocks(rd)?;
                    out.extend(inner);
                }
                "sectPr" => {
                    let s = SectRaw::parse(rd, &e, open)?;
                    if self.body {
                        self.shared.sections.push(s);
                    }
                }
                "altChunk" => {
                    if open {
                        skip(rd)?;
                    }
                    let id = self.id();
                    out.push(Block::Kept(KeptBlock {
                        id,
                        src: at..rd.buffer_position() as usize,
                        kind: KeptKind::Embedded,
                        blocks: Vec::new(),
                    }));
                }
                "bookmarkStart"
                | "bookmarkEnd"
                | "commentRangeStart"
                | "commentRangeEnd"
                | "permStart"
                | "permEnd"
                | "proofErr"
                | "moveFromRangeStart"
                | "moveFromRangeEnd"
                | "moveToRangeStart"
                | "moveToRangeEnd"
                | "customXmlInsRangeStart"
                | "customXmlInsRangeEnd"
                | "customXmlDelRangeStart"
                | "customXmlDelRangeEnd"
                | "tblPr"
                | "tblGrid"
                | "tcPr"
                | "sdtPr"
                | "sdtEndPr" => {
                    if open {
                        skip(rd)?;
                    }
                }
                other => {
                    let name = other.to_string();
                    let mut s = Scan::default();
                    scan(rd, open, &e, &mut s)?;
                    let id = self.id();
                    let text = s.text;
                    let blocks = if text.is_empty() {
                        Vec::new()
                    } else {
                        vec![self.plain_paragraph(text)]
                    };
                    out.push(Block::Kept(KeptBlock {
                        id,
                        src: at..rd.buffer_position() as usize,
                        kind: KeptKind::Unknown(name),
                        blocks,
                    }));
                }
            }
        }
        self.depth -= 1;
        Ok(out)
    }

    /// Parágrafo só para mostrar texto de um bloco travado.
    fn plain_paragraph(&mut self, text: String) -> Block {
        let id = self.id();
        let (ppr, rpr) = self.para_base(None);
        let fmt = rpr.resolve(self.theme);
        Block::Paragraph(Paragraph {
            id,
            src: 0..0,
            style: None,
            fmt: ppr.resolve(),
            mark_fmt: fmt.clone(),
            list: None,
            items: vec![Inline::Text {
                text,
                fmt,
                link: None,
                rev: None,
                src: 0..0,
            }],
            lock: None,
            mark_rev: None,
            section_end: None,
        })
    }

    /// `sdtContent` de um `sdt` de bloco (o resto é pulado).
    fn sdt_blocks(&mut self, rd: &mut Rd) -> Result<Vec<Block>, Error> {
        let mut blocks = Vec::new();
        loop {
            match rd.read_event().map_err(corrupt)? {
                Event::Start(e) if e.local_name().as_ref() == "sdtContent" => {
                    blocks.extend(self.blocks(rd)?);
                }
                Event::Start(_) => skip(rd)?,
                Event::End(_) => return Ok(blocks),
                Event::Eof => return Err(corrupt("unexpected end of XML")),
                _ => {}
            }
        }
    }

    /// `pPr`/`rPr` de base de um parágrafo: padrões, estilo da tabela e
    /// estilo do parágrafo.
    fn para_base(&self, style: Option<&str>) -> (PPr, RPr) {
        let mut p = self.styles.default_ppr.clone();
        let mut r = self.styles.default_rpr.clone();
        if let Some(t) = &self.table {
            p.merge(&t.ppr);
            r.merge(&t.rpr);
        }
        if let Some(id) = self.styles.para_id(style) {
            let (sp, sr) = self.styles.para(id);
            p.merge(&sp);
            r.merge(&sr);
        }
        (p, r)
    }

    fn paragraph(&mut self, rd: &mut Rd, at: usize, open: bool) -> Result<Paragraph, Error> {
        let id = self.id();
        let mut direct = PPr::default();
        let mut sect = None;
        let mut st = PState {
            id,
            items: Vec::new(),
            base: RPr::default(),
            lock: (!self.fields.is_empty()).then_some(Lock::Field),
        };
        if !self.fields.is_empty() && self.body {
            self.shared.field_groups.insert(id, self.group);
        }
        let mut based = false;
        if open {
            loop {
                let at = rd.buffer_position() as usize;
                let (e, open) = match rd.read_event().map_err(corrupt)? {
                    Event::Start(e) => (e.into_owned(), true),
                    Event::Empty(e) => (e.into_owned(), false),
                    Event::End(_) => break,
                    Event::Eof => return Err(corrupt("unexpected end of XML")),
                    _ => continue,
                };
                if e.local_name().as_ref() == "pPr" {
                    direct = PPr::parse(rd, open, Some(&mut sect))?;
                    continue;
                }
                if !based {
                    st.base = self.para_base(direct.style.as_deref()).1;
                    based = true;
                }
                self.inline(rd, at, &e, open, &mut st, &Wrap::default())?;
            }
        }
        let end = rd.buffer_position() as usize;
        // Campo que começou aqui e não terminou: atravessa parágrafos.
        if let Some(f) = self.fields.first_mut() {
            if f.para == id {
                st.items.push(Inline::Kept {
                    kind: KeptKind::Field(f.instr.trim().to_string()),
                    text: std::mem::take(&mut f.result),
                    fmt: f.fmt.clone().unwrap_or_default(),
                    // O parágrafo inteiro fica travado e é gravado como está.
                    src: at..end,
                });
                f.para = u32::MAX;
                lock_field(&mut st.lock);
                self.group = id;
                if self.body {
                    self.shared.field_groups.insert(id, id);
                }
            }
        }
        let style = direct.style.clone();
        let (mut ppr, base_r) = self.para_base(style.as_deref());
        let mut numpr = ppr.num.unwrap_or_default();
        if let Some(n) = direct.num {
            if n.num_id.is_some() {
                numpr.num_id = n.num_id;
            }
            if n.level.is_some() {
                numpr.level = n.level;
            }
        }
        let mut list = None;
        if let Some(num_id) = numpr.num_id.filter(|&n| n != 0) {
            let level = numpr.level.unwrap_or(0).min(8);
            if let Some(l) = self.numbering.level(self.styles, num_id, level) {
                ppr.merge(&l.ppr);
                let lvl_rpr = l.rpr.clone();
                if let Some((label, bullet)) =
                    self.numbering
                        .next(self.styles, &mut self.counter, num_id, level)
                {
                    let mut r = base_r.clone();
                    r.merge(&direct.mark);
                    r.merge(&lvl_rpr);
                    list = Some(ListMark {
                        num_id,
                        level,
                        label,
                        bullet,
                        fmt: r.resolve(self.theme),
                    });
                }
            }
        }
        ppr.merge(&direct);
        let mut mark = base_r;
        mark.merge(&direct.mark);
        if direct.changed || direct.mark.changed || direct.mark.mark_rev.is_some() {
            st.lock = Some(Lock::Revision);
        }
        let section_end = match sect {
            Some(s) if self.body => {
                self.shared.sections.push(s);
                Some(self.shared.sections.len() - 1)
            }
            _ => None,
        };
        Ok(Paragraph {
            id,
            src: at..end,
            style: style.filter(|s| self.styles.get(s).is_some()),
            fmt: ppr.resolve(),
            mark_fmt: mark.resolve(self.theme),
            list,
            items: st.items,
            lock: st.lock,
            mark_rev: direct.mark.mark_rev,
            section_end,
        })
    }

    /// Campo aberto que começou neste parágrafo: o conteúdo vai para ele.
    fn swallowing(&self, st: &PState) -> bool {
        self.fields.first().is_some_and(|f| f.para == st.id)
    }

    /// O conteúdo atual é resultado (visível) de todos os campos abertos.
    fn shown(&self) -> bool {
        self.fields.iter().all(|f| f.in_result)
    }

    fn push(&mut self, st: &mut PState, item: Inline) {
        if self.fields.is_empty() {
            st.items.push(item);
            return;
        }
        let shown = self.shown();
        if self.swallowing(st) {
            if shown {
                let f = &mut self.fields[0];
                match &item {
                    Inline::Text { text, fmt, .. } => {
                        if f.fmt.is_none() {
                            f.fmt = Some(fmt.clone());
                        }
                        f.result.push_str(text);
                    }
                    Inline::Tab { .. } => f.result.push('\t'),
                    Inline::Break { .. } => f.result.push('\n'),
                    _ => {}
                }
            }
            return;
        }
        // Campo que veio de um parágrafo anterior: só o resultado aparece.
        lock_field(&mut st.lock);
        if shown {
            st.items.push(item);
        }
    }

    /// Um item no nível do parágrafo (ou dentro de link, revisão…).
    fn inline(
        &mut self,
        rd: &mut Rd,
        at: usize,
        e: &BytesStart,
        open: bool,
        st: &mut PState,
        wrap: &Wrap,
    ) -> Result<(), Error> {
        let name = e.local_name();
        match name.as_ref() {
            "r" => return self.run(rd, at, open, st, wrap),
            "hyperlink" => {
                let target = attr(e, "id")
                    .and_then(|id| self.rels.get(&id))
                    .filter(|r| r.external)
                    .map(|r| LinkTarget::Url(r.target.clone()))
                    .or_else(|| attr(e, "anchor").map(LinkTarget::Anchor));
                let mut w = wrap.clone();
                if let Some(t) = target {
                    self.shared.links.push(t);
                    self.shared.link_tags.push(format!("<{}>", &e[..]));
                    self.shared.link_spans.push(None);
                    w.link = Some(self.shared.links.len() as u32 - 1);
                }
                self.container(rd, open, st, &w)?;
                if let (Some(i), true) = (w.link.filter(|_| w.link != wrap.link), self.body) {
                    self.shared.link_spans[i as usize] = Some(at..rd.buffer_position() as usize);
                }
                return Ok(());
            }
            "ins" | "moveTo" | "del" | "moveFrom" => {
                let kind = if matches!(name.as_ref(), "ins" | "moveTo") {
                    RevKind::Insert
                } else {
                    RevKind::Delete
                };
                st.lock = Some(Lock::Revision);
                let w = Wrap {
                    link: wrap.link,
                    rev: Some(Revision {
                        kind,
                        author: attr(e, "author").unwrap_or_default(),
                    }),
                };
                return self.container(rd, open, st, &w);
            }
            "smartTag" | "customXml" | "dir" | "bdo" => return self.container(rd, open, st, wrap),
            "bookmarkStart" | "bookmarkEnd" | "commentRangeStart" | "commentRangeEnd" => {
                if open {
                    skip(rd)?;
                }
                let kind = match name.as_ref() {
                    "bookmarkStart" => MarkKind::BookmarkStart,
                    "bookmarkEnd" => MarkKind::BookmarkEnd,
                    "commentRangeStart" => MarkKind::CommentStart,
                    _ => MarkKind::CommentEnd,
                };
                let name = (kind == MarkKind::BookmarkStart)
                    .then(|| attr(e, "name"))
                    .flatten()
                    .filter(|n| !n.is_empty() && n.len() <= MAX_BOOKMARK_NAME);
                let item = Inline::Mark {
                    kind,
                    id: num(e, "id"),
                    name,
                    src: at..rd.buffer_position() as usize,
                };
                self.push(st, item);
                return Ok(());
            }
            "fldSimple" => {
                let instr = attr(e, "instr").unwrap_or_default();
                let mut s = Scan::default();
                scan(rd, open, e, &mut s)?;
                let fmt = st.base.resolve(self.theme);
                let item = Inline::Kept {
                    kind: KeptKind::Field(instr.trim().to_string()),
                    text: s.text,
                    fmt,
                    src: at..rd.buffer_position() as usize,
                };
                self.push(st, item);
                return Ok(());
            }
            _ => {}
        }
        let kind = match name.as_ref() {
            "sdt" => Some(KeptKind::ContentControl),
            "oMath" | "oMathPara" => Some(KeptKind::Equation),
            "subDoc" => Some(KeptKind::SubDocument),
            "permStart"
            | "permEnd"
            | "proofErr"
            | "moveFromRangeStart"
            | "moveFromRangeEnd"
            | "moveToRangeStart"
            | "moveToRangeEnd"
            | "customXmlInsRangeStart"
            | "customXmlInsRangeEnd"
            | "customXmlDelRangeStart"
            | "customXmlDelRangeEnd" => None,
            other => Some(KeptKind::Unknown(other.to_string())),
        };
        let Some(kind) = kind else {
            if open {
                skip(rd)?;
            }
            let item = Inline::Mark {
                kind: MarkKind::Other,
                id: None,
                name: None,
                src: at..rd.buffer_position() as usize,
            };
            self.push(st, item);
            return Ok(());
        };
        let mut s = Scan::default();
        scan(rd, open, e, &mut s)?;
        let item = Inline::Kept {
            kind,
            text: s.text,
            fmt: st.base.resolve(self.theme),
            src: at..rd.buffer_position() as usize,
        };
        self.push(st, item);
        Ok(())
    }

    /// Filhos de um elemento que só embrulha itens (link, revisão…).
    fn container(
        &mut self,
        rd: &mut Rd,
        open: bool,
        st: &mut PState,
        wrap: &Wrap,
    ) -> Result<(), Error> {
        if !open {
            return Ok(());
        }
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(corrupt("nesting too deep"));
        }
        let outer = self.cont;
        self.conts += 1;
        self.cont = self.conts;
        loop {
            let at = rd.buffer_position() as usize;
            let (e, open) = match rd.read_event().map_err(corrupt)? {
                Event::Start(e) => (e.into_owned(), true),
                Event::Empty(e) => (e.into_owned(), false),
                Event::End(_) => break,
                Event::Eof => return Err(corrupt("unexpected end of XML")),
                _ => continue,
            };
            self.inline(rd, at, &e, open, st, wrap)?;
        }
        self.cont = outer;
        self.depth -= 1;
        Ok(())
    }

    fn run(
        &mut self,
        rd: &mut Rd,
        at: usize,
        open: bool,
        st: &mut PState,
        wrap: &Wrap,
    ) -> Result<(), Error> {
        let mut fmt = st.base.resolve(self.theme);
        let mut items: Vec<Inline> = Vec::new();
        // Campos que terminam neste trecho e começaram neste parágrafo:
        // posição em `st.items`, se o `begin` estava no mesmo contêiner e
        // o início do intervalo.
        let mut closed: Vec<(usize, bool, usize)> = Vec::new();
        let mut fld = false;
        let mut rpr_span: Option<Span> = None;
        let mut changed = false;
        if open {
            loop {
                // Itens que não são texto guardam o intervalo do elemento.
                let el = rd.buffer_position() as usize;
                let (e, open) = match rd.read_event().map_err(corrupt)? {
                    Event::Start(e) => (e.into_owned(), true),
                    Event::Empty(e) => (e.into_owned(), false),
                    Event::End(_) => break,
                    Event::Eof => return Err(corrupt("unexpected end of XML")),
                    _ => continue,
                };
                let text = |t: String, fmt: &RunFmt| Inline::Text {
                    text: t,
                    fmt: fmt.clone(),
                    link: wrap.link,
                    rev: wrap.rev.clone(),
                    src: 0..0,
                };
                match e.local_name().as_ref() {
                    "rPr" => {
                        let direct = RPr::parse(rd, open)?;
                        rpr_span = Some(el..rd.buffer_position() as usize);
                        changed |= direct.changed;
                        let mut r = st.base.clone();
                        if let Some(cs) = &direct.style {
                            r.merge(&self.styles.character(cs));
                        }
                        r.merge(&direct);
                        fmt = r.resolve(self.theme);
                        continue;
                    }
                    "t" | "delText" => {
                        let t = text_of(rd, open)?;
                        if !t.is_empty() {
                            items.push(text(t, &fmt));
                        }
                        continue;
                    }
                    "instrText" | "delInstrText" => {
                        let t = text_of(rd, open)?;
                        // Só a instrução do campo de fora (a de um campo
                        // aninhado é parte do resultado dele).
                        if let [f] = self.fields.as_mut_slice() {
                            if !f.in_result {
                                f.instr.push_str(&t);
                            }
                        }
                        continue;
                    }
                    "fldChar" => {
                        // Itens antes do campo saem antes dele. Trecho que
                        // mistura `fldChar` com conteúdo (o Word não grava
                        // assim) trava o parágrafo: não há intervalo exato.
                        fld = true;
                        if !items.is_empty() {
                            lock_field(&mut st.lock);
                        }
                        self.flush(st, &mut items, at);
                        match attr(&e, "fldCharType").as_deref() {
                            Some("begin") => self.fields.push(Field {
                                instr: String::new(),
                                result: String::new(),
                                in_result: false,
                                fmt: None,
                                start: at,
                                cont: self.cont,
                                para: if self.fields.is_empty() {
                                    st.id
                                } else {
                                    self.fields[0].para
                                },
                            }),
                            Some("separate") => {
                                if let Some(f) = self.fields.last_mut() {
                                    f.in_result = true;
                                }
                            }
                            Some("end") => {
                                if let Some(f) = self.fields.pop() {
                                    if self.fields.is_empty() && f.para == st.id {
                                        let same = f.cont == self.cont;
                                        if !same {
                                            // `begin` e `end` em contêineres
                                            // diferentes: sem trecho bem formado.
                                            lock_field(&mut st.lock);
                                        }
                                        closed.push((st.items.len(), same, f.start));
                                        st.items.push(Inline::Kept {
                                            kind: KeptKind::Field(f.instr.trim().to_string()),
                                            text: f.result,
                                            fmt: f.fmt.unwrap_or_else(|| fmt.clone()),
                                            src: 0..0,
                                        });
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    "tab" | "ptab" => items.push(Inline::Tab {
                        fmt: fmt.clone(),
                        src: 0..0,
                    }),
                    "br" => items.push(Inline::Break {
                        kind: match attr(&e, "type").as_deref() {
                            Some("page") => BreakKind::Page,
                            Some("column") => BreakKind::Column,
                            _ => BreakKind::Line,
                        },
                        src: 0..0,
                    }),
                    "cr" => items.push(Inline::Break {
                        kind: BreakKind::Line,
                        src: 0..0,
                    }),
                    "noBreakHyphen" => items.push(text("\u{2011}".into(), &fmt)),
                    "softHyphen" => items.push(text("\u{AD}".into(), &fmt)),
                    "sym" => {
                        let code = attr(&e, "char")
                            .and_then(|c| u32::from_str_radix(c.trim(), 16).ok())
                            .unwrap_or(0x2022);
                        let c = symbol_char(code, attr(&e, "font").as_deref());
                        items.push(text(c.to_string(), &fmt));
                    }
                    "footnoteReference" | "endnoteReference" => {
                        let foot = e.local_name().as_ref() == "footnoteReference";
                        let id: i64 = num(&e, "id").unwrap_or(0);
                        let custom = attr(&e, "customMarkFollows")
                            .is_some_and(|v| matches!(v.as_str(), "1" | "true" | "on"));
                        let number = if custom {
                            0
                        } else if foot {
                            self.shared.footnotes += 1;
                            self.shared.footnotes
                        } else {
                            self.shared.endnotes += 1;
                            self.shared.endnotes
                        };
                        if number > 0 {
                            self.shared.note_numbers.insert((foot, id), number);
                        }
                        items.push(Inline::NoteRef {
                            kind: if foot {
                                NoteKind::Footnote
                            } else {
                                NoteKind::Endnote
                            },
                            id,
                            number,
                            fmt: fmt.clone(),
                            src: 0..0,
                        });
                    }
                    "footnoteRef" | "endnoteRef" => {
                        if let Some((kind, id)) = self.note {
                            let number = *self
                                .shared
                                .note_numbers
                                .get(&(kind == NoteKind::Footnote, id))
                                .unwrap_or(&0);
                            items.push(Inline::NoteRef {
                                kind,
                                id,
                                number,
                                fmt: fmt.clone(),
                                src: 0..0,
                            });
                        }
                    }
                    "commentReference" => items.push(Inline::CommentRef {
                        id: num(&e, "id").unwrap_or(0),
                        src: 0..0,
                    }),
                    "drawing" | "pict" | "object" | "AlternateContent" => {
                        let object = e.local_name().as_ref() == "object";
                        let mut s = Scan::default();
                        scan(rd, open, &e, &mut s)?;
                        let mut it = self.graphic(s, object, &fmt, wrap.link);
                        set_src(&mut it, el..rd.buffer_position() as usize);
                        if self.body {
                            self.shared.in_run.insert(el, rpr_span.clone());
                        }
                        items.push(it);
                        continue;
                    }
                    // Refeitos pelo Word; nada a guardar.
                    "lastRenderedPageBreak"
                    | "separator"
                    | "continuationSeparator"
                    | "annotationRef" => {}
                    // O resto (`ruby`, `pgNum`, `contentPart`, datas...) fica
                    // inteiro, como está no arquivo: reescrever o parágrafo
                    // não o perde. Só o `ruby` aparece (com o texto dele).
                    name => {
                        let name = String::from_utf8_lossy(name.as_ref()).into_owned();
                        let mut s = Scan::default();
                        scan(rd, open, &e, &mut s)?;
                        if self.body {
                            self.shared.in_run.insert(el, rpr_span.clone());
                        }
                        items.push(Inline::Kept {
                            kind: if name == "ruby" {
                                KeptKind::Unknown(name)
                            } else {
                                KeptKind::Hidden(name)
                            },
                            text: s.text,
                            fmt: fmt.clone(),
                            src: el..rd.buffer_position() as usize,
                        });
                        continue;
                    }
                }
                if open {
                    skip(rd)?;
                }
                // Chamadas de nota e de comentário: o próprio elemento.
                if let Some(Inline::NoteRef { src, .. } | Inline::CommentRef { src, .. }) =
                    items.last_mut()
                {
                    if src.start == 0 && src.end == 0 {
                        *src = el..rd.buffer_position() as usize;
                        if self.body {
                            self.shared.in_run.insert(el, rpr_span.clone());
                        }
                    }
                }
            }
        }
        if changed {
            st.lock = Some(Lock::Revision);
        }
        let end = rd.buffer_position() as usize;
        for (i, same, start) in closed {
            set_src(&mut st.items[i], if same { start..end } else { end..end });
        }
        if fld && !items.is_empty() {
            lock_field(&mut st.lock);
        }
        // Texto, tabulação e quebra: o trecho (`w:r`) inteiro.
        for it in &mut items {
            if src_of(it).is_empty() {
                set_src(it, at..end);
            }
        }
        for it in items {
            self.push(st, it);
        }
        Ok(())
    }

    /// Itens do trecho antes de um `fldChar`. O intervalo fica vazio: um
    /// trecho assim já travou o parágrafo.
    fn flush(&mut self, st: &mut PState, items: &mut Vec<Inline>, at: usize) {
        for mut it in items.drain(..) {
            set_src(&mut it, at..at);
            self.push(st, it);
        }
    }

    fn graphic(&mut self, s: Scan, object: bool, fmt: &RunFmt, link: Option<u32>) -> Inline {
        let kept = |kind: KeptKind, text: String| Inline::Kept {
            kind,
            text,
            fmt: fmt.clone(),
            src: 0..0,
        };
        if object {
            return kept(KeptKind::Object, String::new());
        }
        let uri = s.uri.as_str();
        let picture = uri.ends_with("/picture") || (uri.is_empty() && s.vml_image.is_some());
        if picture && !s.textbox {
            let rel = s.embed.as_ref().or(s.vml_image.as_ref());
            match rel.and_then(|id| self.rels.get(id)) {
                Some(r) if !r.external && r.kind.ends_with("/image") => {
                    self.shared.images.insert(r.target.clone());
                    let (w, h) = if s.cx > 0 {
                        (s.cx, s.cy)
                    } else {
                        let (w, h) = s.vml_size.unwrap_or((72.0, 72.0));
                        ((w * 12_700.0) as u64, (h * 12_700.0) as u64)
                    };
                    return Inline::Image {
                        image: Image {
                            part: r.target.clone(),
                            width_emu: w,
                            height_emu: h,
                            floating: s.anchor,
                            alt: if s.descr.is_empty() { s.title } else { s.descr },
                        },
                        link,
                        src: 0..0,
                    };
                }
                Some(r) if r.external => return kept(KeptKind::LinkedImage, String::new()),
                _ if s.link.is_some() => return kept(KeptKind::LinkedImage, String::new()),
                _ => {}
            }
        }
        let kind = if uri.contains("/chart") || s.chart {
            KeptKind::Chart
        } else if uri.contains("/diagram") {
            KeptKind::SmartArt
        } else if s.textbox {
            KeptKind::TextBox
        } else if uri.contains("wordprocessing") || uri.is_empty() {
            KeptKind::Shape
        } else {
            KeptKind::Unknown("drawing".into())
        };
        kept(kind, s.text)
    }

    fn table(&mut self, rd: &mut Rd, at: usize) -> Result<Table, Error> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(corrupt("nesting too deep"));
        }
        let id = self.id();
        let mut t = Table {
            id,
            src: at..at,
            style: None,
            grid: Vec::new(),
            borders: Borders::default(),
            align: Align::Left,
            indent: 0,
            cell_margins: None,
            rows: Vec::new(),
            lock: None,
        };
        let mut direct_borders: Option<Borders> = None;
        let mut direct_align = None;
        let mut direct_indent = None;
        let mut direct_mar: super::styles::CellMar = (None, None);
        let outer = self.table.take();
        let mut style_set = false;
        loop {
            let at = rd.buffer_position() as usize;
            let (e, open) = match rd.read_event().map_err(corrupt)? {
                Event::Start(e) => (e.into_owned(), true),
                Event::Empty(e) => (e.into_owned(), false),
                Event::End(_) => break,
                Event::Eof => return Err(corrupt("unexpected end of XML")),
                _ => continue,
            };
            match e.local_name().as_ref() {
                "tblPr" if open => {
                    children(rd, |rd, c, open| {
                        match local(c).as_str() {
                            "tblStyle" => t.style = attr(c, "val"),
                            "tblBorders" => {
                                let mut b = Borders::default();
                                borders(rd, open, &mut b)?;
                                direct_borders = Some(b);
                                return Ok(());
                            }
                            "jc" => {
                                direct_align = Some(match attr(c, "val").as_deref() {
                                    Some("center") => Align::Center,
                                    Some("right" | "end") => Align::Right,
                                    _ => Align::Left,
                                })
                            }
                            "tblInd" => direct_indent = twips(c, "w"),
                            "tblCellMar" if open => {
                                direct_mar = super::styles::cell_margins(rd)?;
                                return Ok(());
                            }
                            "tblPrChange" => t.lock = Some(Lock::Revision),
                            _ => {}
                        }
                        if open {
                            skip(rd)?;
                        }
                        Ok(())
                    })?;
                }
                "tblGrid" if open => {
                    children(rd, |rd, c, open| {
                        if local(c) == "gridCol" {
                            t.grid.push(twips(c, "w").unwrap_or(0).max(0) as u32);
                        }
                        if open {
                            skip(rd)?;
                        }
                        Ok(())
                    })?;
                }
                "tr" | "sdt" | "customXml" => {
                    if !style_set {
                        style_set = true;
                        let sid = t
                            .style
                            .clone()
                            .or_else(|| self.styles.default_table().map(str::to_string));
                        let ts = sid.map(|s| self.styles.table(&s)).unwrap_or_default();
                        t.borders = direct_borders.take().unwrap_or(ts.borders.clone());
                        t.align = direct_align.or(ts.align).unwrap_or_default();
                        t.indent = direct_indent.or(ts.indent).unwrap_or(0);
                        let (l, r) = (
                            direct_mar.0.or(ts.cell_margins.0),
                            direct_mar.1.or(ts.cell_margins.1),
                        );
                        t.cell_margins = (l.is_some() || r.is_some())
                            .then(|| (l.unwrap_or(108), r.unwrap_or(108)));
                        self.table = Some(ts);
                    }
                    if e.local_name().as_ref() == "tr" {
                        let row = self.row(rd, at, open, &mut t.lock)?;
                        t.rows.push(row);
                    } else if open {
                        // Linhas embrulhadas (controle de conteúdo, XML próprio).
                        self.wrapped_rows(rd, &mut t)?;
                    }
                }
                _ => {
                    if open {
                        skip(rd)?;
                    }
                }
            }
        }
        if !style_set {
            t.borders = direct_borders.unwrap_or_default();
            t.align = direct_align.unwrap_or_default();
            t.indent = direct_indent.unwrap_or(0);
        }
        self.table = outer;
        t.src = at..rd.buffer_position() as usize;
        row_spans(&mut t.rows);
        self.depth -= 1;
        Ok(t)
    }

    /// `tr` dentro de `sdt`/`sdtContent`/`customXml` no nível da tabela.
    fn wrapped_rows(&mut self, rd: &mut Rd, t: &mut Table) -> Result<(), Error> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(corrupt("nesting too deep"));
        }
        loop {
            let at = rd.buffer_position() as usize;
            let (e, open) = match rd.read_event().map_err(corrupt)? {
                Event::Start(e) => (e.into_owned(), true),
                Event::Empty(e) => (e.into_owned(), false),
                Event::End(_) => {
                    self.depth -= 1;
                    return Ok(());
                }
                Event::Eof => return Err(corrupt("unexpected end of XML")),
                _ => continue,
            };
            match e.local_name().as_ref() {
                "tr" => {
                    let row = self.row(rd, at, open, &mut t.lock)?;
                    t.rows.push(row);
                }
                "sdtContent" | "customXml" if open => self.wrapped_rows(rd, t)?,
                _ => {
                    if open {
                        skip(rd)?;
                    }
                }
            }
        }
    }

    fn row(
        &mut self,
        rd: &mut Rd,
        at: usize,
        open: bool,
        lock: &mut Option<Lock>,
    ) -> Result<Row, Error> {
        let mut row = Row {
            src: at..at,
            header: false,
            cant_split: false,
            height: None,
            grid_before: 0,
            cells: Vec::new(),
        };
        if open {
            loop {
                let at = rd.buffer_position() as usize;
                let (e, open) = match rd.read_event().map_err(corrupt)? {
                    Event::Start(e) => (e.into_owned(), true),
                    Event::Empty(e) => (e.into_owned(), false),
                    Event::End(_) => break,
                    Event::Eof => return Err(corrupt("unexpected end of XML")),
                    _ => continue,
                };
                match e.local_name().as_ref() {
                    "trPr" if open => {
                        children(rd, |rd, c, open| {
                            match local(c).as_str() {
                                "tblHeader" => row.header = on_off(c),
                                "cantSplit" => row.cant_split = on_off(c),
                                "trHeight" => {
                                    if let Some(h) = twips(c, "val") {
                                        let exact = attr(c, "hRule").as_deref() == Some("exact");
                                        row.height = Some((h.max(0) as u32, exact));
                                    }
                                }
                                "gridBefore" => {
                                    row.grid_before = num(c, "val").unwrap_or(0).min(MAX_GRID)
                                }
                                "ins" | "del" | "trPrChange" => *lock = Some(Lock::Revision),
                                _ => {}
                            }
                            if open {
                                skip(rd)?;
                            }
                            Ok(())
                        })?;
                    }
                    "tc" => {
                        let cell = self.cell(rd, at, open, lock)?;
                        row.cells.push(cell);
                    }
                    _ => {
                        if open {
                            skip(rd)?;
                        }
                    }
                }
            }
        }
        row.src = at..rd.buffer_position() as usize;
        Ok(row)
    }

    fn cell(
        &mut self,
        rd: &mut Rd,
        at: usize,
        open: bool,
        lock: &mut Option<Lock>,
    ) -> Result<Cell, Error> {
        let mut cell = Cell {
            src: at..at,
            grid_span: 1,
            v_merge: VMerge::None,
            row_span: 1,
            width: None,
            shading: None,
            borders: Borders::default(),
            v_align: CellAlign::Top,
            blocks: Vec::new(),
        };
        if !open {
            return Ok(cell);
        }
        // `tcPr` vem antes dos blocos; o resto da célula é lido como blocos.
        loop {
            let at_b = rd.buffer_position() as usize;
            let ev = rd.read_event().map_err(corrupt)?;
            let (e, open) = match ev {
                Event::Start(e) => (e.into_owned(), true),
                Event::Empty(e) => (e.into_owned(), false),
                Event::End(_) => break,
                Event::Eof => return Err(corrupt("unexpected end of XML")),
                _ => continue,
            };
            if e.local_name().as_ref() == "tcPr" {
                if open {
                    children(rd, |rd, c, open| {
                        match local(c).as_str() {
                            "gridSpan" => {
                                cell.grid_span = num(c, "val").unwrap_or(1).clamp(1, MAX_GRID)
                            }
                            "vMerge" => {
                                cell.v_merge = match attr(c, "val").as_deref() {
                                    Some("restart") => VMerge::Restart,
                                    _ => VMerge::Continue,
                                }
                            }
                            "tcW" => {
                                if attr(c, "type").as_deref().unwrap_or("dxa") == "dxa" {
                                    cell.width = twips(c, "w").map(|w| w.max(0) as u32);
                                }
                            }
                            "shd" => cell.shading = super::props::shading(c).flatten(),
                            "tcBorders" => {
                                borders(rd, open, &mut cell.borders)?;
                                return Ok(());
                            }
                            "vAlign" => {
                                cell.v_align = match attr(c, "val").as_deref() {
                                    Some("center") => CellAlign::Center,
                                    Some("bottom") => CellAlign::Bottom,
                                    _ => CellAlign::Top,
                                }
                            }
                            "cellIns" | "cellDel" | "cellMerge" | "tcPrChange" => {
                                *lock = Some(Lock::Revision)
                            }
                            _ => {}
                        }
                        if open {
                            skip(rd)?;
                        }
                        Ok(())
                    })?;
                }
                continue;
            }
            // Primeiro bloco: lido aqui e o resto pelo leitor de blocos.
            let first = self.one_block(rd, at_b, &e, open)?;
            cell.blocks.extend(first);
            let rest = self.blocks(rd)?;
            cell.blocks.extend(rest);
            break;
        }
        cell.src = at..rd.buffer_position() as usize;
        Ok(cell)
    }

    /// Um bloco cujo evento de abertura já foi lido.
    fn one_block(
        &mut self,
        rd: &mut Rd,
        at: usize,
        e: &BytesStart,
        open: bool,
    ) -> Result<Vec<Block>, Error> {
        match e.local_name().as_ref() {
            "p" => Ok(vec![Block::Paragraph(self.paragraph(rd, at, open)?)]),
            "tbl" if open => Ok(vec![Block::Table(self.table(rd, at)?)]),
            "sdt" if open => {
                let id = self.id();
                let blocks = self.sdt_blocks(rd)?;
                Ok(vec![Block::Kept(KeptBlock {
                    id,
                    src: at..rd.buffer_position() as usize,
                    kind: KeptKind::ContentControl,
                    blocks,
                })])
            }
            "customXml" if open => self.blocks(rd),
            _ => {
                if open {
                    skip(rd)?;
                }
                Ok(Vec::new())
            }
        }
    }
}

/// Trava por campo sem apagar uma trava por revisão (a mensagem do R13).
fn lock_field(lock: &mut Option<Lock>) {
    if *lock != Some(Lock::Revision) {
        *lock = Some(Lock::Field);
    }
}

fn src_of(it: &Inline) -> &Span {
    match it {
        Inline::Text { src, .. }
        | Inline::Tab { src, .. }
        | Inline::Break { src, .. }
        | Inline::Image { src, .. }
        | Inline::NoteRef { src, .. }
        | Inline::CommentRef { src, .. }
        | Inline::Mark { src, .. }
        | Inline::Kept { src, .. } => src,
    }
}

fn set_src(it: &mut Inline, span: Span) {
    match it {
        Inline::Text { src, .. }
        | Inline::Tab { src, .. }
        | Inline::Break { src, .. }
        | Inline::Image { src, .. }
        | Inline::NoteRef { src, .. }
        | Inline::CommentRef { src, .. }
        | Inline::Mark { src, .. }
        | Inline::Kept { src, .. } => *src = span,
    }
}

/// Calcula `row_span` das mesclas verticais pela coluna da grade.
fn row_spans(rows: &mut [Row]) {
    let cols = |r: &Row| -> Vec<u32> {
        let mut c = r.grid_before;
        r.cells
            .iter()
            .map(|cell| {
                let at = c;
                c = c.saturating_add(cell.grid_span);
                at
            })
            .collect()
    };
    let starts: Vec<Vec<u32>> = rows.iter().map(cols).collect();
    for i in 0..rows.len() {
        for j in 0..rows[i].cells.len() {
            match rows[i].cells[j].v_merge {
                VMerge::Continue => rows[i].cells[j].row_span = 0,
                VMerge::None => rows[i].cells[j].row_span = 1,
                VMerge::Restart => {
                    let col = starts[i][j];
                    let mut span = 1;
                    for k in i + 1..rows.len() {
                        // Inícios crescentes: busca binária (tabela larga).
                        let hit = starts[k]
                            .binary_search(&col)
                            .ok()
                            .map(|p| rows[k].cells[p].v_merge == VMerge::Continue);
                        if hit == Some(true) {
                            span += 1;
                        } else {
                            break;
                        }
                    }
                    rows[i].cells[j].row_span = span;
                }
            }
        }
    }
}
