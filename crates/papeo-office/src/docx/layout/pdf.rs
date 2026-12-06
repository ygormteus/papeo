//! Gravação do PDF (spec 50 R18): páginas com o desenho do motor, fontes
//! em subconjunto como Type0 `Identity-H` com `/ToUnicode` (texto
//! selecionável e pesquisável), imagens e links. Sem data nem identificador
//! aleatório: o mesmo documento com as mesmas fontes dá os mesmos bytes.

use super::font::{Face, Pick};
use super::image::{decode, Img};
use super::page::Page;
use super::{Glyph, Op, Rgb};
use crate::docx::Document;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use skrifa::instance::{LocationRef, Size};
use skrifa::{GlyphId, MetadataProvider};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::Arc;
use subsetter::GlyphRemapper;

/// Pixels de todas as imagens de uma exportação (400 megapixels).
const MAX_TOTAL_PIXELS: u64 = 400_000_000;

/// Inclinação do itálico simulado (cerca de 12 graus).
const FAKE_ITALIC: f32 = 0.21;

/// Uma fonte usada: glifos e o texto de cada glifo novo.
struct FontUse {
    face: Arc<Face>,
    remapper: GlyphRemapper,
    text: BTreeMap<u16, String>,
    /// Largura padrão de cada glifo original (milésimos do corpo).
    widths: HashMap<u16, i64>,
}

impl FontUse {
    fn width(&mut self, gid: u16) -> i64 {
        if let Some(w) = self.widths.get(&gid) {
            return *w;
        }
        let w = self.face.skrifa().map_or(0, |f| {
            let m = f.glyph_metrics(Size::unscaled(), LocationRef::default());
            let adv = m.advance_width(GlyphId::new(u32::from(gid))).unwrap_or(0.0);
            (adv * 1000.0 / self.face.upem).round() as i64
        });
        self.widths.insert(gid, w);
        w
    }
}

/// Página montada: objeto, conteúdo, fontes, anotações e imagens usadas.
type PageContent = (usize, Vec<u8>, Vec<usize>, Vec<String>, Vec<usize>);

struct Writer {
    out: Vec<u8>,
    offsets: Vec<usize>,
}

impl Writer {
    fn reserve(&mut self) -> usize {
        self.offsets.push(0);
        self.offsets.len()
    }

    fn obj(&mut self, id: usize, body: &[u8]) {
        self.offsets[id - 1] = self.out.len();
        let _ = writeln!(self.out, "{id} 0 obj");
        self.out.extend_from_slice(body);
        self.out.extend_from_slice(b"\nendobj\n");
    }

    fn stream(&mut self, id: usize, dict: &str, data: &[u8], compress: bool) {
        let (data, filter) = if compress {
            (deflate(data), " /Filter /FlateDecode")
        } else {
            (data.to_vec(), "")
        };
        let mut body = format!("<<{dict}{filter} /Length {}>>\nstream\n", data.len()).into_bytes();
        body.extend_from_slice(&data);
        body.extend_from_slice(b"\nendstream");
        self.obj(id, &body);
    }
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut e = ZlibEncoder::new(Vec::new(), Compression::default());
    let _ = e.write_all(data);
    e.finish().unwrap_or_default()
}

fn num(v: f32) -> String {
    let v = if v.is_finite() { v } else { 0.0 };
    let s = format!("{:.3}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() {
        "0".into()
    } else {
        s.into()
    }
}

fn color(c: Rgb) -> String {
    format!(
        "{} {} {}",
        num(f32::from(c.0) / 255.0),
        num(f32::from(c.1) / 255.0),
        num(f32::from(c.2) / 255.0)
    )
}

/// Texto do PDF em UTF-16BE (para títulos com acentos).
fn text_string(s: &str) -> String {
    let mut out = String::from("<FEFF");
    for u in s.encode_utf16() {
        let _ = write!(out, "{u:04X}");
    }
    out.push('>');
    out
}

