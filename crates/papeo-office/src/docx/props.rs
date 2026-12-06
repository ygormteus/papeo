//! Propriedades de caractere (`w:rPr`) e de parágrafo (`w:pPr`) como estão no
//! XML, em camadas que se sobrepõem: padrões do documento, estilos e
//! formatação direta. Cada campo `None` é "não diz nada".

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use super::model::{Align, Border, Borders, LineRule, ParaFmt, RunFmt, VertAlign};
use super::Theme;
use crate::error::{corrupt, Error};
use crate::xml::attr;

pub(crate) type Rd<'a> = Reader<&'a [u8]>;

/// Pula o resto de um elemento já aberto (`Event::Start`).
pub(crate) fn skip(rd: &mut Rd) -> Result<(), Error> {
    let mut depth = 1u32;
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Start(_) => depth += 1,
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    return Ok(());
                }
            }
            Event::Eof => return Err(corrupt("unexpected end of XML")),
            _ => {}
        }
    }
}

/// Lê os filhos de um elemento aberto, chamando `f` para cada filho com se
/// ele veio aberto (`true`, então `f` deve consumi-lo) ou vazio.
pub(crate) fn children<'a>(
    rd: &mut Rd<'a>,
    mut f: impl FnMut(&mut Rd<'a>, &BytesStart, bool) -> Result<(), Error>,
) -> Result<(), Error> {
    loop {
        match rd.read_event().map_err(corrupt)? {
            Event::Start(e) => f(rd, &e.into_owned(), true)?,
            Event::Empty(e) => f(rd, &e.into_owned(), false)?,
            Event::End(_) => return Ok(()),
            Event::Eof => return Err(corrupt("unexpected end of XML")),
            _ => {}
        }
    }
}

pub(crate) fn local(e: &BytesStart) -> String {
    e.local_name().as_ref().to_string()
}

/// Liga/desliga do OOXML: sem `val` é ligado.
pub(crate) fn on_off(e: &BytesStart) -> bool {
    !matches!(
        attr(e, "val").as_deref(),
        Some("0" | "false" | "off" | "False")
    )
}

pub(crate) fn num<T: std::str::FromStr>(e: &BytesStart, name: &str) -> Option<T> {
    attr(e, name).and_then(|v| v.trim().parse().ok())
}

/// Medida em twips; aceita `"12pt"`, `"1in"`, `"2cm"` (OOXML estrito).
pub(crate) fn twips(e: &BytesStart, name: &str) -> Option<i32> {
    let v = attr(e, name)?;
    let v = v.trim();
    if let Ok(n) = v.parse::<f64>() {
        return Some(n as i32);
    }
    let units = [
        ("pt", 20.0),
        ("in", 1440.0),
        ("cm", 1440.0 / 2.54),
        ("mm", 144.0 / 2.54),
        ("pc", 240.0),
        ("pi", 240.0),
    ];
    let (n, k) = units
        .iter()
        .find_map(|&(u, k)| v.strip_suffix(u).map(|n| (n, k)))?;
    let n: f64 = n.parse().ok()?;
    Some((n * k).round() as i32)
}

fn hex(v: Option<String>) -> Option<Option<String>> {
    let v = v?;
    if v.eq_ignore_ascii_case("auto") {
        return Some(None);
    }
    let ok = v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit());
    ok.then(|| Some(v.to_ascii_uppercase()))
}

/// Sombreamento (`w:shd`): o preenchimento, ou a cor no padrão sólido.
pub(crate) fn shading(e: &BytesStart) -> Option<Option<String>> {
    if attr(e, "val").as_deref() == Some("solid") {
        if let Some(c) = hex(attr(e, "color")) {
            return Some(c.or(Some("000000".into())));
        }
    }
    if attr(e, "val").as_deref() == Some("nil") {
        return Some(None);
    }
    hex(attr(e, "fill")).or(Some(None))
}

