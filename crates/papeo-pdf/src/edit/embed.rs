//! Fontes embutidas do Papeo (spec 37 R17, R20): Noto Sans para texto
//! adicionado fora do WinAnsi e Dancing Script para a assinatura digitada,
//! as duas OFL (`fonts/`). No PDF vão em subconjunto, como Type0 com
//! `Identity-H` (códigos de 2 bytes = glifo do subconjunto) e `/ToUnicode`
//! (texto extraível e buscável). Sem formatação complexa: um glifo por
//! caractere, pela tabela de caracteres da fonte.

use super::{add, EditError};
use lopdf::{dictionary, Dictionary, IncrementalDocument, Object, ObjectId, Stream};
use skrifa::instance::{LocationRef, Size};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use subsetter::GlyphRemapper;

static SANS: &[u8] = include_bytes!("../../fonts/NotoSans-Regular.ttf");
static SCRIPT: &[u8] = include_bytes!("../../fonts/DancingScript-Regular.ttf");

/// Noto Sans regular (OFL): a fonte de reserva do PDF de documentos de
/// texto (spec 50 R18), sem uma segunda cópia no binário.
pub fn sans_font() -> &'static [u8] {
    SANS
}

/// Qual fonte do Papeo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Face {
    Sans,
    Script,
}

impl Face {
    fn data(self) -> &'static [u8] {
        match self {
            Face::Sans => SANS,
            Face::Script => SCRIPT,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Face::Sans => "NotoSans-Regular",
            Face::Script => "DancingScript-Regular",
        }
    }

    fn font(self) -> FontRef<'static> {
        // Arquivos fixos do Papeo, conferidos pelos testes.
        FontRef::new(self.data()).expect("fonte embutida do Papeo")
    }

    /// Unidades por em, ascendente e descendente (frações do corpo).
    pub(crate) fn metrics(self) -> (f32, f32, f32) {
        let m = self
            .font()
            .metrics(Size::unscaled(), LocationRef::default());
        let upem = f32::from(m.units_per_em.max(1));
        (upem, m.ascent / upem, m.descent / upem)
    }

    /// Glifo de cada caractere; o primeiro que a fonte não tem é o erro.
    /// Tabulação vira espaço; quebras não são aceitas aqui.
    pub(crate) fn glyphs(self, text: &str) -> Result<Vec<(char, u16)>, char> {
        let font = self.font();
        let map = font.charmap();
        text.chars()
            .map(|c| {
                let c = if c == '\t' { ' ' } else { c };
                match map.map(c) {
                    Some(g) if g.to_u32() != 0 && g.to_u32() <= u32::from(u16::MAX) => {
                        Ok((c, g.to_u32() as u16))
                    }
                    _ => Err(c),
                }
            })
            .collect()
    }

    /// Largura do texto no corpo `size`, em pontos.
    pub(crate) fn width(self, glyphs: &[(char, u16)], size: f32) -> f32 {
        let font = self.font();
        let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
        let (upem, ..) = self.metrics();
        glyphs
            .iter()
            .map(|(_, g)| {
                metrics
                    .advance_width(GlyphId::new(u32::from(*g)))
                    .unwrap_or(0.0)
            })
            .sum::<f32>()
            * size
            / upem
    }

    /// O texto cabe na fonte (cada linha).
    pub(crate) fn covers(self, text: &str) -> Result<(), char> {
        text.split('\n')
            .try_for_each(|l| self.glyphs(l.trim_end_matches('\r')).map(|_| ()))
    }
}

/// Uma fonte embutida numa montagem: objeto reservado, glifos usados e o
/// caractere de cada um (para o `/ToUnicode`).
struct Used {
    id: ObjectId,
    remapper: GlyphRemapper,
    /// Glifo novo → caractere.
    chars: BTreeMap<u16, char>,
}

/// Fontes embutidas de uma montagem; os objetos são escritos no fim, com o
/// subconjunto dos glifos usados em todas as páginas.
#[derive(Default)]
pub(crate) struct Fonts {
    used: BTreeMap<Face, Used>,
}

impl Fonts {
    /// Objeto da fonte (reservado na primeira vez) e o texto em hexadecimal
    /// para `Tj`, com os glifos do subconjunto.
    pub(crate) fn encode(
        &mut self,
        inc: &mut IncrementalDocument,
        face: Face,
        glyphs: &[(char, u16)],
    ) -> Result<(ObjectId, String), EditError> {
        let used = match self.used.entry(face) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => e.insert(Used {
                id: add(inc, Object::Null)?,
                remapper: GlyphRemapper::new(),
                chars: BTreeMap::new(),
            }),
        };
        let mut hex = String::with_capacity(glyphs.len() * 4 + 2);
        hex.push('<');
        for &(c, g) in glyphs {
            let new = used.remapper.remap(g);
            used.chars.entry(new).or_insert(c);
            let _ = write!(hex, "{new:04X}");
        }
        hex.push('>');
        Ok((used.id, hex))
    }

    /// Escreve os objetos das fontes usadas.
    pub(crate) fn finish(self, inc: &mut IncrementalDocument) -> Result<(), EditError> {
        for (face, used) in self.used {
            let font = font_object(inc, face, &used)?;
            inc.new_document.set_object(used.id, font);
        }
        Ok(())
    }
}

