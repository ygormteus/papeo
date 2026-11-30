//! Dicionário e aparência (`/AP /N`) de cada anotação criada pelo Papeo
//! (spec 37 R9, R10, R12). A aparência vai pronta para sair igual em
//! qualquer leitor.

use super::font::{self, ASCENT, LEADING};
use super::geom::{bbox, PageSpace};
use super::{AnnotKind, Annotation, EditError, MarkupKind, Point, Rect, Rgb, ShapeKind};
use lopdf::{dictionary, Dictionary, Object, Stream, StringFormat};
use std::fmt::Write as _;

/// Lado do ícone da nota, em pontos.
pub(crate) const NOTE_SIZE: f32 = 18.0;
/// Margem interna da caixa de texto, em pontos.
const TEXT_PAD: f32 = 2.0;
/// Constante das curvas de Bézier que aproximam um quarto de elipse.
const KAPPA: f64 = 0.552_284_75;

/// Número no formato do PDF (até 3 casas, sem zeros sobrando).
pub(crate) fn num(x: f64) -> String {
    let x = if x.abs() < 0.0005 { 0.0 } else { x };
    let s = format!("{x:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

pub(crate) fn rgb_fill(c: Rgb) -> String {
    format!(
        "{} {} {} rg",
        num(c.r.into()),
        num(c.g.into()),
        num(c.b.into())
    )
}

pub(super) fn rgb_stroke(c: Rgb) -> String {
    format!(
        "{} {} {} RG",
        num(c.r.into()),
        num(c.g.into()),
        num(c.b.into())
    )
}

fn color_array(c: Rgb) -> Object {
    vec![c.r.into(), c.g.into(), c.b.into()].into()
}

fn array(values: &[f64]) -> Object {
    Object::Array(values.iter().map(|&v| Object::Real(v as f32)).collect())
}

/// Texto do PDF em hexadecimal: bytes quando é ASCII imprimível, senão
/// UTF-16BE com BOM. Hexadecimal não precisa de escape (o escape de literais
/// do `lopdf` é quadrático).
pub(crate) fn text_string(s: &str) -> Object {
    if s.chars().all(|c| (' '..='~').contains(&c)) {
        Object::String(s.as_bytes().to_vec(), StringFormat::Hexadecimal)
    } else {
        let mut b = vec![0xFE, 0xFF];
        for u in s.encode_utf16() {
            b.extend_from_slice(&u.to_be_bytes());
        }
        Object::String(b, StringFormat::Hexadecimal)
    }
}

/// Helvetica com WinAnsi, como recurso direto.
pub(crate) fn helvetica() -> Dictionary {
    dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    }
}

/// Quatro cantos do retângulo da tela no PDF: superior esquerdo, superior
/// direito, inferior esquerdo, inferior direito (ordem dos `QuadPoints`).
fn corners(space: &PageSpace, r: Rect) -> [(f64, f64); 4] {
    [
        space.point(Point { x: r.x, y: r.y }),
        space.point(Point {
            x: r.x + r.w,
            y: r.y,
        }),
        space.point(Point {
            x: r.x,
            y: r.y + r.h,
        }),
        space.point(Point {
            x: r.x + r.w,
            y: r.y + r.h,
        }),
    ]
}

pub(super) fn form(
    bbox: [f64; 4],
    matrix: Option<[f64; 6]>,
    resources: Dictionary,
    content: String,
) -> Stream {
    let mut dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Form",
        "BBox" => array(&bbox),
        "Resources" => resources,
    };
    if let Some(m) = matrix {
        dict.set("Matrix", array(&m));
    }
    let mut stream = Stream::new(dict, content.into_bytes());
    if stream.content.len() > 1024 {
        let _ = stream.compress();
    }
    stream
}

/// Dicionário da anotação (sem `/AP`, `/P` e `/NM`, que quem grava põe) e
/// a aparência.
pub(crate) fn build(a: &Annotation, space: &PageSpace) -> Result<(Dictionary, Stream), EditError> {
    let (subtype, rect, mut dict, ap) = match &a.kind {
        AnnotKind::Markup { kind, rects } => markup(*kind, rects, a.color, space),
        AnnotKind::Note { at, text } => note(*at, text, a.color, space),
        AnnotKind::TextBox {
            rect,
            text,
            size,
            border,
        } => text_box(*rect, text, *size, *border, a.color, space)?,
        AnnotKind::Ink { strokes, width } => ink(strokes, *width, a.color, space),
        AnnotKind::Shape {
            kind,
            rect,
            width,
            fill,
        } => shape(*kind, *rect, *width, *fill, a.color, space),
        AnnotKind::Line {
            from,
            to,
            width,
            arrow,
        } => line(*from, *to, *width, *arrow, a.color, space),
    };
    dict.set("Type", "Annot");
    dict.set("Subtype", subtype);
    dict.set("Rect", array(&rect));
    dict.set("C", color_array(a.color));
    // Imprimir (bit 3).
    dict.set("F", 4);
    if let Some(author) = a.author.as_deref().filter(|s| !s.trim().is_empty()) {
        dict.set("T", text_string(author));
    }
    Ok((dict, ap))
}

