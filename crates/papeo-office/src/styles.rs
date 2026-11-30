//! Estilos da pasta (`styles.xml`, spec 35 R4): leitura do que a grade
//! precisa para desenhar a célula e criação de estilos novos sem mexer nos
//! que já existem (só acrescenta fonte, preenchimento, `numFmt` e `xf`).

use std::collections::HashMap;

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use crate::error::{corrupt, Error};
use crate::xml::{attr, escape, prefix_of};

/// Alinhamento horizontal (`alignment/@horizontal`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HAlign {
    General,
    Left,
    Center,
    Right,
    Fill,
    Justify,
    CenterContinuous,
    Distributed,
}

impl HAlign {
    pub fn parse(s: &str) -> Option<HAlign> {
        Some(match s {
            "general" => HAlign::General,
            "left" => HAlign::Left,
            "center" => HAlign::Center,
            "right" => HAlign::Right,
            "fill" => HAlign::Fill,
            "justify" => HAlign::Justify,
            "centerContinuous" => HAlign::CenterContinuous,
            "distributed" => HAlign::Distributed,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            HAlign::General => "general",
            HAlign::Left => "left",
            HAlign::Center => "center",
            HAlign::Right => "right",
            HAlign::Fill => "fill",
            HAlign::Justify => "justify",
            HAlign::CenterContinuous => "centerContinuous",
            HAlign::Distributed => "distributed",
        }
    }
}

/// Alinhamento vertical (`alignment/@vertical`; o padrão do Excel é embaixo).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VAlign {
    Top,
    Center,
    Bottom,
    Justify,
    Distributed,
}

impl VAlign {
    pub fn parse(s: &str) -> Option<VAlign> {
        Some(match s {
            "top" => VAlign::Top,
            "center" => VAlign::Center,
            "bottom" => VAlign::Bottom,
            "justify" => VAlign::Justify,
            "distributed" => VAlign::Distributed,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            VAlign::Top => "top",
            VAlign::Center => "center",
            VAlign::Bottom => "bottom",
            VAlign::Justify => "justify",
            VAlign::Distributed => "distributed",
        }
    }
}

/// Estilo de uma célula, já resolvido para desenhar.
#[derive(Clone, Debug, PartialEq)]
pub struct CellStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// Cor do texto em `0xRRGGBB` (`None`: automática).
    pub color: Option<u32>,
    /// Cor de fundo sólido em `0xRRGGBB` (`None`: sem preenchimento ou padrão
    /// que a grade não desenha).
    pub fill: Option<u32>,
    pub size: Option<f64>,
    pub font: Option<String>,
    pub horizontal: Option<HAlign>,
    pub vertical: Option<VAlign>,
    pub wrap: bool,
    /// Código do formato de número (forma do arquivo; interno já resolvido
    /// para o código en-US, ou `None` para "Geral").
    pub num_fmt: Option<String>,
    /// Índice do formato interno (0–49), para resolver por idioma (14, 22).
    pub num_fmt_id: u32,
}

/// Mudança de formato pedida pela interface; `None` não mexe.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FormatChange {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    /// `Some(None)`: cor automática.
    pub color: Option<Option<u32>>,
    /// `Some(None)`: sem preenchimento.
    pub fill: Option<Option<u32>>,
    /// `Some(None)`: alinhamento geral.
    pub horizontal: Option<Option<HAlign>>,
    pub vertical: Option<Option<VAlign>>,
    pub wrap: Option<bool>,
    /// Código na forma do arquivo; `"General"` volta para "Geral".
    pub num_fmt: Option<String>,
}

impl FormatChange {
    fn key(&self) -> String {
        format!("{self:?}")
    }

    fn touches_font(&self) -> bool {
        self.bold.is_some()
            || self.italic.is_some()
            || self.underline.is_some()
            || self.strike.is_some()
            || self.color.is_some()
    }
}

/// Elemento filho guardado como veio: nome local e XML completo.
#[derive(Clone, Debug, PartialEq)]
struct Child {
    name: String,
    xml: String,
}

#[derive(Clone, Debug, PartialEq)]
struct Font {
    children: Vec<Child>,
}

#[derive(Clone, Debug, PartialEq)]
struct Xf {
    /// Atributos na ordem do arquivo.
    attrs: Vec<(String, String)>,
    /// Atributos de `<alignment>` (se havia).
    alignment: Option<Vec<(String, String)>>,
    /// Outros filhos (`protection`, `extLst`), como vieram.
    rest: Vec<String>,
}

impl Xf {
    fn get(&self, k: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(a, _)| a == k)
            .map(|(_, v)| v.as_str())
    }

    fn set(&mut self, k: &str, v: String) {
        match self.attrs.iter_mut().find(|(a, _)| a == k) {
            Some(x) => x.1 = v,
            None => self.attrs.push((k.to_string(), v)),
        }
    }

    fn num(&self, k: &str) -> u32 {
        self.get(k).and_then(|v| v.trim().parse().ok()).unwrap_or(0)
    }

    fn align(&self, k: &str) -> Option<&str> {
        self.alignment
            .as_ref()?
            .iter()
            .find(|(a, _)| a == k)
            .map(|(_, v)| v.as_str())
    }

    fn xml(&self, p: &str) -> String {
        let mut s = format!("<{p}xf");
        for (k, v) in &self.attrs {
            s.push_str(&format!(" {k}=\"{}\"", escape(v)));
        }
        if self.alignment.is_none() && self.rest.is_empty() {
            s.push_str("/>");
            return s;
        }
        s.push('>');
        if let Some(a) = &self.alignment {
            s.push_str(&format!("<{p}alignment"));
            for (k, v) in a {
                s.push_str(&format!(" {k}=\"{}\"", escape(v)));
            }
            s.push_str("/>");
        }
        for r in &self.rest {
            s.push_str(r);
        }
        s.push_str(&format!("</{p}xf>"));
        s
    }
}

