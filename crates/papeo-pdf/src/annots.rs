//! Anotações já gravadas numa página (spec 37 R11, R13): o que o painel
//! lista e, quando o Papeo sabe refazê-la, a anotação no mesmo formato das
//! operações (`edit::AnnotKind`) para mover, redimensionar ou mudar cor e
//! texto. Tudo em coordenadas da tela (pontos, origem no topo, com
//! `/Rotate` e a caixa de recorte), como a camada de texto.
//!
//! `index` é a posição na `/Annots` bruta, o mesmo contrato das operações
//! `ReplaceAnnotation`/`DeleteAnnotation`: entradas que não resolvem, links,
//! balões e campos de formulário contam, mas não são listados.

use crate::edit::{AnnotKind, MarkupKind, Point, Rect, Rgb, ShapeKind, SIZE_RANGE, WIDTH_RANGE};
use crate::outline::decode_text_string;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Name, Number, Object, Rect as PdfRect};
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::{Affine, Point as KPoint};
use serde::Serialize;

/// Entradas de `/Annots` lidas por página.
const MAX_ANNOTS: usize = 10_000;
/// Caracteres de texto e de autor guardados por anotação.
const MAX_TEXT: usize = 10_000;
const MAX_AUTHOR: usize = 200;
/// Retângulos de marcação e pontos de desenho lidos por anotação (acima
/// disso a anotação só pode ser excluída).
const MAX_QUADS: usize = 2_000;
const MAX_POINTS: usize = 20_000;
/// Traços de tinta lidos por anotação (inclui os vazios, que não gastam
/// pontos).
const MAX_STROKES: usize = 1_000;
/// Somando a página inteira (entradas repetidas ou que apontam para o
/// mesmo objeto grande não multiplicam a resposta): caracteres de texto e
/// pontos de desenho (cada retângulo de marcação conta 4).
const MAX_PAGE_TEXT: usize = 200_000;
const MAX_PAGE_POINTS: usize = 200_000;

/// O que ainda cabe na resposta da página.
struct Budget {
    text: usize,
    points: usize,
}

impl Budget {
    /// Gasta `n` pontos; `false` se não couberem (a anotação fica sem
    /// `kind`, e o que sobra continua para as próximas).
    fn points(&mut self, n: usize) -> bool {
        if n > self.points {
            self.points = 0;
            return false;
        }
        self.points -= n;
        true
    }
}

/// Uma anotação da página.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageAnnotation {
    /// Posição na `/Annots` bruta.
    pub index: usize,
    /// `/Subtype` do PDF (`Highlight`, `Text`, `Stamp`…).
    pub subtype: String,
    /// `[x0, y0, x1, y1]` na tela.
    pub rect: [f32; 4],
    pub color: Option<Rgb>,
    /// `/Contents`.
    pub text: String,
    /// `/T`.
    pub author: String,
    /// A anotação no formato das operações, quando o Papeo sabe refazê-la;
    /// `None`: só excluir.
    pub kind: Option<AnnotKind>,
}

/// Anotações listáveis da página.
pub(crate) fn page_annotations(pdf: &Pdf, page: &Page<'_>) -> Vec<PageAnnotation> {
    let Some(annots) = page.raw().get::<Array<'_>>("Annots") else {
        return Vec::new();
    };
    let t = page.initial_transform(true).to_kurbo();
    let mut budget = Budget {
        text: MAX_PAGE_TEXT,
        points: MAX_PAGE_POINTS,
    };
    let mut out = Vec::new();
    for (index, entry) in annots.raw_iter().take(MAX_ANNOTS).enumerate() {
        let dict = match entry {
            MaybeRef::Ref(r) => pdf.xref().get::<Dict<'_>>(r.into()),
            MaybeRef::NotRef(Object::Dict(d)) => Some(d),
            MaybeRef::NotRef(_) => None,
        };
        let Some(dict) = dict else { continue };
        if let Some(a) = read(&dict, index, t, &mut budget) {
            out.push(a);
        }
    }
    out
}

fn read(d: &Dict<'_>, index: usize, t: Affine, budget: &mut Budget) -> Option<PageAnnotation> {
    let subtype = d.get::<Name<'_>>("Subtype")?.as_str().to_string();
    if matches!(subtype.as_str(), "Popup" | "Link" | "Widget") {
        return None;
    }
    let r = d.get::<PdfRect>("Rect")?;
    let rect = bounds(
        &[
            KPoint::new(r.x0, r.y0),
            KPoint::new(r.x1, r.y0),
            KPoint::new(r.x1, r.y1),
            KPoint::new(r.x0, r.y1),
        ],
        t,
    )?;
    // Na caixa de texto a cor do texto está em `/DA`; `/C` é o fundo.
    let color = if subtype == "FreeText" {
        da_color(d)
    } else {
        None
    }
    .or_else(|| d.get::<Array<'_>>("C").and_then(|a| rgb(&a)));
    let (text, cut) = string(d, "Contents", MAX_TEXT.min(budget.text));
    budget.text -= text.chars().count();
    let (author, _) = string(d, "T", MAX_AUTHOR);
    // Texto cortado não pode voltar numa troca (perderia o resto): só excluir.
    let kind = if cut {
        None
    } else {
        rebuild(d, &subtype, rect, &text, t, budget)
    };
    Some(PageAnnotation {
        index,
        subtype,
        rect,
        color,
        text,
        author,
        kind,
    })
}

/// Retângulo da tela que cobre os pontos (do PDF) transformados; `None`
/// com coordenadas não finitas.
pub(crate) fn bounds(points: &[KPoint], t: Affine) -> Option<[f32; 4]> {
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for p in points {
        let q = t * *p;
        b = [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)];
    }
    let b = b.map(|v| v as f32);
    b.iter().all(|v| v.is_finite()).then_some(b)
}

