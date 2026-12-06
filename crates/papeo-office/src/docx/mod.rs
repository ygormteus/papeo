//! Documentos de texto do Word (`.docx`, spec 50).
//!
//! Etapa 1: abrir o pacote e montar o modelo para a tela — blocos com o
//! intervalo de origem no XML (base da gravação por recorte da etapa 2),
//! formatação resolvida, listas numeradas como no Word, tabelas, imagens,
//! conteúdo travado, alterações controladas, seções, cabeçalhos, rodapés,
//! notas e comentários. Nada é buscado fora do arquivo (R21).

mod blank;
mod body;
pub mod edit;
pub mod layout;
pub mod model;
mod numbering;
mod props;
mod styles;
mod write;

use std::collections::{HashMap, HashSet};

use quick_xml::events::Event;
use quick_xml::Reader;

pub use edit::*;
pub use model::*;
pub use write::{image_info, ImageInfo, MAX_IMAGE};

use crate::error::{corrupt, Error};
use crate::package::{dir_of, parse_rels, parse_rels_with_external, rels_name, Package, Rel};
use crate::xml::attr;
use body::{Shared, Story};
use numbering::Numbering;
use props::skip;
use styles::Styles;

/// Limite descompactado, o mesmo das planilhas (R20).
pub const MAX_UNCOMPRESSED: u64 = crate::MAX_UNCOMPRESSED;

const MAIN_TYPES: [&str; 2] = [
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml",
];

/// Fontes do tema (`+mj`/`+mn`).
#[derive(Debug, Clone, Default)]
pub(crate) struct Theme {
    pub major: Option<String>,
    pub minor: Option<String>,
}

/// Um `.docx` aberto.
#[derive(Debug)]
pub struct Document {
    bytes: Vec<u8>,
    limit: u64,
    main: String,
    body: Vec<Block>,
    sections: Vec<Section>,
    links: Vec<LinkTarget>,
    stories: HashMap<String, Vec<Block>>,
    notes: Vec<Note>,
    comments: Vec<Comment>,
    styles: Vec<StyleInfo>,
    images: HashSet<String>,
    track_revisions: bool,
    even_and_odd: bool,
    default_tab: u32,
    // Para a gravação (etapa 2).
    style_defs: Styles,
    numbering: Numbering,
    theme: Theme,
    rels: Vec<Rel>,
    link_tags: Vec<String>,
    link_spans: Vec<Option<Span>>,
    in_run: HashMap<usize, Option<Span>>,
    field_groups: HashMap<u32, u32>,
}

/// Classifica um contêiner OLE: `.doc`, Office cifrado ou outro.
fn ole_kind(bytes: &[u8]) -> Error {
    let utf16 = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let has = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
    if has(&utf16("EncryptedPackage")) {
        Error::Encrypted
    } else if has(&utf16("WordDocument")) {
        Error::OldWord
    } else {
        Error::NotDocx
    }
}

/// Tipo de conteúdo de uma parte pelo `[Content_Types].xml`.
fn content_type(types: &[u8], part: &str) -> Result<Option<String>, Error> {
    let want = format!("/{part}");
    let ext = part.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    let mut default = None;
    let mut rd = Reader::from_reader(types);
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Empty(e) | Event::Start(e) => match e.local_name().as_ref() {
                "Override" => {
                    let name = attr(&e, "PartName").unwrap_or_default();
                    if name.eq_ignore_ascii_case(&want) {
                        return Ok(attr(&e, "ContentType"));
                    }
                }
                "Default" => {
                    let x = attr(&e, "Extension").map(|x| x.to_ascii_lowercase());
                    if x.is_some() && x == ext {
                        default = attr(&e, "ContentType");
                    }
                }
                _ => {}
            },
            Event::Eof => return Ok(default),
            _ => {}
        }
    }
}

