//! Assinatura visual (spec 37 R17, R19): o carimbo vira conteúdo da página
//! (não anotação), de pé na tela mesmo em página girada. Traço em caminho
//! vetorial, nome digitado na fonte manuscrita embutida, imagem PNG como
//! XObject (transparência em `/SMask`).

use super::annot::{num, rgb_fill};
use super::embed::{Face, Fonts};
use super::geom::PageSpace;
use super::{add, EditError, Mark, Point, Rect, Rgb};
use lopdf::{dictionary, IncrementalDocument, Object, ObjectId, Stream};
use std::collections::HashMap;
use std::fmt::Write as _;

/// Imagem de assinatura: lados e pixels.
pub(crate) const MAX_SIDE: u32 = 4_096;
pub(crate) const MAX_PIXELS: u64 = 4_000_000;
/// Texto em base64 de uma imagem (PNG de até ~6 MB).
pub const MAX_IMAGE_B64: usize = 8_000_000;
/// Caracteres do nome digitado.
pub const MAX_TYPED: usize = 200;

/// O que o carimbo precisa nos recursos da página.
pub(crate) enum Needs {
    Font(ObjectId),
    Image(ObjectId),
}

/// Conteúdo do carimbo em `rect` (tela). `key` dá o nome do recurso
/// (fonte ou imagem) na página.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw<'a>(
    inc: &mut IncrementalDocument,
    fonts: &mut Fonts,
    images: &mut HashMap<&'a str, ObjectId>,
    out: &mut String,
    space: &PageSpace,
    r: Rect,
    color: Rgb,
    mark: &'a Mark,
    key: &mut dyn FnMut(&mut IncrementalDocument, Needs) -> String,
) -> Result<(), EditError> {
    // Origem no canto inferior esquerdo do retângulo na tela; eixos de pé.
    let origin = space.point(Point {
        x: r.x,
        y: r.y + r.h,
    });
    let m = space.upright(origin).0;
    let (w, h) = (f64::from(r.w), f64::from(r.h));
    let _ = writeln!(
        out,
        "q {} {} {} {} {} {} cm",
        num(m[0]),
        num(m[1]),
        num(m[2]),
        num(m[3]),
        num(m[4]),
        num(m[5])
    );
    match mark {
        Mark::Ink { strokes, width } => {
            let _ = writeln!(
                out,
                "{} {} {} RG {} w 1 J 1 j",
                num(color.r.into()),
                num(color.g.into()),
                num(color.b.into()),
                num((*width).into())
            );
            for stroke in strokes {
                let pt = |p: &Point| (f64::from(p.x) * w, (1.0 - f64::from(p.y)) * h);
                let (x0, y0) = pt(&stroke[0]);
                let _ = write!(out, "{} {} m", num(x0), num(y0));
                if stroke.len() == 1 {
                    // Um ponto só: um traço mínimo, para aparecer.
                    let _ = write!(out, " {} {} l", num(x0 + 0.01), num(y0));
                }
                for p in &stroke[1..] {
                    let (x, y) = pt(p);
                    let _ = write!(out, " {} {} l", num(x), num(y));
                }
                out.push_str(" S\n");
            }
        }
        Mark::Typed { text } => {
            let glyphs = Face::Script.glyphs(text).map_err(EditError::Charset)?;
            let (_, ascent, descent) = Face::Script.metrics();
            let line = ascent - descent;
            let natural = Face::Script.width(&glyphs, 1.0);
            // Cabe na altura e na largura do retângulo.
            let mut size = (h as f32 / line).max(1.0);
            if natural > 0.0 {
                size = size.min(w as f32 / natural);
            }
            let size = size.max(1.0);
            let used = Face::Script.width(&glyphs, size);
            let x = (w as f32 - used) / 2.0;
            let y = (h as f32 - size * line) / 2.0 - size * descent;
            let (font, hex) = fonts.encode(inc, Face::Script, &glyphs)?;
            let name = key(inc, Needs::Font(font));
            let _ = writeln!(
                out,
                "BT /{name} {} Tf {} {} {} Td {hex} Tj ET",
                num(size.into()),
                rgb_fill(color),
                num(x.into()),
                num(y.into())
            );
        }
        Mark::Image { png } => {
            let image = match images.get(png.as_str()) {
                Some(id) => *id,
                None => {
                    let id = image_object(inc, png)?;
                    images.insert(png, id);
                    id
                }
            };
            let name = key(inc, Needs::Image(image));
            let _ = writeln!(out, "{} 0 0 {} 0 0 cm /{name} Do", num(w), num(h));
        }
    }
    out.push_str("Q\n");
    Ok(())
}

/// PNG em base64 → XObject de imagem RGB com a transparência em `/SMask`.
fn image_object(inc: &mut IncrementalDocument, b64: &str) -> Result<ObjectId, EditError> {
    use base64::Engine as _;
    let bad = || EditError::Invalid("signature image");
    if b64.len() > MAX_IMAGE_B64 {
        return Err(bad());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|_| bad())?;
    let (width, height, rgb, alpha) = decode_png(&bytes).ok_or_else(bad)?;
    let smask = match alpha {
        Some(a) => {
            let mut s = Stream::new(
                dictionary! {
                    "Type" => "XObject",
                    "Subtype" => "Image",
                    "Width" => i64::from(width),
                    "Height" => i64::from(height),
                    "ColorSpace" => "DeviceGray",
                    "BitsPerComponent" => 8,
                },
                a,
            );
            let _ = s.compress();
            Some(add(inc, s)?)
        }
        None => None,
    };
    let mut dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => i64::from(width),
        "Height" => i64::from(height),
        "ColorSpace" => "DeviceRGB",
        "BitsPerComponent" => 8,
    };
    if let Some(s) = smask {
        dict.set("SMask", Object::Reference(s));
    }
    let mut s = Stream::new(dict, rgb);
    let _ = s.compress();
    add(inc, s)
}

/// Largura, altura, RGB e alfa.
pub(crate) type Pixels = (u32, u32, Vec<u8>, Option<Vec<u8>>);

/// Pixels RGB de 8 bits e o canal alfa (se houver algum pixel não opaco),
/// com tetos de lado e de pixels.
pub(crate) fn decode_png(bytes: &[u8]) -> Option<Pixels> {
    let mut decoder =
        png::Decoder::new_with_limits(std::io::Cursor::new(bytes), png::Limits { bytes: 64 << 20 });
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    let (width, height) = (info.width, info.height);
    if width == 0
        || height == 0
        || width > MAX_SIDE
        || height > MAX_SIDE
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return None;
    }
    let mut buf = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut buf).ok()?;
    let data = &buf[..frame.buffer_size()];
    let channels = match frame.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return None,
    };
    if frame.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let pixels = (width as usize) * (height as usize);
    if data.len() < pixels * channels {
        return None;
    }
    let mut rgb = Vec::with_capacity(pixels * 3);
    let mut alpha = Vec::with_capacity(pixels);
    for px in data.chunks_exact(channels).take(pixels) {
        match channels {
            1 => {
                rgb.extend_from_slice(&[px[0]; 3]);
                alpha.push(255);
            }
            2 => {
                rgb.extend_from_slice(&[px[0]; 3]);
                alpha.push(px[1]);
            }
            3 => {
                rgb.extend_from_slice(px);
                alpha.push(255);
            }
            _ => {
                rgb.extend_from_slice(&px[..3]);
                alpha.push(px[3]);
            }
        }
    }
    let alpha = alpha.iter().any(|&a| a != 255).then_some(alpha);
    Some((width, height, rgb, alpha))
}