type Parts = (&'static str, [f64; 4], Dictionary, Stream);

fn markup(kind: MarkupKind, rects: &[Rect], color: Rgb, space: &PageSpace) -> Parts {
    let mut quads = Vec::with_capacity(rects.len() * 8);
    let mut points = Vec::with_capacity(rects.len() * 4);
    let mut c = String::new();
    let mut resources = Dictionary::new();
    match kind {
        MarkupKind::Highlight => {
            resources.set(
                "ExtGState",
                dictionary! { "GS0" => dictionary! { "Type" => "ExtGState", "BM" => "Multiply" } },
            );
            let _ = writeln!(c, "/GS0 gs {}", rgb_fill(color));
        }
        _ => {
            let _ = writeln!(c, "{} 1 J", rgb_stroke(color));
        }
    }
    for r in rects {
        let [ul, ur, ll, lr] = corners(space, *r);
        quads.extend_from_slice(&[ul.0, ul.1, ur.0, ur.1, ll.0, ll.1, lr.0, lr.1]);
        points.extend_from_slice(&[ul, ur, ll, lr]);
        let h = ((ul.0 - ll.0).powi(2) + (ul.1 - ll.1).powi(2))
            .sqrt()
            .max(0.1);
        // Vetor unitário de baixo para cima da linha de texto.
        let up = ((ul.0 - ll.0) / h, (ul.1 - ll.1) / h);
        let at = |p: (f64, f64), k: f64| (p.0 + up.0 * h * k, p.1 + up.1 * h * k);
        let thick = (h / 16.0).max(0.5);
        match kind {
            MarkupKind::Highlight => {
                let _ = writeln!(
                    c,
                    "{} {} m {} {} l {} {} l {} {} l h f",
                    num(ul.0),
                    num(ul.1),
                    num(ur.0),
                    num(ur.1),
                    num(lr.0),
                    num(lr.1),
                    num(ll.0),
                    num(ll.1)
                );
            }
            MarkupKind::Underline | MarkupKind::StrikeOut => {
                let k = if kind == MarkupKind::Underline {
                    0.08
                } else {
                    0.42
                };
                let (a, b) = (at(ll, k), at(lr, k));
                let _ = writeln!(
                    c,
                    "{} w {} {} m {} {} l S",
                    num(thick),
                    num(a.0),
                    num(a.1),
                    num(b.0),
                    num(b.1)
                );
            }
            MarkupKind::Squiggly => {
                let len = ((lr.0 - ll.0).powi(2) + (lr.1 - ll.1).powi(2)).sqrt();
                let dir = if len > 0.0 {
                    ((lr.0 - ll.0) / len, (lr.1 - ll.1) / len)
                } else {
                    (1.0, 0.0)
                };
                // No máximo `SQUIGGLY_COST` segmentos por retângulo.
                let step = (h / 8.0).max(1.0).max(len / super::SQUIGGLY_COST as f64);
                let amp = (h / 16.0).max(0.5);
                let base = at(ll, 0.06);
                let _ = write!(
                    c,
                    "{} w {} {} m",
                    num(thick * 0.8),
                    num(base.0),
                    num(base.1)
                );
                let mut t = step;
                let mut odd = true;
                while t < len {
                    let off = if odd { amp } else { 0.0 };
                    let p = (
                        base.0 + dir.0 * t + up.0 * off,
                        base.1 + dir.1 * t + up.1 * off,
                    );
                    let _ = write!(c, " {} {} l", num(p.0), num(p.1));
                    t += step;
                    odd = !odd;
                }
                let _ = writeln!(c, " S");
            }
        }
    }
    let b = bbox(&points, 1.0);
    let subtype = match kind {
        MarkupKind::Highlight => "Highlight",
        MarkupKind::Underline => "Underline",
        MarkupKind::StrikeOut => "StrikeOut",
        MarkupKind::Squiggly => "Squiggly",
    };
    let dict = dictionary! { "QuadPoints" => array(&quads) };
    (subtype, b, dict, form(b, None, resources, c))
}

/// Matriz linear que deixa o desenho de pé na tela (origem no zero).
fn upright(space: &PageSpace) -> [f64; 6] {
    space.upright((0.0, 0.0)).0
}

fn note(at: Point, text: &str, color: Rgb, space: &PageSpace) -> Parts {
    let s = f64::from(NOTE_SIZE);
    let r = Rect {
        x: at.x,
        y: at.y,
        w: NOTE_SIZE,
        h: NOTE_SIZE,
    };
    let b = bbox(&corners(space, r), 0.0);
    let dark = Rgb {
        r: color.r * 0.6,
        g: color.g * 0.6,
        b: color.b * 0.6,
    };
    let c = format!(
        "{fill} {stroke} 1 w 0.5 0.5 {inner} {inner} re B\n\
         1 1 1 RG 1.2 w 4 {l1} m {e1} {l1} l 4 {l2} m {e1} {l2} l 4 {l3} m {e3} {l3} l S\n",
        fill = rgb_fill(color),
        stroke = rgb_stroke(dark),
        inner = num(s - 1.0),
        l1 = num(s * 0.72),
        l2 = num(s * 0.5),
        l3 = num(s * 0.28),
        e1 = num(s - 4.0),
        e3 = num(s * 0.6),
    );
    let dict = dictionary! {
        "Contents" => text_string(text),
        "Name" => "Comment",
        "Open" => false,
    };
    (
        "Text",
        b,
        dict,
        form([0.0, 0.0, s, s], Some(upright(space)), Dictionary::new(), c),
    )
}

fn text_box(
    r: Rect,
    text: &str,
    size: f32,
    border: Option<f32>,
    color: Rgb,
    space: &PageSpace,
) -> Result<Parts, EditError> {
    let (w, h) = (f64::from(r.w), f64::from(r.h));
    let bw = border.unwrap_or(0.0);
    let pad = TEXT_PAD + bw;
    let max = (r.w - 2.0 * pad).max(1.0);
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let bytes = font::encode(para.trim_end_matches('\r')).map_err(EditError::Charset)?;
        lines.extend(font::wrap(&bytes, size, max));
    }
    let mut c = String::new();
    if bw > 0.0 {
        let half = f64::from(bw) / 2.0;
        let _ = writeln!(
            c,
            "{} {} w {} {} {} {} re S",
            rgb_stroke(color),
            num(bw.into()),
            num(half),
            num(half),
            num(w - 2.0 * half),
            num(h - 2.0 * half)
        );
    }
    let _ = writeln!(
        c,
        "q 0 0 {} {} re W n BT /Helv {} Tf {}",
        num(w),
        num(h),
        num(size.into()),
        rgb_fill(color)
    );
    for (i, line) in lines.iter().enumerate() {
        let y =
            h - f64::from(pad) - f64::from(ASCENT * size) - i as f64 * f64::from(LEADING * size);
        let _ = write!(c, "1 0 0 1 {} {} Tm ", num(pad.into()), num(y));
        c.push_str(&font::literal(line));
        c.push_str(" Tj\n");
    }
    c.push_str("ET Q\n");
    let b = bbox(&corners(space, r), 0.0);
    let da = format!("/Helv {} Tf {}", num(size.into()), rgb_fill(color));
    let dict = dictionary! {
        "Contents" => text_string(text),
        "DA" => Object::string_literal(da),
        "BS" => dictionary! { "W" => bw },
    };
    let resources = dictionary! { "Font" => dictionary! { "Helv" => helvetica() } };
    Ok((
        "FreeText",
        b,
        dict,
        form([0.0, 0.0, w, h], Some(upright(space)), resources, c),
    ))
}