fn highlight(name: &str) -> Option<&'static str> {
    Some(match name {
        "yellow" => "FFFF00",
        "green" => "00FF00",
        "cyan" => "00FFFF",
        "magenta" => "FF00FF",
        "blue" => "0000FF",
        "red" => "FF0000",
        "darkBlue" => "000080",
        "darkCyan" => "008080",
        "darkGreen" => "008000",
        "darkMagenta" => "800080",
        "darkRed" => "800000",
        "darkYellow" => "808000",
        "darkGray" => "808080",
        "lightGray" => "C0C0C0",
        "black" => "000000",
        "white" => "FFFFFF",
        _ => return None,
    })
}

/// Propriedades de caractere em camada.
#[derive(Debug, Clone, Default)]
pub(crate) struct RPr {
    pub style: Option<String>,
    pub font: Option<String>,
    /// `minorHAnsi`, `majorAscii`… (tema), quando não há nome direto.
    pub font_theme: Option<String>,
    pub size: Option<u32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    /// `Some(None)`: sem sublinhado.
    pub underline: Option<Option<String>>,
    pub strike: Option<bool>,
    pub dstrike: Option<bool>,
    pub color: Option<Option<String>>,
    pub highlight: Option<Option<String>>,
    pub shading: Option<Option<String>>,
    pub vert: Option<VertAlign>,
    pub caps: Option<bool>,
    pub small_caps: Option<bool>,
    pub hidden: Option<bool>,
    pub lang: Option<String>,
    /// Troca de formatação controlada (`w:rPrChange`).
    pub changed: bool,
    /// Marca de parágrafo inserida/excluída (só no `rPr` do `pPr`).
    pub mark_rev: Option<super::model::RevKind>,
}

macro_rules! over {
    ($self:ident, $o:ident, $($f:ident),*) => {
        $(if $o.$f.is_some() { $self.$f = $o.$f.clone(); })*
    };
}

impl RPr {
    pub fn merge(&mut self, o: &RPr) {
        over!(
            self, o, style, size, bold, italic, underline, strike, dstrike, color, highlight,
            shading, vert, caps, small_caps, hidden, lang
        );
        // Nome direto e tema andam juntos: o que vier por cima vence.
        if o.font.is_some() || o.font_theme.is_some() {
            self.font = o.font.clone();
            self.font_theme = o.font_theme.clone();
        }
    }

    pub fn resolve(&self, theme: &Theme) -> RunFmt {
        let font = match (&self.font_theme, &self.font) {
            (Some(t), _) if t.starts_with("major") => theme.major.clone().or(self.font.clone()),
            (Some(t), _) if t.starts_with("minor") => theme.minor.clone().or(self.font.clone()),
            (_, f) => f.clone(),
        };
        RunFmt {
            font,
            size: self.size,
            bold: self.bold.unwrap_or(false),
            italic: self.italic.unwrap_or(false),
            underline: self.underline.clone().flatten(),
            strike: self.strike.unwrap_or(false),
            double_strike: self.dstrike.unwrap_or(false),
            color: self.color.clone().flatten(),
            highlight: self
                .highlight
                .clone()
                .flatten()
                .or(self.shading.clone().flatten()),
            vert: self.vert.unwrap_or_default(),
            caps: self.caps.unwrap_or(false),
            small_caps: self.small_caps.unwrap_or(false),
            hidden: self.hidden.unwrap_or(false),
            lang: self.lang.clone(),
            style: self.style.clone(),
        }
    }