fn theme(xml: &[u8]) -> Result<Theme, Error> {
    let mut t = Theme::default();
    let mut rd = Reader::from_reader(xml);
    let mut cur: Option<bool> = None;
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Start(e) => match e.local_name().as_ref() {
                "majorFont" => cur = Some(true),
                "minorFont" => cur = Some(false),
                _ => {}
            },
            Event::Empty(e) if e.local_name().as_ref() == "latin" => {
                let face = attr(&e, "typeface").filter(|f| !f.is_empty());
                match cur {
                    Some(true) if t.major.is_none() => t.major = face,
                    Some(false) if t.minor.is_none() => t.minor = face,
                    _ => {}
                }
            }
            Event::End(e) if matches!(e.local_name().as_ref(), "majorFont" | "minorFont") => {
                cur = None
            }
            Event::Eof => return Ok(t),
            _ => {}
        }
    }
}

struct Settings {
    track: bool,
    even_odd: bool,
    tab: u32,
}

fn settings(xml: &[u8]) -> Result<Settings, Error> {
    let mut s = Settings {
        track: false,
        even_odd: false,
        tab: 720,
    };
    let mut rd = Reader::from_reader(xml);
    let mut inside = false;
    loop {
        match rd.read_event().map_err(corrupt)? {
            // Só filhos diretos de `w:settings`.
            Event::Start(_) if !inside => inside = true,
            Event::Start(_) => skip(&mut rd)?,
            Event::Empty(e) if inside => match e.local_name().as_ref() {
                "trackRevisions" => s.track = props::on_off(&e),
                "evenAndOddHeaders" => s.even_odd = props::on_off(&e),
                "defaultTabStop" => s.tab = props::twips(&e, "val").unwrap_or(720).max(1) as u32,
                _ => {}
            },
            Event::Eof => return Ok(s),
            _ => {}
        }
    }
}

/// Raiz de uma parte de história; devolve o leitor posicionado dentro dela.
fn enter<'a>(xml: &'a [u8], roots: &[&str]) -> Result<Reader<&'a [u8]>, Error> {
    let mut rd = Reader::from_reader(xml);
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Start(e) if roots.contains(&e.local_name().as_ref()) => return Ok(rd),
            Event::Start(_) => {}
            Event::Eof => return Err(corrupt("missing story root")),
            _ => {}
        }
    }
}

impl Document {
    pub fn open(bytes: Vec<u8>) -> Result<Document, Error> {
        Document::open_with_limit(bytes, MAX_UNCOMPRESSED)
    }