pub(crate) struct Styles {
    prefix: String,
    num_fmts: HashMap<u32, String>,
    /// Quantos `<numFmt>` o arquivo traz (para o `count`).
    num_fmts_read: usize,
    fonts: Vec<Font>,
    /// Preenchimento sólido resolvido de cada `<fill>` (para desenhar).
    fills: Vec<Option<u32>>,
    xfs: Vec<Xf>,
    theme: Vec<u32>,
    indexed: Vec<u32>,
    /// Acréscimos ainda não gravados (XML de cada elemento novo).
    new_num_fmts: Vec<(u32, String)>,
    new_fonts: Vec<String>,
    new_fills: Vec<String>,
    new_xfs: Vec<String>,
    /// (estilo base, mudança) → estilo resultante.
    memo: HashMap<(u32, String), u32>,
    /// Sem `styles.xml` no pacote: nada pode ser acrescentado.
    present: bool,
}

/// Paleta indexada padrão do Excel (0–63).
const INDEXED: [u32; 64] = [
    0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x000000,
    0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x800000, 0x008000,
    0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080, 0x9999FF, 0x993366, 0xFFFFCC,
    0xCCFFFF, 0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF, 0x000080, 0xFF00FF, 0xFFFF00, 0x00FFFF,
    0x800080, 0x800000, 0x008080, 0x0000FF, 0x00CCFF, 0xCCFFFF, 0xCCFFCC, 0xFFFF99, 0x99CCFF,
    0xFF99CC, 0xCC99FF, 0xFFCC99, 0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900, 0xFF6600,
    0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399,
    0x333333,
];

/// Tema padrão do Office (quando o pacote não traz tema), na ordem de
/// índice do Excel: lt1, dk1, lt2, dk2, accent1–6, hlink, folHlink.
const DEFAULT_THEME: [u32; 12] = [
    0xFFFFFF, 0x000000, 0xE7E6E6, 0x44546A, 0x4472C4, 0xED7D31, 0xA5A5A5, 0xFFC000, 0x5B9BD5,
    0x70AD47, 0x0563C1, 0x954F72,
];

pub(crate) fn default_theme() -> Vec<u32> {
    DEFAULT_THEME.to_vec()
}

