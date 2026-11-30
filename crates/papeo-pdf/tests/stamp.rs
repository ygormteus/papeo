//! Assinatura visual e texto em outros alfabetos (spec 37, tarefa 6):
//! fonte embutida em subconjunto, carimbo como conteúdo da página.

mod common;

use common::{build, obj, stream};
use papeo_pdf::edit::{self, EditError, Mark, Op, Point, Rect, Rgb};
use papeo_pdf::Document;

const BLACK: Rgb = Rgb {
    r: 0.0,
    g: 0.0,
    b: 0.0,
};
const RED: Rgb = Rgb {
    r: 1.0,
    g: 0.0,
    b: 0.0,
};

/// Página 300x200 em branco, com `/Rotate`.
fn blank(rotate: u32) -> Vec<u8> {
    build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                &format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Rotate {rotate} /Contents 4 0 R >>"
                ),
            ),
            stream(4, "1 1 1 rg 0 0 300 200 re f"),
        ],
        "",
    )
}

fn open(b: Vec<u8>) -> Document {
    Document::open(b).expect("abre")
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn stamp(r: Rect, mark: Mark) -> Op {
    Op::Stamp {
        page: 0,
        rect: r,
        color: BLACK,
        mark,
    }
}

/// Pixels não brancos dentro de `r` (tela, escala 1).
fn inked(doc: &Document, r: Rect) -> usize {
    let p = doc.render(0, 1.0).unwrap();
    let mut n = 0;
    for y in r.y as u32..((r.y + r.h) as u32).min(p.height) {
        for x in r.x as u32..((r.x + r.w) as u32).min(p.width) {
            let i = ((y * p.width + x) * 4) as usize;
            if p.rgba[i..i + 3].iter().any(|&c| c < 200) {
                n += 1;
            }
        }
    }
    n
}

fn png(width: u32, height: u32, rgba: &[u8]) -> String {
    use base64::Engine as _;
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, width, height);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(rgba).unwrap();
    }
    base64::engine::general_purpose::STANDARD.encode(out)
}

#[test]
fn text_in_other_alphabets_is_embedded_and_extractable() {
    let doc = open(blank(0));
    let out = edit::build(
        &doc,
        &[Op::AddText {
            page: 0,
            at: Point { x: 20.0, y: 30.0 },
            text: "Ωμέγα Привет\nŁódź".into(),
            size: 14.0,
            color: BLACK,
        }],
    )
    .unwrap();
    // Subconjunto: o arquivo cresce bem menos que a fonte inteira (431 KB).
    assert!(out.len() - doc.bytes().len() < 60_000, "{}", out.len());
    let edited = open(out.clone());
    let text = edited.page_plain_text(0).unwrap();
    assert!(text.contains("Ωμέγα") && text.contains("Привет"), "{text}");
    assert!(text.contains("Łódź"), "{text}");
    let w = edited
        .text(0)
        .unwrap()
        .words
        .into_iter()
        .find(|w| w.text == "Ωμέγα")
        .unwrap();
    assert!((w.rect[0] - 20.0).abs() < 2.0, "{:?}", w.rect);
    let lo = lopdf::Document::load_mem(&out).unwrap();
    let embedded = lo.objects.values().any(|o| {
        o.as_dict().is_ok_and(|d| {
            d.get(b"Subtype").and_then(|s| s.as_name()).ok() == Some(b"Type0".as_slice())
        })
    });
    assert!(embedded);
    // Latim continua na Helvetica sem embutir.
    let latin = edit::build(
        &doc,
        &[Op::AddText {
            page: 0,
            at: Point { x: 20.0, y: 30.0 },
            text: "Olá".into(),
            size: 14.0,
            color: BLACK,
        }],
    )
    .unwrap();
    assert!(latin.len() - doc.bytes().len() < 2_000);
}

#[test]
fn text_outside_the_embedded_font_is_refused() {
    let doc = open(blank(0));
    let op = Op::AddText {
        page: 0,
        at: Point { x: 20.0, y: 30.0 },
        text: "日本".into(),
        size: 14.0,
        color: BLACK,
    };
    assert_eq!(edit::build(&doc, &[op]), Err(EditError::Charset('日')));
}

#[test]
fn ink_signature_is_page_content() {
    let doc = open(blank(0));
    let r = rect(50.0, 50.0, 120.0, 60.0);
    let ink = Mark::Ink {
        strokes: vec![vec![
            Point { x: 0.0, y: 0.5 },
            Point { x: 0.5, y: 0.0 },
            Point { x: 1.0, y: 1.0 },
        ]],
        width: 2.0,
    };
    let out = edit::build(&doc, &[stamp(r, ink)]).unwrap();
    let edited = open(out);
    assert!(inked(&edited, r) > 100);
    assert_eq!(inked(&doc, r), 0);
    // Não é anotação (não some num "excluir anotação").
    assert!(edited.annotations(0).unwrap().is_empty());
}