fn ink(strokes: &[Vec<Point>], width: f32, color: Rgb, space: &PageSpace) -> Parts {
    let mut c = format!("{} {} w 1 J 1 j\n", rgb_stroke(color), num(width.into()));
    let mut all = Vec::new();
    let mut list = Vec::with_capacity(strokes.len());
    for stroke in strokes {
        let pts: Vec<(f64, f64)> = stroke.iter().map(|p| space.point(*p)).collect();
        let mut flat = Vec::with_capacity(pts.len() * 2);
        for (i, p) in pts.iter().enumerate() {
            flat.extend_from_slice(&[p.0, p.1]);
            let op = if i == 0 { "m" } else { "l" };
            let _ = write!(c, "{} {} {op} ", num(p.0), num(p.1));
        }
        if pts.len() == 1 {
            // Um toque só vira um ponto visível.
            let _ = write!(c, "{} {} l ", num(pts[0].0 + 0.01), num(pts[0].1));
        }
        c.push_str("S\n");
        all.extend_from_slice(&pts);
        list.push(array(&flat));
    }
    let b = bbox(&all, f64::from(width));
    let dict = dictionary! {
        "InkList" => Object::Array(list),
        "BS" => dictionary! { "W" => width },
    };
    ("Ink", b, dict, form(b, None, Dictionary::new(), c))
}