/// Lê as cores do tema (`a:clrScheme`) na ordem de índice do Excel.
pub(crate) fn theme_colors(xml: &[u8]) -> Vec<u32> {
    let mut rd = Reader::from_reader(xml);
    let order = [
        "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5",
        "accent6", "hlink", "folHlink",
    ];
    let mut found: HashMap<&str, u32> = HashMap::new();
    let mut current: Option<&str> = None;
    let mut in_scheme = false;
    while let Ok(ev) = rd.read_event() {
        match ev {
            Event::Start(e) if e.local_name().as_ref() == "clrScheme" => in_scheme = true,
            Event::End(e) if e.local_name().as_ref() == "clrScheme" => break,
            Event::Start(e) if in_scheme => {
                let n = e.local_name();
                current = order.iter().copied().find(|o| *o == n.as_ref());
            }
            Event::Empty(e) if in_scheme => {
                let v = match e.local_name().as_ref() {
                    "srgbClr" => attr(&e, "val"),
                    "sysClr" => attr(&e, "lastClr"),
                    _ => None,
                };
                if let (Some(c), Some(v)) =
                    (current, v.and_then(|v| u32::from_str_radix(&v, 16).ok()))
                {
                    found.entry(c).or_insert(v);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if found.len() < 12 {
        return DEFAULT_THEME.to_vec();
    }
    // Excel: 0 = lt1, 1 = dk1, 2 = lt2, 3 = dk2, depois na ordem.
    let get = |k: &str| found.get(k).copied().unwrap_or(0);
    let mut v = vec![get("lt1"), get("dk1"), get("lt2"), get("dk2")];
    v.extend(order[4..].iter().map(|k| get(k)));
    v
}

/// Aplica o `tint` do Excel (clareia ou escurece na luminosidade HLS).
fn tint(rgb: u32, t: f64) -> u32 {
    if t == 0.0 {
        return rgb;
    }
    let (r, g, b) = (
        f64::from((rgb >> 16) & 0xFF) / 255.0,
        f64::from((rgb >> 8) & 0xFF) / 255.0,
        f64::from(rgb & 0xFF) / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let mut l = (max + min) / 2.0;
    let d = max - min;
    let (mut h, s) = if d == 0.0 {
        (0.0, 0.0)
    } else {
        let s = if l > 0.5 {
            d / (2.0 - max - min)
        } else {
            d / (max + min)
        };
        let h = if max == r {
            (g - b) / d + if g < b { 6.0 } else { 0.0 }
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        (h / 6.0, s)
    };
    l = if t < 0.0 {
        l * (1.0 + t)
    } else {
        l * (1.0 - t) + t
    };
    let hue = |p: f64, q: f64, mut x: f64| {
        if x < 0.0 {
            x += 1.0;
        }
        if x > 1.0 {
            x -= 1.0;
        }
        if x < 1.0 / 6.0 {
            p + (q - p) * 6.0 * x
        } else if x < 0.5 {
            q
        } else if x < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - x) * 6.0
        } else {
            p
        }
    };
    let (r, g, b) = if s == 0.0 {
        (l, l, l)
    } else {
        let q = if l < 0.5 {
            l * (1.0 + s)
        } else {
            l + s - l * s
        };
        let p = 2.0 * l - q;
        h = h.rem_euclid(1.0);
        (
            hue(p, q, h + 1.0 / 3.0),
            hue(p, q, h),
            hue(p, q, h - 1.0 / 3.0),
        )
    };
    let c = |x: f64| ((x * 255.0).round().clamp(0.0, 255.0)) as u32;
    (c(r) << 16) | (c(g) << 8) | c(b)
}

fn attrs_of(e: &BytesStart) -> Vec<(String, String)> {
    e.attributes()
        .with_checks(false)
        .flatten()
        .map(|a| {
            let k: &str = a.key.as_ref();
            let v = a
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map(|v| v.into_owned())
                .unwrap_or_default();
            (k.to_string(), v)
        })
        .collect()
}

impl Styles {
    pub fn empty() -> Styles {
        Styles {
            prefix: String::new(),
            num_fmts: HashMap::new(),
            num_fmts_read: 0,
            fonts: Vec::new(),
            fills: Vec::new(),
            xfs: Vec::new(),
            theme: DEFAULT_THEME.to_vec(),
            indexed: INDEXED.to_vec(),
            new_num_fmts: Vec::new(),
            new_fonts: Vec::new(),
            new_fills: Vec::new(),
            new_xfs: Vec::new(),
            memo: HashMap::new(),
            present: false,
        }
    }

    pub fn parse(xml: &[u8], theme: Vec<u32>) -> Result<Styles, Error> {
        let mut st = Styles::empty();
        st.present = true;
        st.theme = theme;
        let mut rd = Reader::from_reader(xml);
        // Seção atual: numFmts, fonts, fills, cellXfs, colors.
        let mut section = String::new();
        let mut depth = 0u32;
        let mut item_start = 0usize;
        let mut font: Option<Font> = None;
        let mut xf: Option<Xf> = None;
        // `fgColor` do preenchimento sólido, resolvido depois de ler a paleta
        // (`<colors>` vem depois de `<fills>`).
        let mut fill_color: Option<Option<String>> = None;
        let mut raw_fills: Vec<Option<String>> = Vec::new();
        let mut fill_solid = false;
        let mut in_indexed = false;
        let mut indexed: Vec<u32> = Vec::new();
        loop {
            let start = rd.buffer_position() as usize;
            let ev = rd.read_event().map_err(corrupt)?;
            let end = rd.buffer_position() as usize;
            let raw = |a: usize, b: usize| String::from_utf8_lossy(&xml[a..b]).into_owned();
            match ev {
                Event::Start(e) | Event::Empty(e) if depth == 0 => {
                    if e.local_name().as_ref() == "styleSheet" {
                        st.prefix = prefix_of(&e);
                    }
                    if matches!(ev_kind(&xml[start..end]), Kind::Start) {
                        depth = 1;
                    }
                }
                Event::Start(e) if depth == 1 => {
                    section = e.local_name().as_ref().to_string();
                    depth = 2;
                }
                Event::Empty(_) if depth == 1 => {}
                Event::End(_) if depth == 2 => {
                    section.clear();
                    depth = 1;
                }
                Event::End(_) if depth == 1 => depth = 0,
                // Itens das seções.
                Event::Empty(e) if depth == 2 => {
                    match (section.as_str(), e.local_name().as_ref()) {
                        ("numFmts", "numFmt") => {
                            st.read_num_fmt(&e);
                        }
                        ("fonts", "font") => st.fonts.push(Font {
                            children: Vec::new(),
                        }),
                        ("fills", "fill") => raw_fills.push(None),
                        ("cellXfs", "xf") => st.xfs.push(Xf {
                            attrs: attrs_of(&e),
                            alignment: None,
                            rest: Vec::new(),
                        }),
                        _ => {}
                    }
                }
                // `<numFmt …></numFmt>`: os mesmos atributos.
                Event::Start(e)
                    if depth == 2
                        && section == "numFmts"
                        && e.local_name().as_ref() == "numFmt" =>
                {
                    st.read_num_fmt(&e);
                    skip_element(&mut rd)?;
                }
                Event::Start(e) if depth == 2 => {
                    depth = 3;
                    item_start = start;
                    match (section.as_str(), e.local_name().as_ref()) {
                        ("fonts", "font") => {
                            font = Some(Font {
                                children: Vec::new(),
                            })
                        }
                        ("fills", "fill") => {
                            fill_color = Some(None);
                            fill_solid = false;
                        }
                        ("cellXfs", "xf") => {
                            xf = Some(Xf {
                                attrs: attrs_of(&e),
                                alignment: None,
                                rest: Vec::new(),
                            })
                        }
                        ("colors", "indexedColors") => in_indexed = true,
                        _ => {}
                    }
                }
                Event::End(_) if depth == 3 => {
                    depth = 2;
                    if let Some(f) = font.take() {
                        st.fonts.push(f);
                    }
                    if let Some(c) = fill_color.take() {
                        raw_fills.push(if fill_solid { c } else { None });
                    }
                    if let Some(x) = xf.take() {
                        st.xfs.push(x);
                    }
                    in_indexed = false;
                    let _ = item_start;
                }
                // Filhos dos itens.
                Event::Empty(e) if depth >= 3 => {
                    let name = e.local_name().as_ref().to_string();
                    if let Some(f) = font.as_mut() {
                        if depth == 3 {
                            f.children.push(Child {
                                name,
                                xml: raw(start, end),
                            });
                        }
                    } else if let Some(x) = xf.as_mut() {
                        if depth == 3 && name == "alignment" {
                            x.alignment = Some(attrs_of(&e));
                        } else if depth == 3 {
                            x.rest.push(raw(start, end));
                        }
                    } else if fill_color.is_some() && name == "fgColor" {
                        fill_color = Some(Some(raw(start, end)));
                    } else if in_indexed && name == "rgbColor" {
                        if let Some(v) =
                            attr(&e, "rgb").and_then(|v| u32::from_str_radix(&v, 16).ok())
                        {
                            indexed.push(v & 0xFF_FFFF);
                        }
                    }
                }
                Event::Start(e) if depth >= 3 => {
                    let name = e.local_name().as_ref().to_string();
                    if fill_color.is_some() && name == "patternFill" {
                        fill_solid = attr(&e, "patternType").as_deref() == Some("solid");
                    }
                    if depth == 3 && name == "alignment" {
                        if let Some(x) = xf.as_mut() {
                            x.alignment = Some(attrs_of(&e));
                            skip_element(&mut rd)?;
                            continue;
                        }
                    }
                    // Filho com conteúdo (raro em fonte/xf): guarda inteiro.
                    if depth == 3 && (font.is_some() || xf.is_some()) {
                        let child_end = skip_element(&mut rd)?;
                        let xmlc = raw(start, child_end);
                        if let Some(f) = font.as_mut() {
                            f.children.push(Child { name, xml: xmlc });
                        } else if let Some(x) = xf.as_mut() {
                            x.rest.push(xmlc);
                        }
                        continue;
                    }
                    depth += 1;
                }
                Event::End(_) if depth > 3 => depth -= 1,
                Event::Eof => break,
                _ => {}
            }
        }
        if !indexed.is_empty() {
            st.indexed = indexed;
        }
        st.fills = raw_fills
            .iter()
            .map(|f| {
                let mut rd = Reader::from_reader(f.as_deref()?.as_bytes());
                match rd.read_event() {
                    Ok(Event::Empty(e) | Event::Start(e)) => st.color_of(&e),
                    _ => None,
                }
            })
            .collect();
        Ok(st)
    }

    fn read_num_fmt(&mut self, e: &BytesStart) {
        self.num_fmts_read += 1;
        if let (Some(id), Some(code)) = (attr(e, "numFmtId"), attr(e, "formatCode")) {
            if let Ok(id) = id.trim().parse() {
                self.num_fmts.insert(id, code);
            }
        }
    }

    /// Cor de um elemento `<color>`/`<fgColor>` resolvida em RGB.
    fn color_of(&self, e: &BytesStart) -> Option<u32> {
        let base = if let Some(rgb) = attr(e, "rgb") {
            let v = u32::from_str_radix(rgb.trim(), 16).ok()?;
            Some(v & 0xFF_FFFF)
        } else if let Some(t) = attr(e, "theme") {
            self.theme.get(t.trim().parse::<usize>().ok()?).copied()
        } else if let Some(i) = attr(e, "indexed") {
            let i: usize = i.trim().parse().ok()?;
            // 64 e 65: cores do sistema (automáticas).
            self.indexed.get(i).copied()
        } else {
            None
        }?;
        let t = attr(e, "tint")
            .and_then(|t| t.trim().parse::<f64>().ok())
            .unwrap_or(0.0);
        Some(tint(base, t))
    }

    /// Código do formato de número do estilo (`None`: Geral).
    pub fn num_fmt_code(&self, id: u32) -> Option<String> {
        if id == 0 {
            return None;
        }
        self.num_fmts
            .get(&id)
            .cloned()
            .or_else(|| crate::numfmt::builtin(id, crate::formula::Locale::En).map(str::to_string))
    }

    pub fn cell_style(&self, s: u32) -> CellStyle {
        let mut out = CellStyle {
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            color: None,
            fill: None,
            size: None,
            font: None,
            horizontal: None,
            vertical: None,
            wrap: false,
            num_fmt: None,
            num_fmt_id: 0,
        };
        let Some(xf) = self.xfs.get(s as usize) else {
            return out;
        };
        out.num_fmt_id = xf.num("numFmtId");
        out.num_fmt = self.num_fmt_code(out.num_fmt_id);
        out.fill = self.fills.get(xf.num("fillId") as usize).copied().flatten();
        out.horizontal = xf.align("horizontal").and_then(HAlign::parse);
        out.vertical = xf.align("vertical").and_then(VAlign::parse);
        out.wrap = xf
            .align("wrapText")
            .is_some_and(|v| v == "1" || v == "true");
        if let Some(f) = self.fonts.get(xf.num("fontId") as usize) {
            for c in &f.children {
                let mut rd = Reader::from_reader(c.xml.as_bytes());
                let Ok(Event::Empty(e) | Event::Start(e)) = rd.read_event() else {
                    continue;
                };
                let off = |e: &BytesStart| attr(e, "val").is_some_and(|v| v == "0" || v == "false");
                match c.name.as_str() {
                    "b" => out.bold = !off(&e),
                    "i" => out.italic = !off(&e),
                    "strike" => out.strike = !off(&e),
                    "u" => out.underline = attr(&e, "val").is_none_or(|v| v != "none"),
                    "sz" => out.size = attr(&e, "val").and_then(|v| v.trim().parse().ok()),
                    "name" => out.font = attr(&e, "val"),
                    "color" => out.color = self.color_of(&e),
                    _ => {}
                }
            }
        }
        out
    }

    /// Índice do estilo com a mudança aplicada; acrescenta o que faltar.
    pub fn derive(&mut self, base: u32, change: &FormatChange) -> Result<u32, Error> {
        if !self.present {
            return Err(corrupt("package without styles.xml"));
        }
        let key = (base, change.key());
        if let Some(&s) = self.memo.get(&key) {
            return Ok(s);
        }
        let p = self.prefix.clone();
        let mut xf = self
            .xfs
            .get(base as usize)
            .cloned()
            .or_else(|| self.xfs.first().cloned())
            .ok_or_else(|| corrupt("styles.xml without cellXfs"))?;
        if change.touches_font() {
            let mut font = self
                .fonts
                .get(xf.num("fontId") as usize)
                .cloned()
                .unwrap_or(Font {
                    children: Vec::new(),
                });
            let mut toggle = |name: &str, on: Option<bool>, xml: &str| {
                let at = font.children.iter().position(|c| c.name == name);
                match (on, at) {
                    // Já no estado pedido: a fonte fica igual (sem estilo novo).
                    (Some(on), Some(i)) if flag_on(&font.children[i]) == on => {}
                    (Some(true), Some(i)) => font.children[i].xml = xml.into(),
                    // `b`, `i`, `strike` e `u` vêm antes de `sz` e da cor.
                    (Some(true), None) => font.children.insert(
                        0,
                        Child {
                            name: name.into(),
                            xml: xml.into(),
                        },
                    ),
                    (Some(false), Some(i)) => {
                        font.children.remove(i);
                    }
                    _ => {}
                }
            };
            toggle("b", change.bold, &format!("<{p}b/>"));
            toggle("i", change.italic, &format!("<{p}i/>"));
            toggle("strike", change.strike, &format!("<{p}strike/>"));
            toggle("u", change.underline, &format!("<{p}u/>"));
            if let Some(c) = change.color {
                font.children.retain(|c| c.name != "color");
                if let Some(rgb) = c {
                    // Cor antes do nome, como o Excel grava.
                    let at = font
                        .children
                        .iter()
                        .position(|c| c.name == "name" || c.name == "family" || c.name == "scheme")
                        .unwrap_or(font.children.len());
                    font.children.insert(
                        at,
                        Child {
                            name: "color".into(),
                            xml: format!("<{p}color rgb=\"FF{rgb:06X}\"/>"),
                        },
                    );
                }
            }
            let id = match self.fonts.iter().position(|f| *f == font) {
                Some(i) => i,
                None => {
                    let body: String = font.children.iter().map(|c| c.xml.as_str()).collect();
                    self.new_fonts.push(format!("<{p}font>{body}</{p}font>"));
                    self.fonts.push(font);
                    self.fonts.len() - 1
                }
            };
            if xf.num("fontId") as usize != id {
                xf.set("fontId", id.to_string());
                xf.set("applyFont", "1".into());
            }
        }
        if let Some(fill) = change.fill {
            let id = match fill {
                None => 0,
                Some(rgb) => match self.fills.iter().position(|f| *f == Some(rgb)) {
                    Some(i) => i,
                    None => {
                        self.new_fills.push(format!(
                            "<{p}fill><{p}patternFill patternType=\"solid\"><{p}fgColor rgb=\"FF{rgb:06X}\"/><{p}bgColor indexed=\"64\"/></{p}patternFill></{p}fill>"
                        ));
                        self.fills.push(Some(rgb));
                        self.fills.len() - 1
                    }
                },
            };
            if xf.num("fillId") as usize != id {
                xf.set("fillId", id.to_string());
                xf.set("applyFill", "1".into());
            }
        }
        if let Some(code) = &change.num_fmt {
            let id = self.num_fmt_id(code);
            if xf.num("numFmtId") != id {
                xf.set("numFmtId", id.to_string());
                xf.set("applyNumberFormat", "1".into());
            }
        }
        let align_change =
            change.horizontal.is_some() || change.vertical.is_some() || change.wrap.is_some();
        if align_change {
            let mut a = xf.alignment.clone().unwrap_or_default();
            // No lugar, para não reordenar os atributos à toa.
            let mut put = |k: &str, v: Option<String>| match (a.iter().position(|(x, _)| x == k), v)
            {
                (Some(i), Some(v)) => a[i].1 = v,
                (Some(i), None) => {
                    a.remove(i);
                }
                (None, Some(v)) => a.push((k.to_string(), v)),
                (None, None) => {}
            };
            if let Some(h) = change.horizontal {
                put(
                    "horizontal",
                    h.filter(|h| *h != HAlign::General).map(|h| h.name().into()),
                );
            }
            if let Some(v) = change.vertical {
                put(
                    "vertical",
                    v.filter(|v| *v != VAlign::Bottom).map(|v| v.name().into()),
                );
            }
            if let Some(w) = change.wrap {
                put("wrapText", w.then(|| "1".into()));
            }
            let a = (!a.is_empty()).then_some(a);
            if xf.alignment != a {
                xf.alignment = a;
                xf.set("applyAlignment", "1".into());
            }
        }
        let id = match self.xfs.iter().position(|x| *x == xf) {
            Some(i) => i,
            None => {
                self.new_xfs.push(xf.xml(&p));
                self.xfs.push(xf);
                self.xfs.len() - 1
            }
        };
        let id = u32::try_from(id).map_err(|_| Error::TooLarge)?;
        self.memo.insert(key, id);
        Ok(id)
    }

    /// Id de um código de formato: interno, personalizado existente ou novo.
    fn num_fmt_id(&mut self, code: &str) -> u32 {
        if code.eq_ignore_ascii_case("general") {
            return 0;
        }
        if let Some(id) =
            (1..50).find(|&i| crate::numfmt::builtin(i, crate::formula::Locale::En) == Some(code))
        {
            return id;
        }
        if let Some((&id, _)) = self.num_fmts.iter().find(|(_, c)| c.as_str() == code) {
            return id;
        }
        // Menor id livre a partir de 164 (ids enormes de arquivo hostil não
        // levam a estouro).
        let id = (164..u32::MAX)
            .find(|i| !self.num_fmts.contains_key(i))
            .unwrap_or(u32::MAX);
        self.num_fmts.insert(id, code.to_string());
        let p = &self.prefix;
        self.new_num_fmts.push((
            id,
            format!(
                "<{p}numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>",
                escape(code)
            ),
        ));
        id
    }

    pub fn is_modified(&self) -> bool {
        !(self.new_num_fmts.is_empty()
            && self.new_fonts.is_empty()
            && self.new_fills.is_empty()
            && self.new_xfs.is_empty())
    }

    /// Depois de gravar, os acréscimos já estão no arquivo base.
    pub fn saved(&mut self) {
        self.num_fmts_read += self.new_num_fmts.len();
        self.new_num_fmts.clear();
        self.new_fonts.clear();
        self.new_fills.clear();
        self.new_xfs.clear();
    }

    /// `styles.xml` com os acréscimos no fim de cada lista e `count`
    /// atualizado; o resto sai byte a byte igual.
    pub fn write(&self, xml: &[u8]) -> Result<Vec<u8>, Error> {
        let mut out = Vec::with_capacity(xml.len() + 1024);
        let mut rd = Reader::from_reader(xml);
        let mut copied = 0usize;
        let mut depth = 0u32;
        let p = &self.prefix;
        let mut numfmts_seen = false;
        let lists: [(&str, Vec<&str>); 4] = [
            (
                "numFmts",
                self.new_num_fmts.iter().map(|x| x.1.as_str()).collect(),
            ),
            ("fonts", self.new_fonts.iter().map(String::as_str).collect()),
            ("fills", self.new_fills.iter().map(String::as_str).collect()),
            ("cellXfs", self.new_xfs.iter().map(String::as_str).collect()),
        ];
        let added = |name: &str| {
            lists
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| v.clone())
        };
        loop {
            let start = rd.buffer_position() as usize;
            let ev = rd.read_event().map_err(corrupt)?;
            let end = rd.buffer_position() as usize;
            match ev {
                Event::Start(e) if depth == 0 => {
                    depth = 1;
                    let _ = e;
                }
                Event::Start(e) | Event::Empty(e) if depth == 1 => {
                    let name = e.local_name().as_ref().to_string();
                    let empty = xml[start..end].ends_with(b"/>");
                    if !numfmts_seen && name != "numFmts" && !self.new_num_fmts.is_empty() {
                        // Sem `<numFmts>`: cria antes do primeiro filho.
                        out.extend_from_slice(&xml[copied..start]);
                        let items: String =
                            self.new_num_fmts.iter().map(|x| x.1.as_str()).collect();
                        out.extend_from_slice(
                            format!(
                                "<{p}numFmts count=\"{}\">{items}</{p}numFmts>",
                                self.new_num_fmts.len()
                            )
                            .as_bytes(),
                        );
                        copied = start;
                    }
                    numfmts_seen = true;
                    if let Some(items) = added(&name).filter(|v| !v.is_empty()) {
                        let total = match name.as_str() {
                            "numFmts" => self.num_fmts_read + items.len(),
                            "fonts" => self.fonts.len(),
                            "fills" => self.fills.len(),
                            _ => self.xfs.len(),
                        };
                        out.extend_from_slice(&xml[copied..start]);
                        let mut open = crate::write::open_tag_without(&e, "count");
                        open.truncate(open.len() - 1);
                        out.extend_from_slice(&open);
                        out.extend_from_slice(format!(" count=\"{total}\">").as_bytes());
                        if empty {
                            out.extend_from_slice(items.concat().as_bytes());
                            out.extend_from_slice(format!("</{p}{name}>").as_bytes());
                            copied = end;
                        } else {
                            copied = end;
                            let close = skip_to_end_of(&mut rd)?;
                            out.extend_from_slice(&xml[copied..close]);
                            out.extend_from_slice(items.concat().as_bytes());
                            copied = close;
                        }
                        continue;
                    }
                    if !empty {
                        depth = 2;
                    }
                }
                Event::Start(_) => depth += 1,
                Event::End(_) => depth = depth.saturating_sub(1),
                Event::Eof => break,
                _ => {}
            }
        }
        out.extend_from_slice(&xml[copied..]);
        Ok(out)
    }
}

/// Estado efetivo de `<b>`, `<i>`, `<strike>` ou `<u>` presente na fonte.
fn flag_on(c: &Child) -> bool {
    let mut rd = Reader::from_reader(c.xml.as_bytes());
    let Ok(Event::Empty(e) | Event::Start(e)) = rd.read_event() else {
        return false;
    };
    let val = attr(&e, "val");
    if c.name == "u" {
        val.is_none_or(|v| v != "none")
    } else {
        val.is_none_or(|v| v != "0" && v != "false")
    }
}

enum Kind {
    Start,
    Empty,
}

fn ev_kind(tag: &[u8]) -> Kind {
    if tag.ends_with(b"/>") {
        Kind::Empty
    } else {
        Kind::Start
    }
}

/// Pula o elemento aberto; devolve a posição depois do `</…>`.
fn skip_element(rd: &mut Reader<&[u8]>) -> Result<usize, Error> {
    let mut depth = 1u32;
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Start(_) => depth += 1,
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    return Ok(rd.buffer_position() as usize);
                }
            }
            Event::Eof => return Err(corrupt("element not closed")),
            _ => {}
        }
    }
}