    /// Lê um `w:rPr` aberto (ou nada, se veio vazio).
    pub fn parse(rd: &mut Rd, open: bool) -> Result<RPr, Error> {
        let mut p = RPr::default();
        if !open {
            return Ok(p);
        }
        children(rd, |rd, e, open| {
            let name = local(e);
            match name.as_str() {
                "rStyle" => p.style = attr(e, "val"),
                "rFonts" => {
                    p.font = attr(e, "ascii").or_else(|| attr(e, "hAnsi"));
                    p.font_theme = if p.font.is_none() {
                        attr(e, "asciiTheme").or_else(|| attr(e, "hAnsiTheme"))
                    } else {
                        None
                    };
                    if p.font.is_none() && p.font_theme.is_none() {
                        // Só fontes de outras escritas: não muda a latina.
                        p.font = None;
                    }
                }
                "sz" => p.size = num(e, "val"),
                "b" => p.bold = Some(on_off(e)),
                "i" => p.italic = Some(on_off(e)),
                "u" => {
                    p.underline = Some(match attr(e, "val").as_deref() {
                        Some("none") => None,
                        Some(v) => Some(v.to_string()),
                        None => Some("single".into()),
                    })
                }
                "strike" => p.strike = Some(on_off(e)),
                "dstrike" => p.dstrike = Some(on_off(e)),
                "color" => p.color = hex(attr(e, "val")),
                "highlight" => {
                    p.highlight = Some(
                        attr(e, "val")
                            .as_deref()
                            .and_then(highlight)
                            .map(str::to_string),
                    )
                }
                "shd" => p.shading = shading(e),
                "vertAlign" => {
                    p.vert = Some(match attr(e, "val").as_deref() {
                        Some("superscript") => VertAlign::Super,
                        Some("subscript") => VertAlign::Sub,
                        _ => VertAlign::Baseline,
                    })
                }
                "caps" => p.caps = Some(on_off(e)),
                "smallCaps" => p.small_caps = Some(on_off(e)),
                "vanish" => p.hidden = Some(on_off(e)),
                "lang" => p.lang = attr(e, "val"),
                "rPrChange" => p.changed = true,
                "ins" | "moveTo" => p.mark_rev = Some(super::model::RevKind::Insert),
                "del" | "moveFrom" => p.mark_rev = Some(super::model::RevKind::Delete),
                _ => {}
            }
            if open {
                skip(rd)?;
            }
            Ok(())
        })?;
        Ok(p)
    }
}

/// Lista no parágrafo (`w:numPr`).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NumPr {
    pub num_id: Option<u32>,
    pub level: Option<u8>,
}

/// Propriedades de parágrafo em camada.
#[derive(Debug, Clone, Default)]
pub(crate) struct PPr {
    pub style: Option<String>,
    pub align: Option<Align>,
    pub ind_left: Option<i32>,
    pub ind_right: Option<i32>,
    pub ind_first: Option<i32>,
    pub before: Option<u32>,
    pub after: Option<u32>,
    pub line: Option<(u32, LineRule)>,
    pub keep_next: Option<bool>,
    pub keep_lines: Option<bool>,
    pub page_break_before: Option<bool>,
    pub widow: Option<bool>,
    pub outline: Option<Option<u8>>,
    pub shading: Option<Option<String>>,
    pub bidi: Option<bool>,
    pub num: Option<NumPr>,
    /// `rPr` da marca de parágrafo (só na formatação direta).
    pub mark: RPr,
    pub changed: bool,
}

impl PPr {
    pub fn merge(&mut self, o: &PPr) {
        over!(
            self,
            o,
            style,
            align,
            ind_left,
            ind_right,
            ind_first,
            before,
            after,
            line,
            keep_next,
            keep_lines,
            page_break_before,
            widow,
            outline,
            shading,
            bidi
        );
        if let Some(n) = o.num {
            let mut cur = self.num.unwrap_or_default();
            if n.num_id.is_some() {
                cur.num_id = n.num_id;
            }
            if n.level.is_some() {
                cur.level = n.level;
            }
            self.num = Some(cur);
        }
    }

    pub fn resolve(&self) -> ParaFmt {
        ParaFmt {
            align: self.align.unwrap_or_default(),
            ind_left: self.ind_left.unwrap_or(0),
            ind_right: self.ind_right.unwrap_or(0),
            ind_first: self.ind_first.unwrap_or(0),
            space_before: self.before.unwrap_or(0),
            space_after: self.after.unwrap_or(0),
            line: self.line,
            keep_next: self.keep_next.unwrap_or(false),
            keep_lines: self.keep_lines.unwrap_or(false),
            page_break_before: self.page_break_before.unwrap_or(false),
            widow_control: self.widow.unwrap_or(true),
            outline: self.outline.flatten(),
            shading: self.shading.clone().flatten(),
            bidi: self.bidi.unwrap_or(false),
        }
    }