fn shape(
    kind: ShapeKind,
    r: Rect,
    width: f32,
    fill: Option<Rgb>,
    color: Rgb,
    space: &PageSpace,
) -> Parts {
    let b = bbox(&corners(space, r), 0.0);
    let i = f64::from(width) / 2.0;
    let (x0, y0, x1, y1) = (b[0] + i, b[1] + i, b[2] - i, b[3] - i);
    let mut c = format!("{} {} w", rgb_stroke(color), num(width.into()));
    if let Some(f) = fill {
        let _ = write!(c, " {}", rgb_fill(f));
    }
    c.push('\n');
    match kind {
        ShapeKind::Rectangle => {
            let _ = write!(
                c,
                "{} {} {} {} re",
                num(x0),
                num(y0),
                num(x1 - x0),
                num(y1 - y0)
            );
        }
        ShapeKind::Ellipse => {
            let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            let (rx, ry) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
            let (kx, ky) = (rx * KAPPA, ry * KAPPA);
            let p = |x: f64, y: f64| format!("{} {}", num(x), num(y));
            let _ = write!(
                c,
                "{} m {} {} {} c {} {} {} c {} {} {} c {} {} {} c h",
                p(cx + rx, cy),
                p(cx + rx, cy + ky),
                p(cx + kx, cy + ry),
                p(cx, cy + ry),
                p(cx - kx, cy + ry),
                p(cx - rx, cy + ky),
                p(cx - rx, cy),
                p(cx - rx, cy - ky),
                p(cx - kx, cy - ry),
                p(cx, cy - ry),
                p(cx + kx, cy - ry),
                p(cx + rx, cy - ky),
                p(cx + rx, cy),
            );
        }
    }
    c.push_str(if fill.is_some() { " B\n" } else { " S\n" });
    let mut dict = dictionary! { "BS" => dictionary! { "W" => width } };
    if let Some(f) = fill {
        dict.set("IC", color_array(f));
    }
    let subtype = match kind {
        ShapeKind::Rectangle => "Square",
        ShapeKind::Ellipse => "Circle",
    };
    (subtype, b, dict, form(b, None, Dictionary::new(), c))
}

fn line(from: Point, to: Point, width: f32, arrow: bool, color: Rgb, space: &PageSpace) -> Parts {
    let (a, b) = (space.point(from), space.point(to));
    let w = f64::from(width);
    let mut c = format!(
        "{} {} w 1 J 1 j {} {} m {} {} l S\n",
        rgb_stroke(color),
        num(w),
        num(a.0),
        num(a.1),
        num(b.0),
        num(b.1)
    );
    let mut points = vec![a, b];
    if arrow {
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        if len > 0.0 {
            let (dx, dy) = ((a.0 - b.0) / len, (a.1 - b.1) / len);
            let head = (3.0 * w).max(6.0);
            let (s, co) = (0.45f64.sin(), 0.45f64.cos());
            let w1 = (
                b.0 + head * (dx * co - dy * s),
                b.1 + head * (dx * s + dy * co),
            );
            let w2 = (
                b.0 + head * (dx * co + dy * s),
                b.1 + head * (-dx * s + dy * co),
            );
            let _ = writeln!(
                c,
                "{} {} m {} {} l {} {} l S",
                num(w1.0),
                num(w1.1),
                num(b.0),
                num(b.1),
                num(w2.0),
                num(w2.1)
            );
            points.extend_from_slice(&[w1, w2]);
        }
    }
    let r = bbox(&points, w);
    let mut dict = dictionary! {
        "L" => array(&[a.0, a.1, b.0, b.1]),
        "BS" => dictionary! { "W" => width },
    };
    if arrow {
        dict.set(
            "LE",
            vec![
                Object::Name(b"None".to_vec()),
                Object::Name(b"OpenArrow".to_vec()),
            ],
        );
    }
    ("Line", r, dict, form(r, None, Dictionary::new(), c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(1.25), "1.25");
        assert_eq!(num(-0.0001), "0");
        assert_eq!(num(2.0 / 3.0), "0.667");
    }

    #[test]
    fn text_strings_pick_the_encoding() {
        assert_eq!(
            text_string("Ygor"),
            Object::String(b"Ygor".to_vec(), StringFormat::Hexadecimal)
        );
        let Object::String(b, StringFormat::Hexadecimal) = text_string("ação") else {
            panic!("UTF-16 esperado");
        };
        assert_eq!(&b[..2], &[0xFE, 0xFF]);
        assert_eq!(b.len(), 2 + 4 * 2);
    }
}