/// Endereço como string literal ASCII (o resto em `%XX`).
fn uri_string(s: &str) -> String {
    let mut out = String::from("(");
    for b in s.bytes() {
        match b {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(b as char);
            }
            0x21..=0x7E => out.push(b as char),
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out.push(')');
    out
}

/// A fonte (pelo nome) não foi em subconjunto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SubsetFailed(pub(crate) String);

/// Grava as páginas.
pub(crate) fn write(
    doc: &Document,
    pages: &[Page],
    title: &str,
    lang: &str,
) -> Result<Vec<u8>, SubsetFailed> {
    let mut w = Writer {
        out: b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec(),
        offsets: Vec::new(),
    };
    let catalog = w.reserve();
    let pages_id = w.reserve();
    let info = w.reserve();

    // Fontes e imagens na ordem do primeiro uso (estável entre execuções).
    let mut fonts: Vec<FontUse> = Vec::new();
    let mut font_ix: HashMap<usize, usize> = HashMap::new();
    let mut images: Vec<(String, Option<usize>)> = Vec::new();
    let mut image_ix: HashMap<String, usize> = HashMap::new();

    // Páginas reservadas antes, para os links internos apontarem para
    // páginas adiante; destino de cada marcador (o primeiro vale).
    let page_ids: Vec<usize> = pages.iter().map(|_| w.reserve()).collect();
    let mut dests: HashMap<&str, (usize, f32, f32)> = HashMap::new();
    for (page, &id) in pages.iter().zip(&page_ids) {
        for op in &page.ops {
            if let Op::Dest { x, y, name } = op {
                dests.entry(name.as_str()).or_insert((id, *x, page.h - y));
            }
        }
    }
    let mut contents: Vec<PageContent> = Vec::new();
    for (page, &id) in pages.iter().zip(&page_ids) {
        let mut c = String::new();
        let mut used_fonts: Vec<usize> = Vec::new();
        let mut used_images: Vec<usize> = Vec::new();
        let mut annots: Vec<String> = Vec::new();
        let y = |v: f32| page.h - v;
        for op in &page.ops {
            match op {
                Op::Rect {
                    x,
                    y: top,
                    w: rw,
                    h,
                    color: col,
                } => {
                    let _ = writeln!(
                        c,
                        "{} rg {} {} {} {} re f",
                        color(*col),
                        num(*x),
                        num(y(top + h)),
                        num(*rw),
                        num(*h)
                    );
                }
                Op::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    w: lw,
                    color: col,
                } => {
                    let _ = writeln!(
                        c,
                        "{} RG {} w {} {} m {} {} l S",
                        color(*col),
                        num(*lw),
                        num(*x1),
                        num(y(*y1)),
                        num(*x2),
                        num(y(*y2))
                    );
                }
                Op::Image {
                    x,
                    y: top,
                    w: iw,
                    h,
                    part,
                } => {
                    let ix = *image_ix.entry(part.clone()).or_insert_with(|| {
                        images.push((part.clone(), None));
                        images.len() - 1
                    });
                    if !used_images.contains(&ix) {
                        used_images.push(ix);
                    }
                    let _ = writeln!(
                        c,
                        "q {} 0 0 {} {} {} cm /Im{ix} Do Q",
                        num(*iw),
                        num(*h),
                        num(*x),
                        num(y(top + h))
                    );
                }
                Op::Link {
                    x,
                    y: top,
                    w: lw,
                    h,
                    url,
                } => {
                    let action = match url.strip_prefix('#') {
                        // Marcador sem destino (fora do corpo): sem link.
                        Some(name) => match dests.get(name) {
                            Some((pid, dx, dy)) => {
                                format!("/Dest [{pid} 0 R /XYZ {} {} null]", num(*dx), num(*dy))
                            }
                            None => continue,
                        },
                        None => format!("/A <</S /URI /URI {}>>", uri_string(url)),
                    };
                    annots.push(format!(
                        "<</Type /Annot /Subtype /Link /Rect [{} {} {} {}] /Border [0 0 0] {action}>>",
                        num(*x),
                        num(y(top + h)),
                        num(x + lw),
                        num(y(*top)),
                    ));
                }
                Op::Dest { .. } => {}
                Op::Text {
                    x,
                    y: base,
                    pick,
                    size,
                    color: col,
                    glyphs,
                } => {
                    let ix = *font_ix.entry(pick.face.key).or_insert_with(|| {
                        fonts.push(FontUse {
                            face: pick.face.clone(),
                            remapper: GlyphRemapper::new(),
                            text: BTreeMap::new(),
                            widths: HashMap::new(),
                        });
                        fonts.len() - 1
                    });
                    if !used_fonts.contains(&ix) {
                        used_fonts.push(ix);
                    }
                    text_op(
                        &mut c,
                        &mut fonts[ix],
                        ix,
                        pick,
                        *x,
                        y(*base),
                        *size,
                        *col,
                        glyphs,
                    );
                }
            }
        }
        contents.push((id, c.into_bytes(), used_fonts, annots, used_images));
    }

    // Objetos das fontes.
    let mut font_ids = Vec::with_capacity(fonts.len());
    for f in &fonts {
        font_ids.push(font_objects(&mut w, f)?);
    }
    // Objetos das imagens (as que não decodificam viram quadro cinza).
    // Teto de pixels da exportação inteira: passou, a imagem vira quadro.
    let mut budget = MAX_TOTAL_PIXELS;
    for (part, slot) in images.iter_mut() {
        *slot = doc
            .image(part)
            .ok()
            .and_then(|b| decode(&b, &mut budget))
            .map(|img| image_object(&mut w, &img));
    }

    // Páginas.
    for (n, page) in pages.iter().enumerate() {
        let (id, content, used_fonts, annots, used_images) = &contents[n];
        let mut data = content.clone();
        // Imagem que não abriu: quadro no lugar.
        if used_images.iter().any(|&i| images[i].1.is_none()) {
            data = replace_missing(&data, &images);
        }
        let cid = w.reserve();
        w.stream(cid, "", &data, true);
        let mut res = String::from("/Resources <<");
        if !used_fonts.is_empty() {
            res.push_str(" /Font <<");
            for &i in used_fonts {
                let _ = write!(res, " /F{i} {} 0 R", font_ids[i]);
            }
            res.push_str(" >>");
        }
        let imgs: Vec<_> = used_images
            .iter()
            .filter_map(|&i| images[i].1.map(|o| (i, o)))
            .collect();
        if !imgs.is_empty() {
            res.push_str(" /XObject <<");
            for (i, o) in imgs {
                let _ = write!(res, " /Im{i} {o} 0 R");
            }
            res.push_str(" >>");
        }
        res.push_str(" >>");
        let mut annot_refs = String::new();
        for a in annots {
            let aid = w.reserve();
            w.obj(aid, a.as_bytes());
            let _ = write!(annot_refs, " {aid} 0 R");
        }
        let annots = if annot_refs.is_empty() {
            String::new()
        } else {
            format!(" /Annots [{annot_refs} ]")
        };
        let body = format!(
            "<</Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {} {}] {res} /Contents {cid} 0 R{annots}>>",
            num(page.w),
            num(page.h)
        );
        w.obj(*id, body.as_bytes());
    }

    let kids: Vec<String> = page_ids.iter().map(|i| format!("{i} 0 R")).collect();
    w.obj(
        pages_id,
        format!(
            "<</Type /Pages /Kids [{}] /Count {}>>",
            kids.join(" "),
            page_ids.len()
        )
        .as_bytes(),
    );
    let lang: String = lang
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(35)
        .collect();
    let lang = if lang.is_empty() {
        String::new()
    } else {
        format!(" /Lang ({lang})")
    };
    w.obj(
        catalog,
        format!(
            "<</Type /Catalog /Pages {pages_id} 0 R{lang} /ViewerPreferences <</DisplayDocTitle true>>>>"
        )
        .as_bytes(),
    );
    w.obj(
        info,
        format!("<</Title {} /Producer (Papeo)>>", text_string(title)).as_bytes(),
    );

    let xref = w.out.len();
    let _ = write!(
        w.out,
        "xref\n0 {}\n0000000000 65535 f \n",
        w.offsets.len() + 1
    );
    for o in &w.offsets {
        let _ = writeln!(w.out, "{o:010} 00000 n ");
    }
    let _ = write!(
        w.out,
        "trailer\n<</Size {} /Root {catalog} 0 R /Info {info} 0 R>>\nstartxref\n{xref}\n%%EOF\n",
        w.offsets.len() + 1
    );
    Ok(w.out)
}