fn to_rect(b: [f32; 4]) -> Rect {
    Rect {
        x: b[0],
        y: b[1],
        w: b[2] - b[0],
        h: b[3] - b[1],
    }
}

/// Texto (com quebras e tabulações) até `max` caracteres; `true` se cortou.
fn string(d: &Dict<'_>, key: &str, max: usize) -> (String, bool) {
    let Some(raw) = d.get::<hayro::hayro_syntax::object::String<'_>>(key) else {
        return (String::new(), false);
    };
    // Decodifica só o que pode caber (até 4 bytes por caractere e o BOM):
    // um texto enorme repetido em muitas entradas não custa a cada vez.
    let bytes = raw.as_bytes();
    let limit = max.saturating_mul(4).saturating_add(4);
    if bytes.len() > limit {
        let (s, _) = decode_limited(&bytes[..limit], max);
        return (s, true);
    }
    decode_limited(bytes, max)
}

fn decode_limited(bytes: &[u8], max: usize) -> (String, bool) {
    if max == 0 {
        return (String::new(), !bytes.is_empty());
    }
    let s = decode_text_string(bytes)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut chars = s
        .chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control());
    let out: String = chars.by_ref().take(max).collect();
    let cut = chars.next().is_some();
    (out, cut)
}

fn numbers(a: &Array<'_>, max: usize) -> Option<Vec<f64>> {
    let mut v = Vec::new();
    for n in a.iter::<Number>() {
        if v.len() >= max {
            return None;
        }
        v.push(n.as_f64());
    }
    Some(v)
}

/// Cor de `/C` ou `/IC`: cinza, RGB ou CMYK (aproximado); vazia é
/// transparente.
fn rgb(a: &Array<'_>) -> Option<Rgb> {
    let v = numbers(a, 4)?;
    if v.iter().any(|x| !x.is_finite()) {
        return None;
    }
    let c = |x: f64| x.clamp(0.0, 1.0) as f32;
    match v.as_slice() {
        [g] => Some(Rgb {
            r: c(*g),
            g: c(*g),
            b: c(*g),
        }),
        [r, g, b] => Some(Rgb {
            r: c(*r),
            g: c(*g),
            b: c(*b),
        }),
        [cy, m, y, k] => Some(Rgb {
            r: c((1.0 - cy) * (1.0 - k)),
            g: c((1.0 - m) * (1.0 - k)),
            b: c((1.0 - y) * (1.0 - k)),
        }),
        _ => None,
    }
}

/// Espessura da borda declarada: `/BS /W`, senão o terceiro número de
/// `/Border`; `None` sem declaração ou com número não finito.
fn declared_width(d: &Dict<'_>) -> Option<f32> {
    let w = match d.get::<Dict<'_>>("BS").and_then(|bs| bs.get::<Number>("W")) {
        Some(w) => w.as_f64(),
        None => d
            .get::<Array<'_>>("Border")
            .and_then(|a| numbers(&a, 8))
            .and_then(|v| v.get(2).copied())?,
    };
    let w = w as f32;
    w.is_finite().then_some(w)
}

/// Espessura do traço no intervalo que a edição aceita (padrão 1).
fn stroke_width(d: &Dict<'_>) -> f32 {
    declared_width(d).map_or(1.0, |w| w.clamp(*WIDTH_RANGE.start(), *WIDTH_RANGE.end()))
}

/// Cor do texto em `/DA` (`r g b rg` ou `g g`).
fn da_color(d: &Dict<'_>) -> Option<Rgb> {
    let raw = d.get::<hayro::hayro_syntax::object::String<'_>>("DA")?;
    let da = String::from_utf8_lossy(raw.as_bytes()).into_owned();
    let words: Vec<&str> = da.split_whitespace().collect();
    let num = |i: usize| -> Option<f32> {
        let v = words.get(i)?.parse::<f32>().ok()?;
        v.is_finite().then(|| v.clamp(0.0, 1.0))
    };
    let at = words.iter().rposition(|w| *w == "rg" || *w == "g")?;
    if words[at] == "rg" {
        Some(Rgb {
            r: num(at.checked_sub(3)?)?,
            g: num(at - 2)?,
            b: num(at - 1)?,
        })
    } else {
        let g = num(at.checked_sub(1)?)?;
        Some(Rgb { r: g, g, b: g })
    }
}

