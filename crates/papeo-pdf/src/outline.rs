//! Sumário (marcadores) e links das páginas, lidos com `hayro-syntax`
//! (spec 36 R4, R7). O hayro não expõe `/Outlines` nem `/Annots`, então os
//! dicionários são lidos aqui. Tudo é limitado: um PDF malformado não pode
//! entrar em ciclo nem pedir memória sem fim.

use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, ObjRef, Object, ObjectIdentifier, Rect, String as PdfString,
};
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::Point;
use std::collections::{HashMap, HashSet};

/// Níveis do sumário lidos.
const MAX_OUTLINE_DEPTH: usize = 32;
/// Itens do sumário lidos, somando todos os níveis.
const MAX_OUTLINE_ITEMS: usize = 20_000;
/// Destinos nomeados guardados.
const MAX_NAMED: usize = 100_000;
/// Nós visitados na árvore de nomes e profundidade dela.
const MAX_NAME_NODES: usize = 10_000;
const MAX_NAME_DEPTH: usize = 16;
/// Pares `nome destino` lidos, contando os que não valem.
const MAX_NAME_PAIRS: usize = 200_000;
/// Nome de destino maior que isso é ignorado.
const MAX_NAME_KEY: usize = 256;
/// Bytes lidos de cada título e, somando todos, do sumário.
const MAX_TITLE_BYTES: usize = 1024;
const MAX_TITLE_TOTAL: usize = 2 * 1024 * 1024;
/// Anotações lidas por página.
const MAX_ANNOTS: usize = 10_000;
/// Tamanho máximo de um endereço de link.
const MAX_URI_BYTES: usize = 4096;
/// Voltas ao seguir `/D` dentro de `/D` num destino.
const MAX_DEST_HOPS: u8 = 4;

/// Item do sumário.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineItem {
    pub title: String,
    /// Página de destino, base 0; `None` se o destino não leva a uma página.
    pub page: Option<usize>,
    pub children: Vec<OutlineItem>,
}

/// Endereço que um link pode ter: só `http`, `https` e `mailto` (sem
/// diferenciar caixa), sem caracteres de controle nem de formatação bidi
/// (U+200E/F, U+061C, U+202A–202E, U+2066–2069), que disfarçam o destino.
fn safe_uri(uri: &str) -> bool {
    let Some((scheme, _)) = uri.split_once(':') else {
        return false;
    };
    let scheme_ok = ["http", "https", "mailto"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s));
    let bad_char = |c: char| {
        c.is_control()
            || matches!(c as u32, 0x200E | 0x200F | 0x061C | 0x202A..=0x202E | 0x2066..=0x2069)
    };
    scheme_ok && uri.len() <= MAX_URI_BYTES && !uri.chars().any(bad_char)
}

/// Para onde um link leva.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    /// Página do próprio documento, base 0.
    Page(usize),
    /// Endereço externo (só `http`, `https` e `mailto`, R7), como está no PDF.
    Uri(String),
}

/// Área clicável de uma página.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    /// `[x0, y0, x1, y1]` em pontos, origem no topo, já com a rotação.
    pub rect: [f32; 4],
    pub target: LinkTarget,
}

/// Índices que os destinos precisam: página por identificador de objeto e
/// destinos nomeados.
pub(crate) type PageIds = HashMap<ObjectIdentifier, usize>;
pub(crate) type Named = HashMap<Vec<u8>, usize>;

pub(crate) fn page_ids(pdf: &Pdf) -> PageIds {
    pdf.pages()
        .iter()
        .enumerate()
        .filter_map(|(i, p)| Some((p.raw().obj_id()?, i)))
        .collect()
}

fn catalog(pdf: &Pdf) -> Option<Dict<'_>> {
    pdf.xref().get::<Dict<'_>>(pdf.xref().root_id())
}