    /// Lê um `w:pPr` aberto. `sect` recebe o `w:sectPr` de dentro, se houver.
    pub fn parse(
        rd: &mut Rd,
        open: bool,
        mut sect: Option<&mut Option<SectRaw>>,
    ) -> Result<PPr, Error> {
        let mut p = PPr::default();
        if !open {
            return Ok(p);
        }
        children(rd, |rd, e, open| {
            let name = local(e);
            match name.as_str() {
                "rPr" => {
                    p.mark = RPr::parse(rd, open)?;
                    return Ok(());
                }
                "sectPr" => {
                    let s = SectRaw::parse(rd, e, open)?;
                    if let Some(out) = sect.as_deref_mut() {
                        *out = Some(s);
                    }
                    return Ok(());
                }
                "numPr" => {
                    let mut n = NumPr::default();
                    if open {
                        children(rd, |rd, c, open| {
                            match local(c).as_str() {
                                "numId" => n.num_id = num(c, "val"),
                                "ilvl" => n.level = num(c, "val"),
                                _ => {}
                            }
                            if open {
                                skip(rd)?;
                            }
                            Ok(())
                        })?;
                    }
                    p.num = Some(n);
                    return Ok(());
                }
                "pStyle" => p.style = attr(e, "val"),
                "jc" => {
                    p.align = Some(match attr(e, "val").as_deref() {
                        Some("center") => Align::Center,
                        Some("right" | "end") => Align::Right,
                        Some(
                            "both" | "distribute" | "lowKashida" | "mediumKashida" | "highKashida"
                            | "thaiDistribute",
                        ) => Align::Justify,
                        _ => Align::Left,
                    })
                }
                "ind" => {
                    if let Some(v) = twips(e, "left").or_else(|| twips(e, "start")) {
                        p.ind_left = Some(v);
                    }
                    if let Some(v) = twips(e, "right").or_else(|| twips(e, "end")) {
                        p.ind_right = Some(v);
                    }
                    if let Some(v) = twips(e, "hanging") {
                        p.ind_first = Some(v.saturating_neg());
                    } else if let Some(v) = twips(e, "firstLine") {
                        p.ind_first = Some(v);
                    }
                }
                "spacing" => {
                    if let Some(v) = twips(e, "before") {
                        p.before = Some(v.max(0) as u32);
                    }
                    if let Some(v) = twips(e, "after") {
                        p.after = Some(v.max(0) as u32);
                    }
                    if let Some(v) = twips(e, "line") {
                        let rule = match attr(e, "lineRule").as_deref() {
                            Some("exact") => LineRule::Exact,
                            Some("atLeast") => LineRule::AtLeast,
                            _ => LineRule::Auto,
                        };
                        p.line = Some((v.max(0) as u32, rule));
                    }
                }
                "keepNext" => p.keep_next = Some(on_off(e)),
                "keepLines" => p.keep_lines = Some(on_off(e)),
                "pageBreakBefore" => p.page_break_before = Some(on_off(e)),
                "widowControl" => p.widow = Some(on_off(e)),
                "outlineLvl" => p.outline = Some(num::<u8>(e, "val").filter(|&v| v < 9)),
                "shd" => p.shading = shading(e),
                "bidi" => p.bidi = Some(on_off(e)),
                "pPrChange" => p.changed = true,
                _ => {}
            }
            if open {
                skip(rd)?;
            }
            Ok(())
        })?;
        Ok(p)
    }
}

/// Uma borda (`w:top`, `w:insideH`…). `None`: sem borda.
pub(crate) fn border(e: &BytesStart) -> Option<Border> {
    let style = attr(e, "val")?;
    if matches!(style.as_str(), "none" | "nil") {
        return None;
    }
    Some(Border {
        style,
        size: num(e, "sz").unwrap_or(4),
        color: hex(attr(e, "color")).flatten(),
    })
}

/// Lê `w:tblBorders`/`w:tcBorders` aberto, sobre `b`.
pub(crate) fn borders(rd: &mut Rd, open: bool, b: &mut Borders) -> Result<(), Error> {
    if !open {
        return Ok(());
    }
    children(rd, |rd, e, open| {
        let v = border(e);
        match local(e).as_str() {
            "top" => b.top = v,
            "left" | "start" => b.left = v,
            "bottom" => b.bottom = v,
            "right" | "end" => b.right = v,
            "insideH" => b.inside_h = v,
            "insideV" => b.inside_v = v,
            _ => {}
        }
        if open {
            skip(rd)?;
        }
        Ok(())
    })
}