/// Troca o desenho das imagens que não abriram por um quadro cinza.
fn replace_missing(content: &[u8], images: &[(String, Option<usize>)]) -> Vec<u8> {
    let text = String::from_utf8_lossy(content);
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let missing = images
            .iter()
            .enumerate()
            .find(|(i, (_, o))| o.is_none() && line.ends_with(&format!("/Im{i} Do Q")));
        if missing.is_some() {
            // `q w 0 0 h x y cm /ImN Do Q` → quadro com borda.
            let parts: Vec<&str> = line.split_whitespace().collect();
            if let [_, w, _, _, h, x, y, ..] = parts.as_slice() {
                let _ = writeln!(
                    out,
                    "q 0.92 0.92 0.92 rg 0.6 0.6 0.6 RG 0.5 w {x} {y} {w} {h} re B Q"
                );
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out.into_bytes()
}

/// Mostra os glifos: `TJ` com o ajuste entre a largura da fonte e a
/// posição da modelagem; deslocamento vertical por `Ts`.
#[allow(clippy::too_many_arguments)]
fn text_op(
    c: &mut String,
    f: &mut FontUse,
    ix: usize,
    pick: &Pick,
    x: f32,
    y: f32,
    size: f32,
    col: Rgb,
    glyphs: &[Glyph],
) {
    if glyphs.is_empty() || size <= 0.0 {
        return;
    }
    let _ = write!(c, "BT /F{ix} {} Tf {} rg", num(size), color(col));
    if pick.fake_bold {
        let _ = write!(c, " 2 Tr {} w {} RG", num(size * 0.03), color(col));
    }
    let skew = if pick.fake_italic { FAKE_ITALIC } else { 0.0 };
    let _ = write!(c, " 1 0 {} 1 {} {} Tm", num(skew), num(x), num(y));
    let k = 1000.0 / size;
    let mut rise = 0.0f32;
    let mut arr = String::new();
    let mut pending = 0.0f32; // ajuste acumulado antes do próximo glifo
    let flush = |c: &mut String, arr: &mut String| {
        if !arr.is_empty() {
            let _ = write!(c, " [{arr}] TJ");
            arr.clear();
        }
    };
    for g in glyphs {
        if (g.dy - rise).abs() > 0.001 {
            flush(c, &mut arr);
            if pending.abs() > 0.001 {
                let _ = write!(c, " [{}] TJ", num(pending));
                pending = 0.0;
            }
            rise = g.dy;
            let _ = write!(c, " {} Ts", num(rise));
        }
        let new = f.remapper.remap(g.id);
        if !g.text.is_empty() {
            // O texto mais curto visto para o glifo (o "e" de um "é"
            // decomposto não faz todo "e" copiar como "é").
            let shorter = f
                .text
                .get(&new)
                .is_none_or(|old| g.text.chars().count() < old.chars().count());
            if shorter {
                f.text.insert(new, g.text.clone());
            }
        }
        let dw = f.width(g.id) as f32;
        // Deslocamento horizontal do glifo: antes dele e desfeito depois.
        pending -= g.dx * k;
        if pending.abs() > 0.001 {
            let _ = write!(arr, "{}", num(pending));
        }
        let _ = write!(arr, "<{new:04X}>");
        pending = dw - g.adv * k + g.dx * k;
    }
    flush(c, &mut arr);
    if rise != 0.0 {
        c.push_str(" 0 Ts");
    }
    if pick.fake_bold {
        c.push_str(" 0 Tr");
    }
    c.push_str(" ET\n");
}

fn font_objects(w: &mut Writer, f: &FontUse) -> Result<usize, SubsetFailed> {
    let face = &f.face;
    let data = subsetter::subset(face.bytes(), face.index, &f.remapper)
        .map_err(|_| SubsetFailed(face.name.clone()))?;
    let cff = data.starts_with(b"OTTO");
    let file = w.reserve();
    w.stream(
        file,
        &if cff {
            " /Subtype /OpenType".to_string()
        } else {
            format!(" /Length1 {}", data.len())
        },
        &data,
        true,
    );
    let tag = subset_tag(&f.text, &face.name);
    let base = format!("{tag}+{}", face.name);
    let flags = 32 + if face.italic { 64 } else { 0 };
    let descriptor = w.reserve();
    let b = face.bbox;
    w.obj(
        descriptor,
        format!(
            "<</Type /FontDescriptor /FontName /{base} /Flags {flags} /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /StemV {} /{} {file} 0 R>>",
            b[0], b[1], b[2], b[3],
            num(face.italic_angle),
            (face.ascent * 1000.0).round() as i64,
            -(face.descent * 1000.0).round() as i64,
            (face.cap_height * 1000.0).round() as i64,
            if face.weight >= 600 { 140 } else { 80 },
            if cff { "FontFile3" } else { "FontFile2" },
        )
        .as_bytes(),
    );
    // Larguras do subconjunto (glifo novo → largura do original).
    let mut widths = String::new();
    let mut by_new: BTreeMap<u16, i64> = BTreeMap::new();
    for old in f.remapper.remapped_gids() {
        if let Some(new) = f.remapper.get(old) {
            by_new.insert(new, f.widths.get(&old).copied().unwrap_or(0));
        }
    }
    for (new, wd) in &by_new {
        let _ = write!(widths, " {new} [{wd}]");
    }
    let cid = w.reserve();
    w.obj(
        cid,
        format!(
            "<</Type /Font /Subtype /{} /BaseFont /{base} /CIDSystemInfo <</Registry (Adobe) /Ordering (Identity) /Supplement 0>> /FontDescriptor {descriptor} 0 R /W [{widths} ]{}>>",
            if cff { "CIDFontType0" } else { "CIDFontType2" },
            if cff { "" } else { " /CIDToGIDMap /Identity" },
        )
        .as_bytes(),
    );
    let cmap = w.reserve();
    w.stream(cmap, "", to_unicode(&f.text).as_bytes(), true);
    let id = w.reserve();
    w.obj(
        id,
        format!(
            "<</Type /Font /Subtype /Type0 /BaseFont /{base} /Encoding /Identity-H /DescendantFonts [{cid} 0 R] /ToUnicode {cmap} 0 R>>"
        )
        .as_bytes(),
    );
    Ok(id)
}

fn image_object(w: &mut Writer, img: &Img) -> usize {
    match img {
        Img::Jpeg {
            w: iw,
            h,
            comps,
            adobe,
            data,
        } => {
            let (cs, decode) = match comps {
                1 => ("/DeviceGray", ""),
                4 => (
                    "/DeviceCMYK",
                    if *adobe {
                        " /Decode [1 0 1 0 1 0 1 0]"
                    } else {
                        ""
                    },
                ),
                _ => ("/DeviceRGB", ""),
            };
            let id = w.reserve();
            w.stream(
                id,
                &format!(
                    " /Type /XObject /Subtype /Image /Width {iw} /Height {h} /ColorSpace {cs} /BitsPerComponent 8{decode} /Filter /DCTDecode"
                ),
                data,
                false,
            );
            id
        }
        Img::Raw {
            w: iw,
            h,
            gray,
            data,
            alpha,
        } => {
            let smask = alpha.as_ref().map(|a| {
                let id = w.reserve();
                w.stream(
                    id,
                    &format!(" /Type /XObject /Subtype /Image /Width {iw} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 8"),
                    a,
                    true,
                );
                format!(" /SMask {id} 0 R")
            });
            let id = w.reserve();
            w.stream(
                id,
                &format!(
                    " /Type /XObject /Subtype /Image /Width {iw} /Height {h} /ColorSpace {} /BitsPerComponent 8{}",
                    if *gray { "/DeviceGray" } else { "/DeviceRGB" },
                    smask.unwrap_or_default()
                ),
                data,
                true,
            );
            id
        }
    }
}

/// Etiqueta de seis letras do subconjunto (PDF 32000-1, 9.6.4), estável
/// para os mesmos glifos.
fn subset_tag(text: &BTreeMap<u16, String>, name: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: u8| {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    for b in name.bytes() {
        eat(b);
    }
    for (g, t) in text {
        for b in g.to_be_bytes().into_iter().chain(t.bytes()) {
            eat(b);
        }
    }
    (0..6)
        .map(|i| (b'A' + ((h >> (i * 5)) % 26) as u8) as char)
        .collect()
}

/// `/ToUnicode` de glifo para o texto do aglomerado.
fn to_unicode(text: &BTreeMap<u16, String>) -> String {
    let mut s = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let entries: Vec<_> = text.iter().filter(|(_, t)| !t.is_empty()).collect();
    for chunk in entries.chunks(100) {
        let _ = writeln!(s, "{} beginbfchar", chunk.len());
        for (g, t) in chunk {
            // Até 16 caracteres inteiros (par substituto nunca pela metade).
            let hex: String = t
                .chars()
                .take(16)
                .collect::<String>()
                .encode_utf16()
                .map(|u| format!("{u:04X}"))
                .collect();
            let _ = writeln!(s, "<{g:04X}> <{hex}>");
        }
        s.push_str("endbfchar\n");
    }
    s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    s
}