/// Lê os destinos nomeados: `/Dests` do catálogo (PDF 1.1) e a árvore de
/// nomes `/Names /Dests`. Nós repetidos, pares e nomes são limitados.
pub(crate) fn named_dests(pdf: &Pdf, ids: &PageIds) -> Named {
    let mut named = Named::new();
    let Some(cat) = catalog(pdf) else {
        return named;
    };
    let resolver = Resolver {
        ids,
        named: &Named::new(),
    };
    let mut pairs = 0usize;
    if let Some(dests) = cat.get::<Dict<'_>>("Dests") {
        for key in dests.keys().take(MAX_NAME_PAIRS) {
            pairs += 1;
            if key.len() > MAX_NAME_KEY || named.len() >= MAX_NAMED {
                continue;
            }
            if let Some(page) = dests
                .get::<Object<'_>>(&*key)
                .and_then(|o| resolver.dest_page(o, false, 0))
            {
                named.insert(key.to_vec(), page);
            }
        }
    }
    if let Some(root) = cat
        .get::<Dict<'_>>("Names")
        .and_then(|n| n.get::<Dict<'_>>("Dests"))
    {
        let mut stack = vec![(root, 0usize)];
        let mut seen: HashSet<ObjectIdentifier> = HashSet::new();
        let mut visited = 0usize;
        while let Some((node, depth)) = stack.pop() {
            if let Some(id) = node.obj_id() {
                if !seen.insert(id) {
                    continue; // nó já lido (ciclo ou repetição)
                }
            }
            visited += 1;
            if visited > MAX_NAME_NODES || pairs >= MAX_NAME_PAIRS || named.len() >= MAX_NAMED {
                break;
            }
            if let Some(names) = node.get::<Array<'_>>("Names") {
                let mut it = names.flex_iter();
                while let Some(key) = it.next::<PdfString<'_>>() {
                    let Some(value) = it.next::<Object<'_>>() else {
                        break;
                    };
                    pairs += 1;
                    if pairs >= MAX_NAME_PAIRS || named.len() >= MAX_NAMED {
                        break;
                    }
                    if key.as_bytes().len() > MAX_NAME_KEY {
                        continue;
                    }
                    if let Some(page) = resolver.dest_page(value, false, 0) {
                        named.insert(key.as_bytes().to_vec(), page);
                    }
                }
            }
            if depth < MAX_NAME_DEPTH {
                if let Some(kids) = node.get::<Array<'_>>("Kids") {
                    // Só cabe na pilha o que ainda cabe no total de nós.
                    let room = MAX_NAME_NODES.saturating_sub(visited + stack.len());
                    stack.extend(kids.iter::<Dict<'_>>().take(room).map(|k| (k, depth + 1)));
                }
            }
        }
    }
    named
}

struct Resolver<'r> {
    ids: &'r PageIds,
    named: &'r Named,
}