    pub fn open_with_limit(bytes: Vec<u8>, limit: u64) -> Result<Document, Error> {
        let mut pkg = match Package::open(&bytes, limit) {
            Ok(p) => p,
            Err(Error::Encrypted) => return Err(ole_kind(&bytes)),
            Err(Error::NotXlsx) => return Err(Error::NotDocx),
            Err(e) => return Err(e),
        };
        let names = pkg.names();
        if names
            .iter()
            .any(|n| n.to_ascii_lowercase().ends_with("vbaproject.bin"))
        {
            return Err(Error::MacroEnabled);
        }
        if !pkg.has("_rels/.rels") {
            return Err(Error::NotDocx);
        }
        let root = parse_rels(&pkg.read("_rels/.rels")?, "")?;
        let main = root
            .iter()
            .find(|r| r.kind.ends_with("/officeDocument"))
            .map(|r| r.target.clone())
            .ok_or(Error::NotDocx)?;
        if !pkg.has(&main) {
            return Err(Error::NotDocx);
        }
        if pkg.has("[Content_Types].xml") {
            let types = pkg.read("[Content_Types].xml")?;
            if let Some(ct) = content_type(&types, &main)? {
                if ct.contains("macroEnabled") {
                    return Err(Error::MacroEnabled);
                }
                if !MAIN_TYPES.contains(&ct.as_str()) {
                    return Err(Error::NotDocx);
                }
            }
        }
        let dir = dir_of(&main).to_string();
        let rels_part = rels_name(&main);
        let rels: Vec<Rel> = if pkg.has(&rels_part) {
            parse_rels_with_external(&pkg.read(&rels_part)?, &dir)?
        } else {
            Vec::new()
        };
        let find = |suffix: &str| {
            rels.iter()
                .find(|r| !r.external && r.kind.ends_with(suffix))
                .map(|r| r.target.clone())
        };
        let read_opt =
            |pkg: &mut Package, part: Option<String>| -> Result<Option<Vec<u8>>, Error> {
                match part {
                    Some(p) if pkg.has(&p) => pkg.read(&p).map(Some),
                    _ => Ok(None),
                }
            };
        let styles = match read_opt(&mut pkg, find("/styles"))? {
            Some(x) => Styles::parse(&x)?,
            None => Styles::default(),
        };
        let numbering = match read_opt(&mut pkg, find("/numbering"))? {
            Some(x) => Numbering::parse(&x)?,
            None => Numbering::default(),
        };
        let theme = match read_opt(&mut pkg, find("/theme"))? {
            Some(x) => theme(&x)?,
            None => Theme::default(),
        };
        let set = match read_opt(&mut pkg, find("/settings"))? {
            Some(x) => settings(&x)?,
            None => Settings {
                track: false,
                even_odd: false,
                tab: 720,
            },
        };

        let mut shared = Shared::default();
        let xml = pkg.read(&main)?;
        let body = {
            let mut story =
                Story::new(&styles, &numbering, &theme, rels.clone(), &mut shared, true);
            let mut rd = enter(&xml, &["document"])?;
            // Dentro de `w:document`: o `w:body` (o fundo de página é ignorado).
            let mut blocks = None;
            loop {
                match rd.read_event().map_err(corrupt)? {
                    Event::Start(e) if e.local_name().as_ref() == "body" => {
                        blocks = Some(story.blocks(&mut rd)?);
                    }
                    Event::Start(_) => skip(&mut rd)?,
                    Event::End(_) | Event::Eof => break,
                    _ => {}
                }
            }
            blocks.ok_or(Error::NotDocx)?
        };

        // Seções: a última vem do `sectPr` do corpo; cabeçalhos herdados.
        let raw = std::mem::take(&mut shared.sections);
        let by_id: HashMap<&str, &Rel> = rels.iter().map(|r| (r.id.as_str(), r)).collect();
        let mut sections = Vec::with_capacity(raw.len().max(1));
        let mut prev = Section::default();
        for s in raw.iter() {
            let mut sec = Section::default();
            if let Some((w, h, land)) = s.size {
                sec.page_width = w;
                sec.page_height = h;
                sec.landscape = land;
            }
            if let Some(m) = s.margins {
                sec.margin_top = m[0];
                sec.margin_right = m[1].max(0) as u32;
                sec.margin_bottom = m[2];
                sec.margin_left = m[3].max(0) as u32;
                sec.margin_header = m[4].max(0) as u32;
                sec.margin_footer = m[5].max(0) as u32;
                sec.gutter = m[6].max(0) as u32;
            }
            sec.columns = s.columns.unwrap_or(1).max(1);
            sec.start = s.start.unwrap_or(SectionStart::NextPage);
            sec.title_page = s.title_page;
            sec.headers = prev.headers.clone();
            sec.footers = prev.footers.clone();
            let target = |id: &str| {
                by_id
                    .get(id)
                    .filter(|r| !r.external)
                    .map(|r| r.target.clone())
            };
            for (refs, list) in [
                (&mut sec.headers, &s.headers),
                (&mut sec.footers, &s.footers),
            ] {
                for (kind, id) in list {
                    let t = target(id);
                    match kind.as_str() {
                        "first" => refs.first = t,
                        "even" => refs.even = t,
                        _ => refs.default = t,
                    }
                }
            }
            prev = sec.clone();
            sections.push(sec);
        }
        if sections.is_empty() {
            sections.push(Section::default());
        }

        // Cabeçalhos e rodapés.
        let mut stories = HashMap::new();
        let mut parts: Vec<String> = sections
            .iter()
            .flat_map(|s| {
                [&s.headers, &s.footers]
                    .into_iter()
                    .flat_map(|r| [&r.default, &r.first, &r.even])
                    .flatten()
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        // Ordem estável: ids e links iguais a cada abertura.
        parts.sort();
        for part in parts {
            if !pkg.has(&part) {
                continue;
            }
            let xml = pkg.read(&part)?;
            let prels = story_rels(&mut pkg, &part)?;
            let mut story = Story::new(&styles, &numbering, &theme, prels, &mut shared, false);
            let mut rd = enter(&xml, &["hdr", "ftr"])?;
            let blocks = story.blocks(&mut rd)?;
            stories.insert(part, blocks);
        }

        // Notas e comentários.
        let mut notes = Vec::new();
        for (suffix, kind, root, item) in [
            ("/footnotes", NoteKind::Footnote, "footnotes", "footnote"),
            ("/endnotes", NoteKind::Endnote, "endnotes", "endnote"),
        ] {
            let Some(part) = find(suffix).filter(|p| pkg.has(p)) else {
                continue;
            };
            let xml = pkg.read(&part)?;
            let prels = story_rels(&mut pkg, &part)?;
            let mut story = Story::new(&styles, &numbering, &theme, prels, &mut shared, false);
            let mut rd = enter(&xml, &[root])?;
            loop {
                match rd.read_event().map_err(corrupt)? {
                    Event::Start(e) if e.local_name().as_ref() == item => {
                        let id: i64 = props::num(&e, "id").unwrap_or(0);
                        let special = attr(&e, "type").is_some_and(|t| t != "normal");
                        if special {
                            skip(&mut rd)?;
                            continue;
                        }
                        story.note = Some((kind, id));
                        story.reset_fields();
                        let blocks = story.blocks(&mut rd)?;
                        notes.push(Note { kind, id, blocks });
                    }
                    Event::Start(_) => skip(&mut rd)?,
                    Event::End(_) | Event::Eof => break,
                    _ => {}
                }
            }
        }
        let mut comments = Vec::new();
        if let Some(part) = find("/comments").filter(|p| pkg.has(p)) {
            let xml = pkg.read(&part)?;
            let prels = story_rels(&mut pkg, &part)?;
            let mut story = Story::new(&styles, &numbering, &theme, prels, &mut shared, false);
            let mut rd = enter(&xml, &["comments"])?;
            loop {
                match rd.read_event().map_err(corrupt)? {
                    Event::Start(e) if e.local_name().as_ref() == "comment" => {
                        story.reset_fields();
                        let c = Comment {
                            id: props::num(&e, "id").unwrap_or(0),
                            author: attr(&e, "author").unwrap_or_default(),
                            initials: attr(&e, "initials").unwrap_or_default(),
                            date: attr(&e, "date"),
                            blocks: story.blocks(&mut rd)?,
                        };
                        comments.push(c);
                    }
                    Event::Start(_) => skip(&mut rd)?,
                    Event::End(_) | Event::Eof => break,
                    _ => {}
                }
            }
        }

        let images = std::mem::take(&mut shared.images);
        let links = std::mem::take(&mut shared.links);
        let link_tags = std::mem::take(&mut shared.link_tags);
        let in_run = std::mem::take(&mut shared.in_run);
        let link_spans = std::mem::take(&mut shared.link_spans);
        let field_groups = std::mem::take(&mut shared.field_groups);
        drop(pkg);
        Ok(Document {
            bytes,
            limit,
            main,
            body,
            sections,
            links,
            stories,
            notes,
            comments,
            styles: styles.list(),
            images,
            track_revisions: set.track,
            even_and_odd: set.even_odd,
            default_tab: set.tab,
            style_defs: styles,
            numbering,
            theme,
            rels,
            link_tags,
            link_spans,
            in_run,
            field_groups,
        })
    }

    /// Blocos do corpo, na ordem do arquivo.
    pub fn body(&self) -> &[Block] {
        &self.body
    }

    /// Seções; a última é a do fim do documento.
    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// Blocos de um cabeçalho ou rodapé (caminho de [`HeaderRefs`]).
    pub fn story(&self, part: &str) -> Option<&[Block]> {
        self.stories.get(part).map(Vec::as_slice)
    }

    pub fn links(&self) -> &[LinkTarget] {
        &self.links
    }

    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    pub fn comments(&self) -> &[Comment] {
        &self.comments
    }

    /// Estilos do documento, na ordem do arquivo.
    pub fn styles(&self) -> &[StyleInfo] {
        &self.styles
    }

    /// Formatação que um parágrafo sem formatação direta teria com o estilo
    /// `id` (`None`: o padrão), com os padrões do documento: o que a tela
    /// mostra quando a pessoa troca o estilo (spec 50 R6). Estilo embutido
    /// que o arquivo ainda não tem ([`blank`]): a definição que o Papeo
    /// acrescenta ao gravar, sobre o estilo padrão do documento.
    pub fn style_format(&self, id: Option<&str>) -> (ParaFmt, RunFmt) {
        let defs = &self.style_defs;
        let mut p = defs.default_ppr.clone();
        let mut r = defs.default_rpr.clone();
        let own = id
            .and_then(|i| defs.get(i))
            .filter(|s| s.info.kind == StyleKind::Paragraph);
        match (own, id) {
            (None, Some(i)) if blank::BUILTIN.contains(&i) => {
                if let Some(base) = defs.para_id(None) {
                    let (sp, sr) = defs.para(base);
                    p.merge(&sp);
                    r.merge(&sr);
                }
                let xml = format!(
                    r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">{}</w:styles>"#,
                    blank::style_xml(i, "w:")
                );
                if let Ok(extra) = Styles::parse(xml.as_bytes()) {
                    let (sp, sr) = extra.para(i);
                    p.merge(&sp);
                    r.merge(&sr);
                }
            }
            _ => {
                if let Some(sid) = defs.para_id(id) {
                    let (sp, sr) = defs.para(sid);
                    p.merge(&sp);
                    r.merge(&sr);
                }
            }
        }
        let mut f = r.resolve(&self.theme);
        f.style = None;
        (p.resolve(), f)
    }

    /// "Controlar alterações" ligado no arquivo (R13).
    pub fn track_revisions(&self) -> bool {
        self.track_revisions
    }

    pub fn even_and_odd_headers(&self) -> bool {
        self.even_and_odd
    }

    /// Distância das tabulações padrão, em twips.
    pub fn default_tab(&self) -> u32 {
        self.default_tab
    }

    /// Caminho da parte principal (`word/document.xml`).
    pub fn main_part(&self) -> &str {
        &self.main
    }

    /// Bytes de uma imagem usada pelo documento. Só partes que aparecem
    /// como imagem no modelo; qualquer outra é recusada.
    pub fn image(&self, part: &str) -> Result<Vec<u8>, Error> {
        if !self.images.contains(part) {
            return Err(corrupt(format!("{part}: not an image of this document")));
        }
        let mut pkg = Package::open(&self.bytes, self.limit)?;
        pkg.read(part)
    }

    /// Bytes do arquivo como foi aberto.
    pub fn original(&self) -> &[u8] {
        &self.bytes
    }
}

/// Tipo MIME de uma imagem pela extensão (para a tela).
pub fn image_mime(part: &str) -> &'static str {
    match part
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg" | "jpeg" | "jpe") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("bmp") => "image/bmp",
        Some("tif" | "tiff") => "image/tiff",
        Some("svg") => "image/svg+xml",
        Some("webp") => "image/webp",
        Some("emf") => "image/x-emf",
        Some("wmf") => "image/x-wmf",
        _ => "application/octet-stream",
    }
}

fn story_rels(pkg: &mut Package, part: &str) -> Result<Vec<Rel>, Error> {
    let name = rels_name(part);
    if !pkg.has(&name) {
        return Ok(Vec::new());
    }
    parse_rels_with_external(&pkg.read(&name)?, dir_of(part))
}