/// Corpo do texto em `/DA` (`… <corpo> Tf …`).
fn da_size(d: &Dict<'_>) -> Option<f32> {
    let raw = d.get::<hayro::hayro_syntax::object::String<'_>>("DA")?;
    let da = String::from_utf8_lossy(raw.as_bytes()).into_owned();
    let words: Vec<&str> = da.split_whitespace().collect();
    let at = words.iter().position(|w| *w == "Tf")?;
    let size = words.get(at.checked_sub(1)?)?.parse::<f32>().ok()?;
    size.is_finite()
        .then(|| size.clamp(*SIZE_RANGE.start(), *SIZE_RANGE.end()))
}

fn rebuild(
    d: &Dict<'_>,
    subtype: &str,
    rect: [f32; 4],
    text: &str,
    t: Affine,
    budget: &mut Budget,
) -> Option<AnnotKind> {
    let point = |x: f64, y: f64| {
        let p = t * KPoint::new(x, y);
        let (x, y) = (p.x as f32, p.y as f32);
        (x.is_finite() && y.is_finite()).then_some(Point { x, y })
    };
    let kind = match subtype {
        "Highlight" | "Underline" | "StrikeOut" | "Squiggly" | "Ink" if budget.points == 0 => {
            // Orçamento da página gasto: nem lê os números.
            return None;
        }
        "Highlight" | "Underline" | "StrikeOut" | "Squiggly" => {
            let kind = match subtype {
                "Highlight" => MarkupKind::Highlight,
                "Underline" => MarkupKind::Underline,
                "StrikeOut" => MarkupKind::StrikeOut,
                _ => MarkupKind::Squiggly,
            };
            let q = numbers(&d.get::<Array<'_>>("QuadPoints")?, MAX_QUADS * 8)?;
            if q.is_empty() || q.len() % 8 != 0 || !budget.points(q.len() / 2) {
                return None;
            }
            let rects = q
                .as_chunks::<8>()
                .0
                .iter()
                .map(|c| {
                    let pts: Vec<KPoint> = c
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|[x, y]| KPoint::new(*x, *y))
                        .collect();
                    bounds(&pts, t).map(to_rect)
                })
                .collect::<Option<Vec<_>>>()?;
            AnnotKind::Markup { kind, rects }
        }
        "Text" => AnnotKind::Note {
            at: Point {
                x: rect[0],
                y: rect[1],
            },
            text: text.to_string(),
        },
        "FreeText" => AnnotKind::TextBox {
            rect: to_rect(rect),
            text: text.to_string(),
            size: da_size(d).unwrap_or(12.0),
            // Sem declaração, sem borda (o padrão de 1 do PDF desenharia
            // uma borda que o arquivo não mostra).
            border: declared_width(d)
                .filter(|w| *w > 0.0)
                .map(|w| w.clamp(*WIDTH_RANGE.start(), *WIDTH_RANGE.end())),
        },
        "Ink" => {
            let list = d.get::<Array<'_>>("InkList")?;
            let mut strokes = Vec::new();
            let mut total = 0;
            for (n, stroke) in list.iter::<Array<'_>>().enumerate() {
                // Traços vazios não custam pontos: o teto conta as entradas.
                if n >= MAX_STROKES {
                    return None;
                }
                let v = numbers(&stroke, MAX_POINTS * 2)?;
                if v.len() < 2 {
                    // Sem ponto nenhum não há o que desenhar (e o `edit`
                    // recusaria o traço vazio): ignora.
                    continue;
                }
                total += v.len() / 2;
                if total > MAX_POINTS || !budget.points(v.len() / 2) {
                    return None;
                }
                strokes.push(
                    v.as_chunks::<2>()
                        .0
                        .iter()
                        .map(|[x, y]| point(*x, *y))
                        .collect::<Option<Vec<_>>>()?,
                );
            }
            if strokes.is_empty() {
                return None;
            }
            AnnotKind::Ink {
                strokes,
                width: stroke_width(d),
            }
        }
        "Square" | "Circle" => AnnotKind::Shape {
            kind: if subtype == "Square" {
                ShapeKind::Rectangle
            } else {
                ShapeKind::Ellipse
            },
            rect: to_rect(rect),
            width: stroke_width(d),
            fill: d.get::<Array<'_>>("IC").and_then(|a| rgb(&a)),
        },
        "Line" => {
            let l = numbers(&d.get::<Array<'_>>("L")?, 4)?;
            let [x0, y0, x1, y1] = l.as_slice() else {
                return None;
            };
            let arrow = d
                .get::<Array<'_>>("LE")
                .map(|a| a.iter::<Name<'_>>().any(|n| n.as_str() != "None"))
                .unwrap_or(false);
            AnnotKind::Line {
                from: point(*x0, *y0)?,
                to: point(*x1, *y1)?,
                width: stroke_width(d),
                arrow,
            }
        }
        _ => return None,
    };
    Some(kind)
}