#[test]
fn typed_signature_uses_the_script_font_and_stays_upright() {
    for rotate in [0, 90] {
        let doc = open(blank(rotate));
        let (w, h) = doc.page_size(0).unwrap();
        let r = rect(w / 2.0 - 60.0, h / 2.0 - 20.0, 120.0, 40.0);
        let out = edit::build(
            &doc,
            &[stamp(
                r,
                Mark::Typed {
                    text: "Ana Souza".into(),
                },
            )],
        )
        .unwrap();
        let edited = open(out.clone());
        assert!(inked(&edited, r) > 100, "giro {rotate}");
        let words = edited.text(0).unwrap().words;
        let ana = words.iter().find(|w| w.text == "Ana").expect("Ana");
        let souza = words.iter().find(|w| w.text == "Souza").expect("Souza");
        // De pé na tela: "Souza" à direita de "Ana", na mesma linha.
        assert!(souza.rect[0] > ana.rect[2] - 1.0, "giro {rotate}");
        assert!((souza.rect[1] - ana.rect[1]).abs() < 6.0, "giro {rotate}");
        let lo = lopdf::Document::load_mem(&out).unwrap();
        let script = lo.objects.values().any(|o| {
            o.as_dict().is_ok_and(|d| {
                d.get(b"BaseFont")
                    .and_then(|b| b.as_name())
                    .is_ok_and(|n| n.ends_with(b"+DancingScript-Regular"))
            })
        });
        assert!(script);
    }
}

#[test]
fn image_signature_keeps_transparency() {
    let doc = open(blank(0));
    // 4x4: metade esquerda vermelha opaca, direita transparente.
    let mut rgba = Vec::new();
    for _ in 0..4 {
        for x in 0..4 {
            rgba.extend_from_slice(if x < 2 {
                &[255, 0, 0, 255]
            } else {
                &[0, 0, 0, 0]
            });
        }
    }
    let r = rect(40.0, 40.0, 80.0, 80.0);
    let out = edit::build(
        &doc,
        &[stamp(
            r,
            Mark::Image {
                png: png(4, 4, &rgba),
            },
        )],
    )
    .unwrap();
    let edited = open(out);
    let p = edited.render(0, 1.0).unwrap();
    let at = |x: u32, y: u32| {
        let i = ((y * p.width + x) * 4) as usize;
        [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]]
    };
    let left = at(55, 80);
    let right = at(105, 80);
    assert!(left[0] > 200 && left[1] < 60, "{left:?}");
    assert!(right.iter().all(|&c| c > 240), "{right:?}");
}

#[test]
fn refuses_bad_signatures() {
    let doc = open(blank(0));
    let r = rect(10.0, 10.0, 50.0, 20.0);
    let huge = png(5000, 1, &vec![0; 5000 * 4]);
    let cases = [
        Mark::Image {
            png: "não é base64".into(),
        },
        Mark::Image { png: huge },
        Mark::Image { png: String::new() },
        Mark::Typed {
            text: String::new(),
        },
        Mark::Typed {
            text: "a".repeat(201),
        },
        Mark::Typed {
            text: "a\nb".into(),
        },
        Mark::Typed { text: "日".into() },
        Mark::Ink {
            strokes: vec![vec![Point { x: 1.5, y: 0.0 }]],
            width: 2.0,
        },
        Mark::Ink {
            strokes: vec![],
            width: 2.0,
        },
    ];
    for mark in cases {
        let what = format!("{mark:?}");
        assert!(
            edit::build(&doc, &[stamp(r, mark)]).is_err(),
            "{}",
            &what[..what.len().min(80)]
        );
    }
    // Cor fora do intervalo.
    let op = Op::Stamp {
        page: 0,
        rect: r,
        color: Rgb {
            r: 2.0,
            g: 0.0,
            b: 0.0,
        },
        mark: Mark::Typed { text: "a".into() },
    };
    assert!(edit::build(&doc, &[op]).is_err());
    let _ = RED;
}

#[test]
fn repeated_image_signature_is_one_object() {
    let doc = open(blank(0));
    let image = png(2, 2, &[0; 16]);
    let ops: Vec<Op> = (0..20)
        .map(|i| {
            stamp(
                rect(10.0, 5.0 + i as f32 * 9.0, 30.0, 8.0),
                Mark::Image { png: image.clone() },
            )
        })
        .collect();
    let out = edit::build(&doc, &ops).unwrap();
    let lo = lopdf::Document::load_mem(&out).unwrap();
    let images = lo
        .objects
        .values()
        .filter(|o| {
            o.as_stream().is_ok_and(|s| {
                s.dict.get(b"Subtype").and_then(|v| v.as_name()).ok() == Some(b"Image".as_slice())
                    && s.dict.get(b"ColorSpace").and_then(|v| v.as_name()).ok()
                        == Some(b"DeviceRGB".as_slice())
            })
        })
        .count();
    assert_eq!(images, 1);
}