impl Resolver<'_> {
    /// Página de um destino: matriz `[página /XYZ ...]`, dicionário com
    /// `/D` ou, se `by_name`, nome ou texto que aponta para um destino
    /// nomeado.
    fn dest_page(&self, dest: Object<'_>, by_name: bool, hops: u8) -> Option<usize> {
        if hops > MAX_DEST_HOPS {
            return None;
        }
        match dest {
            Object::Array(a) => match a.raw_iter().next()? {
                MaybeRef::Ref(r) => self.ids.get(&r.into()).copied(),
                MaybeRef::NotRef(_) => None,
            },
            Object::Dict(d) => self.dest_page(d.get::<Object<'_>>("D")?, by_name, hops + 1),
            Object::String(s) if by_name => self.named.get(s.as_bytes()).copied(),
            Object::Name(n) if by_name => self.named.get(&*n).copied(),
            _ => None,
        }
    }

    /// Destino de uma ação: só `/GoTo` (página) e `/URI`.
    fn action(&self, action: &Dict<'_>) -> Option<LinkTarget> {
        let kind = action.get::<Name<'_>>("S")?;
        match kind.as_str() {
            "GoTo" => self
                .dest_page(action.get::<Object<'_>>("D")?, true, 0)
                .map(LinkTarget::Page),
            "URI" => {
                let raw = action.get::<PdfString<'_>>("URI")?;
                let uri = std::str::from_utf8(raw.as_bytes()).ok()?.trim();
                safe_uri(uri).then(|| LinkTarget::Uri(uri.to_string()))
            }
            _ => None,
        }
    }
}

/// Sumário do documento (vazio se não houver `/Outlines`).
pub(crate) fn outline(pdf: &Pdf, ids: &PageIds, named: &Named) -> Vec<OutlineItem> {
    let first = catalog(pdf)
        .and_then(|c| c.get::<Dict<'_>>("Outlines"))
        .and_then(|o| o.get::<Dict<'_>>("First"));
    let Some(first) = first else {
        return Vec::new();
    };
    let mut walk = Walk {
        resolver: Resolver { ids, named },
        seen: HashSet::new(),
        titles: HashMap::new(),
        items_left: MAX_OUTLINE_ITEMS,
        title_bytes_left: MAX_TITLE_TOTAL,
    };
    walk.level(first, 0)
}

/// Estado da leitura do sumário inteiro: nós já lidos (valem para todos os
/// níveis, então um nó citado de novo não duplica a árvore) e orçamentos.
struct Walk<'r> {
    resolver: Resolver<'r>,
    seen: HashSet<ObjectIdentifier>,
    /// Títulos já decodificados por referência: um texto grande citado por
    /// muitos itens é lido uma vez.
    titles: HashMap<ObjRef, String>,
    items_left: usize,
    title_bytes_left: usize,
}

impl Walk<'_> {
    fn title(&mut self, node: &Dict<'_>) -> String {
        let reference = node.get_ref("Title");
        if let Some(t) = reference.and_then(|r| self.titles.get(&r)) {
            return t.clone();
        }
        let Some(raw) = node.get::<PdfString<'_>>("Title") else {
            return String::new();
        };
        let bytes = raw.as_bytes();
        let take = bytes.len().min(MAX_TITLE_BYTES).min(self.title_bytes_left);
        self.title_bytes_left -= take;
        let title = text_string(&bytes[..take]);
        if let Some(r) = reference {
            self.titles.insert(r, title.clone());
        }
        title
    }

    fn level(&mut self, first: Dict<'_>, depth: usize) -> Vec<OutlineItem> {
        let mut items = Vec::new();
        let mut current = Some(first);
        while let Some(node) = current {
            if self.items_left == 0 {
                break;
            }
            if let Some(id) = node.obj_id() {
                if !self.seen.insert(id) {
                    break; // nó já lido: ciclo ou item citado de novo
                }
            }
            self.items_left -= 1;
            let title = self.title(&node);
            let page = node
                .get::<Object<'_>>("Dest")
                .and_then(|d| self.resolver.dest_page(d, true, 0))
                .or_else(|| {
                    let action = node.get::<Dict<'_>>("A")?;
                    match self.resolver.action(&action)? {
                        LinkTarget::Page(p) => Some(p),
                        LinkTarget::Uri(_) => None,
                    }
                });
            let children = match node.get::<Dict<'_>>("First") {
                Some(f) if depth + 1 < MAX_OUTLINE_DEPTH => self.level(f, depth + 1),
                _ => Vec::new(),
            };
            items.push(OutlineItem {
                title,
                page,
                children,
            });
            current = node.get::<Dict<'_>>("Next");
        }
        items
    }
}

/// Links de uma página: anotações `/Link` com `/A` (`/URI` ou `/GoTo`) ou
/// `/Dest`. Outros tipos de anotação e de ação são ignorados.
pub(crate) fn page_links(page: &Page<'_>, ids: &PageIds, named: &Named) -> Vec<Link> {
    let Some(annots) = page.raw().get::<Array<'_>>("Annots") else {
        return Vec::new();
    };
    let resolver = Resolver { ids, named };
    let transform = page.initial_transform(true).to_kurbo();
    let mut links = Vec::new();
    for annot in annots.iter::<Dict<'_>>().take(MAX_ANNOTS) {
        let is_link = annot
            .get::<Name<'_>>("Subtype")
            .is_some_and(|n| n.as_str() == "Link");
        if !is_link {
            continue;
        }
        let Some(r) = annot.get::<Rect>("Rect") else {
            continue;
        };
        let target = match annot.get::<Dict<'_>>("A") {
            Some(action) => resolver.action(&action),
            None => annot
                .get::<Object<'_>>("Dest")
                .and_then(|d| resolver.dest_page(d, true, 0))
                .map(LinkTarget::Page),
        };
        let Some(target) = target else {
            continue;
        };
        let corners = [
            transform * Point::new(r.x0, r.y0),
            transform * Point::new(r.x1, r.y0),
            transform * Point::new(r.x1, r.y1),
            transform * Point::new(r.x0, r.y1),
        ];
        let min = |f: fn(&Point) -> f64| corners.iter().map(f).fold(f64::MAX, f64::min);
        let max = |f: fn(&Point) -> f64| corners.iter().map(f).fold(f64::MIN, f64::max);
        let rect = [
            min(|p| p.x) as f32,
            min(|p| p.y) as f32,
            max(|p| p.x) as f32,
            max(|p| p.y) as f32,
        ];
        if rect.iter().all(|v| v.is_finite()) {
            links.push(Link { rect, target });
        }
    }
    links
}