/// Avança até o `</…>` do elemento aberto e devolve a posição de ANTES dele.
fn skip_to_end_of(rd: &mut Reader<&[u8]>) -> Result<usize, Error> {
    let mut depth = 0u32;
    loop {
        let start = rd.buffer_position() as usize;
        match rd.read_event().map_err(corrupt)? {
            Event::Start(_) => depth += 1,
            Event::End(_) if depth == 0 => return Ok(start),
            Event::End(_) => depth -= 1,
            Event::Eof => return Err(corrupt("element not closed")),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = concat!(
        r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<numFmts count="1"><numFmt numFmtId="164" formatCode="0.0%"/></numFmts>"#,
        r#"<fonts count="2"><font><sz val="11"/><color theme="1"/><name val="Calibri"/></font>"#,
        r#"<font><b/><sz val="11"/><color rgb="FFFF0000"/><name val="Calibri"/></font></fonts>"#,
        r#"<fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>"#,
        r#"<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>"#,
        r#"<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>"#,
        r#"<cellXfs count="3"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>"#,
        r#"<xf numFmtId="164" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"><alignment horizontal="center" wrapText="1"/></xf>"#,
        r#"<xf numFmtId="14" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/></cellXfs>"#,
        r#"<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>"#,
        r#"</styleSheet>"#
    );

    #[test]
    fn reads_cell_styles() {
        let st = Styles::parse(XML.as_bytes(), DEFAULT_THEME.to_vec()).unwrap();
        let s0 = st.cell_style(0);
        assert_eq!(
            (s0.bold, s0.color, s0.size),
            (false, Some(0x000000), Some(11.0))
        );
        let s1 = st.cell_style(1);
        assert!(s1.bold && s1.wrap);
        assert_eq!(s1.color, Some(0xFF0000));
        assert_eq!(s1.horizontal, Some(HAlign::Center));
        assert_eq!(s1.num_fmt.as_deref(), Some("0.0%"));
        assert_eq!(st.cell_style(2).num_fmt_id, 14);
        assert_eq!(st.cell_style(99), st.cell_style(1000));
    }

    #[test]
    fn derives_and_appends_without_touching_the_rest() {
        let mut st = Styles::parse(XML.as_bytes(), DEFAULT_THEME.to_vec()).unwrap();
        // Negrito em cima do estilo 0 reaproveita a fonte 1? Não: a 1 é vermelha.
        let bold = FormatChange {
            bold: Some(true),
            ..Default::default()
        };
        let s = st.derive(0, &bold).unwrap();
        assert_eq!(s, 3);
        assert!(st.cell_style(s).bold);
        assert_eq!(st.derive(0, &bold).unwrap(), 3, "memo");
        let fill = FormatChange {
            fill: Some(Some(0x00FF00)),
            num_fmt: Some("0.0%".into()),
            horizontal: Some(Some(HAlign::Right)),
            ..Default::default()
        };
        let s2 = st.derive(s, &fill).unwrap();
        let v = st.cell_style(s2);
        assert_eq!(
            (v.fill, v.num_fmt.as_deref(), v.horizontal),
            (Some(0x00FF00), Some("0.0%"), Some(HAlign::Right))
        );
        let new_code = FormatChange {
            num_fmt: Some("#,##0.000".into()),
            ..Default::default()
        };
        let s3 = st.derive(0, &new_code).unwrap();
        assert_eq!(st.cell_style(s3).num_fmt.as_deref(), Some("#,##0.000"));
        let out = String::from_utf8(st.write(XML.as_bytes()).unwrap()).unwrap();
        assert!(out.contains(r##"<numFmts count="2"><numFmt numFmtId="164" formatCode="0.0%"/><numFmt numFmtId="165" formatCode="#,##0.000"/></numFmts>"##), "{out}");
        assert!(out.contains(r#"<fonts count="3">"#));
        assert!(out.contains(r#"<fills count="3">"#));
        assert!(out.contains(r#"<cellXfs count="6">"#));
        // O que não é lista mexida sai igual.
        let tail = |s: &str| s[s.find("<cellStyles").unwrap()..].to_string();
        assert_eq!(tail(&out), tail(XML));
        assert!(out.contains(r#"<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>"#));
        // Relido, os estilos novos valem.
        let again = Styles::parse(out.as_bytes(), DEFAULT_THEME.to_vec()).unwrap();
        assert_eq!(again.cell_style(s2), st.cell_style(s2));
        assert_eq!(again.cell_style(s3).num_fmt.as_deref(), Some("#,##0.000"));
    }

    #[test]
    fn creates_num_fmts_when_missing() {
        let xml = XML.replace(
            r#"<numFmts count="1"><numFmt numFmtId="164" formatCode="0.0%"/></numFmts>"#,
            "",
        );
        let mut st = Styles::parse(xml.as_bytes(), DEFAULT_THEME.to_vec()).unwrap();
        let s = st
            .derive(
                0,
                &FormatChange {
                    num_fmt: Some("0.000".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let out = String::from_utf8(st.write(xml.as_bytes()).unwrap()).unwrap();
        assert!(
            out.contains(
                r#"<numFmts count="1"><numFmt numFmtId="164" formatCode="0.000"/></numFmts><fonts"#
            ),
            "{out}"
        );
        let again = Styles::parse(out.as_bytes(), DEFAULT_THEME.to_vec()).unwrap();
        assert_eq!(again.cell_style(s).num_fmt.as_deref(), Some("0.000"));
    }

    #[test]
    fn theme_tint() {
        assert_eq!(tint(0x4472C4, 0.0), 0x4472C4);
        // Branco escurecido 5% (tint -0.05) = F2F2F2, como o Excel.
        assert_eq!(tint(0xFFFFFF, -0.0499893185216834), 0xF2F2F2);
        // Accent1 clareado 80%: DAE3F3 (valor conhecido do Office 2016).
        assert_eq!(tint(0x4472C4, 0.7999816888943144), 0xDAE3F3);
    }

    #[test]
    fn odd_but_valid_files_from_review() {
        // Itens não autofechados, `count` ausente, id enorme, paleta própria
        // e negrito explícito.
        let xml = concat!(
            r#"<x:styleSheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
            r#"<x:numFmts><x:numFmt numFmtId="164" formatCode="0.0"></x:numFmt>"#,
            r#"<x:numFmt numFmtId="4294967295" formatCode="0.00"/></x:numFmts>"#,
            r#"<x:fonts count="1"><x:font><x:b val="1"/><x:sz val="11"/></x:font></x:fonts>"#,
            r#"<x:fills count="1"><x:fill><x:patternFill patternType="solid"><x:fgColor indexed="8"/></x:patternFill></x:fill></x:fills>"#,
            r#"<x:cellXfs count="1"><x:xf numFmtId="164" fontId="0" fillId="0"><x:alignment horizontal="center"></x:alignment></x:xf></x:cellXfs>"#,
            r#"<x:colors><x:indexedColors>"#,
            "<x:rgbColor rgb=\"FF000000\"/><x:rgbColor rgb=\"FF000000\"/><x:rgbColor rgb=\"FF000000\"/><x:rgbColor rgb=\"FF000000\"/>",
            "<x:rgbColor rgb=\"FF000000\"/><x:rgbColor rgb=\"FF000000\"/><x:rgbColor rgb=\"FF000000\"/><x:rgbColor rgb=\"FF000000\"/>",
            r#"<x:rgbColor rgb="FF123456"/></x:indexedColors></x:colors>"#,
            r#"</x:styleSheet>"#
        );
        let mut st = Styles::parse(xml.as_bytes(), DEFAULT_THEME.to_vec()).unwrap();
        let s0 = st.cell_style(0);
        assert_eq!(s0.num_fmt.as_deref(), Some("0.0"));
        assert_eq!(s0.horizontal, Some(HAlign::Center));
        assert_eq!(s0.fill, Some(0x123456), "paleta do arquivo");
        assert!(s0.bold);
        let bold = FormatChange {
            bold: Some(true),
            ..Default::default()
        };
        assert_eq!(st.derive(0, &bold).unwrap(), 0, "já em negrito");
        assert!(!st.is_modified());
        let s1 = st
            .derive(
                0,
                &FormatChange {
                    num_fmt: Some("0.000".into()),
                    horizontal: Some(Some(HAlign::Left)),
                    ..Default::default()
                },
            )
            .unwrap();
        let out = String::from_utf8(st.write(xml.as_bytes()).unwrap()).unwrap();
        assert!(
            out.contains(r#"<x:numFmt numFmtId="165" formatCode="0.000"/>"#),
            "{out}"
        );
        assert!(out.contains(r#"<x:numFmts count="3">"#), "{out}");
        assert_eq!(
            out.matches("alignment").count(),
            3,
            "um alignment por xf: {out}"
        );
        let again = Styles::parse(out.as_bytes(), DEFAULT_THEME.to_vec()).unwrap();
        let v = again.cell_style(s1);
        assert_eq!(
            (v.num_fmt.as_deref(), v.horizontal),
            (Some("0.000"), Some(HAlign::Left))
        );
    }

    #[test]
    fn malformed_styles_fail_to_parse() {
        assert!(
            Styles::parse(b"<styleSheet><fonts></fills></styleSheet>", default_theme()).is_err()
        );
    }
}