/// `w:sectPr` como está (relações de cabeçalho ainda por id).
#[derive(Debug, Clone, Default)]
pub(crate) struct SectRaw {
    pub size: Option<(u32, u32, bool)>,
    pub margins: Option<[i32; 7]>,
    pub columns: Option<u32>,
    pub start: Option<super::model::SectionStart>,
    pub title_page: bool,
    /// (tipo, `r:id`) de cada `headerReference`/`footerReference`.
    pub headers: Vec<(String, String)>,
    pub footers: Vec<(String, String)>,
}

impl SectRaw {
    pub fn parse(rd: &mut Rd, _e: &BytesStart, open: bool) -> Result<SectRaw, Error> {
        use super::model::SectionStart;
        let mut s = SectRaw::default();
        if !open {
            return Ok(s);
        }
        children(rd, |rd, e, open| {
            match local(e).as_str() {
                "pgSz" => {
                    let w = twips(e, "w").unwrap_or(12_240).max(1) as u32;
                    let h = twips(e, "h").unwrap_or(15_840).max(1) as u32;
                    s.size = Some((w, h, attr(e, "orient").as_deref() == Some("landscape")));
                }
                "pgMar" => {
                    let g = |n| twips(e, n).unwrap_or(0);
                    s.margins = Some([
                        g("top"),
                        g("right"),
                        g("bottom"),
                        g("left"),
                        g("header"),
                        g("footer"),
                        g("gutter"),
                    ]);
                }
                "cols" => s.columns = num(e, "num"),
                "type" => {
                    s.start = Some(match attr(e, "val").as_deref() {
                        Some("continuous") => SectionStart::Continuous,
                        Some("evenPage") => SectionStart::EvenPage,
                        Some("oddPage") => SectionStart::OddPage,
                        Some("nextColumn") => SectionStart::NextColumn,
                        _ => SectionStart::NextPage,
                    })
                }
                "titlePg" => s.title_page = on_off(e),
                "headerReference" => s.headers.push((
                    attr(e, "type").unwrap_or_else(|| "default".into()),
                    attr(e, "id").unwrap_or_default(),
                )),
                "footerReference" => s.footers.push((
                    attr(e, "type").unwrap_or_else(|| "default".into()),
                    attr(e, "id").unwrap_or_default(),
                )),
                _ => {}
            }
            if open {
                skip(rd)?;
            }
            Ok(())
        })?;
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rpr(xml: &str) -> RPr {
        let mut rd = Reader::from_reader(xml.as_bytes());
        loop {
            if let Event::Start(e) = rd.read_event().unwrap() {
                assert_eq!(e.local_name().as_ref(), "rPr");
                return RPr::parse(&mut rd, true).unwrap();
            }
        }
    }

    #[test]
    fn run_props_layer() {
        let base = rpr(
            r#"<w:rPr xmlns:w="w"><w:b/><w:sz w:val="22"/><w:rFonts w:asciiTheme="minorHAnsi"/></w:rPr>"#,
        );
        let over = rpr(
            r#"<w:rPr xmlns:w="w"><w:b w:val="0"/><w:color w:val="ff0000"/><w:highlight w:val="yellow"/><w:u/></w:rPr>"#,
        );
        let mut r = base.clone();
        r.merge(&over);
        let theme = Theme {
            major: Some("Aptos Display".into()),
            minor: Some("Aptos".into()),
        };
        let f = r.resolve(&theme);
        assert!(!f.bold);
        assert_eq!(f.size, Some(22));
        assert_eq!(f.font.as_deref(), Some("Aptos"));
        assert_eq!(f.color.as_deref(), Some("FF0000"));
        assert_eq!(f.highlight.as_deref(), Some("FFFF00"));
        assert_eq!(f.underline.as_deref(), Some("single"));
    }

    #[test]
    fn measures() {
        let e = BytesStart::from_content(r#"x a="720" b="12pt" c="2.54cm" d="x""#, 1);
        assert_eq!(twips(&e, "a"), Some(720));
        assert_eq!(twips(&e, "b"), Some(240));
        assert_eq!(twips(&e, "c"), Some(1440));
        assert_eq!(twips(&e, "d"), None);
    }
}