/// Texto de um PDF: UTF-16 com marca de ordem, UTF-8 com marca ou
/// PDFDocEncoding (Latin-1 com poucos ajustes).
fn text_string(b: &[u8]) -> String {
    decode_text_string(b)
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

/// Texto de uma string do PDF (UTF-16 com BOM, UTF-8 com BOM ou
/// PDFDocEncoding), sem filtrar caracteres de controle.
pub(crate) fn decode_text_string(b: &[u8]) -> String {
    if let Some(rest) = b.strip_prefix(&[0xFE, 0xFF]) {
        decode_utf16(rest, u16::from_be_bytes)
    } else if let Some(rest) = b.strip_prefix(&[0xFF, 0xFE]) {
        decode_utf16(rest, u16::from_le_bytes)
    } else if let Some(rest) = b.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(rest).into_owned()
    } else {
        b.iter().copied().map(pdf_doc_char).collect()
    }
}

fn decode_utf16(b: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    let units = b.as_chunks::<2>().0.iter().map(|c| unit(*c));
    char::decode_utf16(units)
        .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

fn pdf_doc_char(b: u8) -> char {
    // PDF 32000-1, anexo D.3: o que difere do Latin-1.
    const LOW: [char; 8] = [
        '\u{2D8}', '\u{2C7}', '\u{2C6}', '\u{2D9}', '\u{2DD}', '\u{2DB}', '\u{2DA}', '\u{2DC}',
    ];
    const HIGH: [char; 31] = [
        '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{192}',
        '\u{2044}', '\u{2039}', '\u{203A}', '\u{2212}', '\u{2030}', '\u{201E}', '\u{201C}',
        '\u{201D}', '\u{2018}', '\u{2019}', '\u{201A}', '\u{2122}', '\u{FB01}', '\u{FB02}',
        '\u{141}', '\u{152}', '\u{160}', '\u{178}', '\u{17D}', '\u{131}', '\u{142}', '\u{153}',
        '\u{161}', '\u{17E}',
    ];
    match b {
        0x18..=0x1F => LOW[usize::from(b - 0x18)],
        0x80..=0x9E => HIGH[usize::from(b - 0x80)],
        0xA0 => '\u{20AC}',
        _ => char::from(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_strings_decode_all_three_encodings() {
        assert_eq!(text_string(b"Cap\xEDtulo 1"), "Capítulo 1");
        assert_eq!(text_string(&[0xFE, 0xFF, 0x00, 0x41, 0x05, 0xD0]), "Aא");
        assert_eq!(text_string(&[0xFF, 0xFE, 0x41, 0x00]), "A");
        assert_eq!(text_string(&[0xEF, 0xBB, 0xBF, 0xC3, 0xA9]), "é");
        assert_eq!(text_string(b"a\x80b\x9Ec"), "a\u{2022}b\u{17E}c");
        assert_eq!(text_string(b"\x00a\x0Ab"), "ab");
        // UTF-16 truncado e par substituto solto não entram em pânico.
        assert_eq!(text_string(&[0xFE, 0xFF, 0xD8, 0x00, 0x00]), "\u{FFFD}");
    }
}
