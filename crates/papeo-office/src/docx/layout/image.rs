//! Imagens do documento para o PDF (spec 50 R18): JPEG vai como está
//! (`DCTDecode`); PNG é decodificado (transparência vira máscara suave).
//! Outros formatos (GIF, BMP, EMF, WMF, TIFF) saem como um quadro.

use std::io::Cursor;

/// Teto de pixels de uma imagem decodificada (40 megapixels).
const MAX_PIXELS: u64 = 40_000_000;

pub(crate) enum Img {
    Jpeg {
        w: u32,
        h: u32,
        comps: u8,
        /// CMYK da Adobe (valores invertidos).
        adobe: bool,
        data: Vec<u8>,
    },
    Raw {
        w: u32,
        h: u32,
        gray: bool,
        data: Vec<u8>,
        alpha: Option<Vec<u8>>,
    },
}

/// Decodifica dentro do orçamento de pixels da exportação (descontado).
pub(crate) fn decode(bytes: &[u8], budget: &mut u64) -> Option<Img> {
    let img = if bytes.starts_with(&[0xFF, 0xD8]) {
        jpeg(bytes, *budget)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(bytes, *budget)
    } else {
        None
    }?;
    let (w, h) = match &img {
        Img::Jpeg { w, h, .. } | Img::Raw { w, h, .. } => (*w, *h),
    };
    *budget = budget.saturating_sub(u64::from(w) * u64::from(h));
    Some(img)
}

/// Tamanho e componentes do quadro (SOF) do JPEG.
fn jpeg(b: &[u8], budget: u64) -> Option<Img> {
    let mut i = 2;
    let mut adobe = false;
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            return None;
        }
        let m = b[i + 1];
        if m == 0xFF {
            i += 1;
            continue;
        }
        if matches!(m, 0xD0..=0xD9 | 0x01) {
            i += 2;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
        let seg = b.get(i + 4..i + 2 + len)?;
        if m == 0xEE && seg.starts_with(b"Adobe") {
            adobe = true;
        }
        if matches!(m, 0xC0..=0xCF) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
            // Só o que o `DCTDecode` lê: base, estendido e progressivo de 8
            // bits (sem sem-perdas nem codificação aritmética).
            if !matches!(m, 0xC0..=0xC2) || seg.len() < 6 || seg[0] != 8 {
                return None;
            }
            let h = u32::from(u16::from_be_bytes([seg[1], seg[2]]));
            let w = u32::from(u16::from_be_bytes([seg[3], seg[4]]));
            let comps = seg[5];
            if w == 0
                || h == 0
                || !matches!(comps, 1 | 3 | 4)
                || u64::from(w) * u64::from(h) > budget
            {
                return None;
            }
            return Some(Img::Jpeg {
                w,
                h,
                comps,
                adobe,
                data: b.to_vec(),
            });
        }
        i += 2 + len;
    }
    None
}

fn png(b: &[u8], budget: u64) -> Option<Img> {
    let mut dec = png::Decoder::new_with_limits(
        Cursor::new(b),
        png::Limits {
            bytes: (MAX_PIXELS * 4) as usize,
        },
    );
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().ok()?;
    let (w, h) = reader.info().size();
    let px = u64::from(w) * u64::from(h);
    if w == 0 || h == 0 || px > MAX_PIXELS || px > budget {
        return None;
    }
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let (gray, ch, has_alpha) = match info.color_type {
        png::ColorType::Grayscale => (true, 1, false),
        png::ColorType::GrayscaleAlpha => (true, 2, true),
        png::ColorType::Rgb => (false, 3, false),
        png::ColorType::Rgba => (false, 4, true),
        png::ColorType::Indexed => return None,
    };
    if info.bit_depth != png::BitDepth::Eight || buf.len() < (w * h) as usize * ch {
        return None;
    }
    if !has_alpha {
        return Some(Img::Raw {
            w,
            h,
            gray,
            data: buf,
            alpha: None,
        });
    }
    let color = ch - 1;
    let mut data = Vec::with_capacity((w * h) as usize * color);
    let mut alpha = Vec::with_capacity((w * h) as usize);
    for px in buf.chunks_exact(ch) {
        data.extend_from_slice(&px[..color]);
        alpha.push(px[color]);
    }
    // Totalmente opaca: sem máscara.
    let alpha = alpha.iter().any(|&a| a != 255).then_some(alpha);
    Some(Img::Raw {
        w,
        h,
        gray,
        data,
        alpha,
    })
}