fn font_object(
    inc: &mut IncrementalDocument,
    face: Face,
    used: &Used,
) -> Result<Dictionary, EditError> {
    let data = subsetter::subset(face.data(), 0, &used.remapper)
        .map_err(|_| EditError::Invalid("font subset"))?;
    let mut file = Stream::new(dictionary! { "Length1" => data.len() as i64 }, data);
    let _ = file.compress();
    let file = add(inc, file)?;
    let font = face.font();
    let m = font.metrics(Size::unscaled(), LocationRef::default());
    let upem = f32::from(m.units_per_em.max(1));
    let k = |v: f32| ((v * 1000.0 / upem).round()) as i64;
    let bbox = m.bounds.map_or([0, -300, 1000, 1000], |b| {
        [k(b.x_min), k(b.y_min), k(b.x_max), k(b.y_max)]
    });
    let tag = subset_tag(&used.chars);
    let base = format!("{tag}+{}", face.name());
    let descriptor = add(
        inc,
        dictionary! {
            "Type" => "FontDescriptor",
            "FontName" => Object::Name(base.clone().into_bytes()),
            // Não simbólica; a manuscrita também é "Script" (bit 4).
            "Flags" => if face == Face::Script { 32 + 8 } else { 32 },
            "FontBBox" => bbox.iter().map(|&v| Object::Integer(v)).collect::<Vec<_>>(),
            "ItalicAngle" => 0,
            "Ascent" => k(m.ascent),
            "Descent" => k(m.descent),
            "CapHeight" => k(m.cap_height.unwrap_or(m.ascent * 0.7)),
            "StemV" => 80,
            "FontFile2" => file,
        },
    )?;
    // Larguras de cada glifo do subconjunto (milésimos do corpo).
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let mut widths = Vec::new();
    for old in used.remapper.remapped_gids() {
        let Some(new) = used.remapper.get(old) else {
            continue;
        };
        let w = metrics
            .advance_width(GlyphId::new(u32::from(old)))
            .unwrap_or(0.0);
        widths.push(Object::Integer(i64::from(new)));
        widths.push(Object::Array(vec![Object::Integer(k(w))]));
    }
    let cid = add(
        inc,
        dictionary! {
            "Type" => "Font",
            "Subtype" => "CIDFontType2",
            "BaseFont" => Object::Name(base.clone().into_bytes()),
            "CIDSystemInfo" => dictionary! {
                "Registry" => Object::string_literal("Adobe"),
                "Ordering" => Object::string_literal("Identity"),
                "Supplement" => 0,
            },
            "FontDescriptor" => descriptor,
            "W" => widths,
            "CIDToGIDMap" => "Identity",
        },
    )?;
    let mut cmap = Stream::new(Dictionary::new(), to_unicode(&used.chars).into_bytes());
    let _ = cmap.compress();
    let cmap = add(inc, cmap)?;
    Ok(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type0",
        "BaseFont" => Object::Name(base.into_bytes()),
        "Encoding" => "Identity-H",
        "DescendantFonts" => vec![Object::Reference(cid)],
        "ToUnicode" => cmap,
    })
}

/// Etiqueta de seis letras do subconjunto (PDF 32000-1, 9.6.4), estável
/// para os mesmos glifos.
fn subset_tag(chars: &BTreeMap<u16, char>) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (g, c) in chars {
        for b in g.to_be_bytes().into_iter().chain((*c as u32).to_be_bytes()) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    (0..6)
        .map(|i| (b'A' + ((h >> (i * 5)) % 26) as u8) as char)
        .collect()
}

/// `/ToUnicode` de glifo para caractere.
fn to_unicode(chars: &BTreeMap<u16, char>) -> String {
    let mut s = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let entries: Vec<_> = chars.iter().collect();
    for chunk in entries.chunks(100) {
        let _ = writeln!(s, "{} beginbfchar", chunk.len());
        for (g, c) in chunk {
            let mut units = [0u16; 2];
            let hex: String = c
                .encode_utf16(&mut units)
                .iter()
                .map(|u| format!("{u:04X}"))
                .collect();
            let _ = writeln!(s, "<{g:04X}> <{hex}>");
        }
        s.push_str("endbfchar\n");
    }
    s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts_open_and_cover_their_alphabets() {
        assert!(Face::Sans.covers("Olá Ωμέγα Привет").is_ok());
        assert_eq!(Face::Sans.covers("日本"), Err('日'));
        assert!(Face::Script.covers("Ana Souza").is_ok());
        let (upem, ascent, descent) = Face::Sans.metrics();
        assert!(upem > 0.0 && ascent > 0.5 && descent < 0.0);
        let g = Face::Sans.glyphs("ab").unwrap();
        assert!(Face::Sans.width(&g, 10.0) > 5.0);
    }

    #[test]
    fn to_unicode_maps_each_glyph() {
        let mut chars = BTreeMap::new();
        chars.insert(1, 'Ω');
        chars.insert(2, '😀');
        let s = to_unicode(&chars);
        assert!(s.contains("<0001> <03A9>"));
        assert!(s.contains("<0002> <D83DDE00>"));
    }
}
