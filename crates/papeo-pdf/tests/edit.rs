//! Testes da edição (spec 37, tarefa 2) sobre arquivos montados em código.

mod common;

use common::{build, many_pages, obj, sample, stream};
use papeo_pdf::edit::{
    self, AnnotKind, Annotation, EditError, MarkupKind, Op, Point, Rect, Rgb, ShapeKind,
};
use papeo_pdf::Document;

const RED: Rgb = Rgb {
    r: 1.0,
    g: 0.0,
    b: 0.0,
};
const BLUE: Rgb = Rgb {
    r: 0.0,
    g: 0.0,
    b: 1.0,
};

fn open(bytes: Vec<u8>) -> Document {
    Document::open(bytes).expect("abre")
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn annotation(kind: AnnotKind) -> Annotation {
    Annotation {
        kind,
        color: RED,
        author: Some("Ygor".into()),
    }
}

fn add(page: usize, kind: AnnotKind) -> Op {
    Op::AddAnnotation {
        page,
        annotation: annotation(kind),
    }
}

/// Anotações da página, com o dicionário de cada uma.
fn annots(bytes: &[u8], page: usize) -> Vec<lopdf::Dictionary> {
    let doc = lopdf::Document::load_mem(bytes).unwrap();
    let id = *doc.get_pages().values().nth(page).unwrap();
    let page = doc.get_dictionary(id).unwrap();
    let Ok(list) = page.get(b"Annots") else {
        return vec![];
    };
    let list = match list {
        lopdf::Object::Reference(r) => doc.get_object(*r).unwrap().as_array().unwrap().clone(),
        other => other.as_array().unwrap().clone(),
    };
    list.iter()
        .map(|o| match o {
            lopdf::Object::Reference(r) => doc.get_dictionary(*r).unwrap().clone(),
            other => other.as_dict().unwrap().clone(),
        })
        .collect()
}

fn subtype(d: &lopdf::Dictionary) -> String {
    String::from_utf8_lossy(d.get(b"Subtype").unwrap().as_name().unwrap()).into_owned()
}

/// Pixels diferentes entre dois desenhos da página, dentro de `r` (tela, escala 1).
fn changed(a: &Document, b: &Document, page: usize, r: Rect) -> usize {
    let (ra, rb) = (a.render(page, 1.0).unwrap(), b.render(page, 1.0).unwrap());
    assert_eq!((ra.width, ra.height), (rb.width, rb.height));
    let mut n = 0;
    for y in r.y.max(0.0) as u32..((r.y + r.h) as u32).min(ra.height) {
        for x in r.x.max(0.0) as u32..((r.x + r.w) as u32).min(ra.width) {
            let i = ((y * ra.width + x) * 4) as usize;
            if ra.rgba[i..i + 4] != rb.rgba[i..i + 4] {
                n += 1;
            }
        }
    }
    n
}

fn pixel(doc: &Document, page: usize, x: u32, y: u32) -> [u8; 3] {
    let r = doc.render(page, 1.0).unwrap();
    let i = ((y * r.width + x) * 4) as usize;
    [r.rgba[i], r.rgba[i + 1], r.rgba[i + 2]]
}

// ---------- C1: incremental ----------

#[test]
fn incremental_keeps_the_original_bytes_and_pages() {
    let original = sample();
    let doc = open(original.clone());
    let out = edit::build(
        &doc,
        &[add(
            0,
            AnnotKind::Markup {
                kind: MarkupKind::Highlight,
                rects: vec![rect(20.0, 30.0, 120.0, 25.0)],
            },
        )],
    )
    .unwrap();
    assert!(out.len() > original.len());
    assert_eq!(&out[..original.len()], &original[..]);
    let edited = open(out.clone());
    assert_eq!(edited.page_count(), 3);
    // Os links e o sumário do original continuam lá.
    assert_eq!(annots(&out, 0).len(), 6);
    assert_eq!(edited.outline().len(), doc.outline().len());

    // Segunda edição sobre o arquivo já editado.
    let again = edit::build(&edited, &[Op::DeleteAnnotation { page: 0, index: 5 }]).unwrap();
    assert_eq!(&again[..out.len()], &out[..]);
    assert_eq!(annots(&again, 0).len(), 5);
}

#[test]
fn empty_list_returns_the_original() {
    let original = sample();
    assert_eq!(edit::build(&open(original.clone()), &[]).unwrap(), original);
}

#[test]
fn works_with_five_hundred_pages() {
    let doc = open(many_pages(500));
    let out = edit::build(
        &doc,
        &[
            add(
                499,
                AnnotKind::Note {
                    at: Point { x: 10.0, y: 10.0 },
                    text: "fim".into(),
                },
            ),
            Op::AddText {
                page: 0,
                at: Point { x: 50.0, y: 5.0 },
                text: "topo".into(),
                size: 10.0,
                color: BLUE,
            },
        ],
    )
    .unwrap();
    let edited = open(out);
    assert_eq!(edited.page_count(), 500);
    assert!(edited.page_plain_text(0).unwrap().contains("topo"));
}

// ---------- C2: cada tipo com aparência, desenhado ----------

#[test]
fn every_annotation_kind_has_an_appearance_and_is_drawn() {
    let doc = open(sample());
    let pt = |x, y| Point { x, y };
    let cases: Vec<(&str, AnnotKind, Rect)> = vec![
        (
            "Highlight",
            AnnotKind::Markup {
                kind: MarkupKind::Highlight,
                rects: vec![rect(20.0, 30.0, 120.0, 25.0)],
            },
            rect(20.0, 30.0, 120.0, 25.0),
        ),
        (
            "Underline",
            AnnotKind::Markup {
                kind: MarkupKind::Underline,
                rects: vec![rect(20.0, 90.0, 100.0, 14.0)],
            },
            rect(20.0, 90.0, 100.0, 14.0),
        ),
        (
            "StrikeOut",
            AnnotKind::Markup {
                kind: MarkupKind::StrikeOut,
                rects: vec![rect(20.0, 90.0, 100.0, 14.0)],
            },
            rect(20.0, 90.0, 100.0, 14.0),
        ),
        (
            "Squiggly",
            AnnotKind::Markup {
                kind: MarkupKind::Squiggly,
                rects: vec![rect(20.0, 90.0, 100.0, 14.0)],
            },
            rect(20.0, 90.0, 100.0, 14.0),
        ),
        (
            "Text",
            AnnotKind::Note {
                at: pt(150.0, 150.0),
                text: "Revisar esta parte".into(),
            },
            rect(150.0, 150.0, 18.0, 18.0),
        ),
        (
            "FreeText",
            AnnotKind::TextBox {
                rect: rect(10.0, 200.0, 150.0, 40.0),
                text: "Caixa de texto com acentuação".into(),
                size: 10.0,
                border: Some(1.0),
            },
            rect(10.0, 200.0, 150.0, 40.0),
        ),
        (
            "Ink",
            AnnotKind::Ink {
                strokes: vec![vec![pt(30.0, 250.0), pt(60.0, 270.0), pt(90.0, 250.0)]],
                width: 2.0,
            },
            rect(28.0, 248.0, 64.0, 24.0),
        ),
        (
            "Square",
            AnnotKind::Shape {
                kind: ShapeKind::Rectangle,
                rect: rect(100.0, 220.0, 60.0, 40.0),
                width: 2.0,
                fill: Some(BLUE),
            },
            rect(100.0, 220.0, 60.0, 40.0),
        ),
        (
            "Circle",
            AnnotKind::Shape {
                kind: ShapeKind::Ellipse,
                rect: rect(100.0, 220.0, 60.0, 40.0),
                width: 2.0,
                fill: None,
            },
            rect(100.0, 220.0, 60.0, 40.0),
        ),
        (
            "Line",
            AnnotKind::Line {
                from: pt(10.0, 290.0),
                to: pt(190.0, 280.0),
                width: 1.5,
                arrow: true,
            },
            rect(10.0, 270.0, 182.0, 25.0),
        ),
    ];
    for (name, kind, area) in cases {
        let out = edit::build(&doc, &[add(0, kind)]).unwrap();
        let list = annots(&out, 0);
        let new = list.last().unwrap();
        assert_eq!(subtype(new), name);
        let ap = new.get(b"AP").unwrap().as_dict().unwrap();
        assert!(
            ap.get(b"N").unwrap().as_reference().is_ok(),
            "{name}: /AP /N"
        );
        assert!(new.get(b"NM").is_ok(), "{name}: /NM");
        assert_eq!(
            new.get(b"T").unwrap().as_str().unwrap(),
            b"Ygor",
            "{name}: autor"
        );
        let n = changed(&doc, &open(out), 0, area);
        assert!(n > 20, "{name}: só {n} pixels mudaram");
    }
}

#[test]
fn author_is_left_out_when_empty() {
    let doc = open(sample());
    let mut a = annotation(AnnotKind::Note {
        at: Point { x: 5.0, y: 5.0 },
        text: "x".into(),
    });
    a.author = Some("  ".into());
    let out = edit::build(
        &doc,
        &[Op::AddAnnotation {
            page: 2,
            annotation: a,
        }],
    )
    .unwrap();
    assert!(annots(&out, 2)[0].get(b"T").is_err());
}

#[test]
fn text_box_on_rotated_page_stays_upright() {
    // Página 1: 300x200 com /Rotate 90, aparece com 200x300 na tela.
    let doc = open(sample());
    assert_eq!(doc.page_size(1).unwrap(), (200.0, 300.0));
    let area = rect(20.0, 100.0, 160.0, 40.0);
    let out = edit::build(
        &doc,
        &[add(
            1,
            AnnotKind::TextBox {
                rect: area,
                text: "De pe".into(),
                size: 20.0,
                border: None,
            },
        )],
    )
    .unwrap();
    let edited = open(out.clone());
    assert!(changed(&doc, &edited, 1, area) > 20);
    // A aparência ganha a rotação que a deixa de pé.
    let doc_l = lopdf::Document::load_mem(&out).unwrap();
    let ap = annots(&out, 1)
        .last()
        .unwrap()
        .get(b"AP")
        .unwrap()
        .as_dict()
        .unwrap()
        .clone();
    let form = doc_l
        .get_object(ap.get(b"N").unwrap().as_reference().unwrap())
        .unwrap();
    let m = form
        .as_stream()
        .unwrap()
        .dict
        .get(b"Matrix")
        .unwrap()
        .as_array()
        .unwrap();
    let m: Vec<f32> = m.iter().map(|v| v.as_float().unwrap()).collect();
    // /Rotate 90: a direita da tela é o "para cima" do PDF e o "para cima"
    // da tela é a esquerda do PDF.
    let want = [0.0, 1.0, -1.0, 0.0, 0.0, 0.0];
    assert!(
        m.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6),
        "matriz {m:?}"
    );
}

/// Página única com o dicionário de página `extra` e o conteúdo `content`.
fn one_page(extra: &str, content: &str) -> Vec<u8> {
    build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                &format!("<< /Type /Page /Parent 2 0 R /Contents 4 0 R {extra} >>"),
            ),
            stream(4, content),
        ],
        "",
    )
}

fn word_rect(doc: &Document, page: usize, word: &str) -> [f32; 4] {
    doc.text(page)
        .unwrap()
        .words
        .into_iter()
        .find(|w| w.text == word)
        .unwrap_or_else(|| panic!("{word} não encontrada"))
        .rect
}

#[test]
fn added_text_lands_upright_on_every_rotation_and_shifted_crop_box() {
    let cases = [
        "/MediaBox [0 0 300 200] /Rotate 180",
        "/MediaBox [0 0 300 200] /Rotate 270",
        "/MediaBox [0 0 400 400] /CropBox [50 100 350 300]",
        "/MediaBox [0 0 400 400] /CropBox [50 100 350 300] /Rotate 90",
    ];
    for extra in cases {
        let doc = open(one_page(extra, ""));
        let out = edit::build(
            &doc,
            &[
                Op::AddText {
                    page: 0,
                    at: Point { x: 30.0, y: 40.0 },
                    text: "Horizontal".into(),
                    size: 14.0,
                    color: BLUE,
                },
                Op::Cover {
                    page: 0,
                    rect: rect(100.0, 120.0, 20.0, 20.0),
                    color: RED,
                },
            ],
        )
        .unwrap();
        let edited = open(out);
        let r = word_rect(&edited, 0, "Horizontal");
        assert!((r[0] - 30.0).abs() < 1.5, "{extra}: x {r:?}");
        assert!(r[1] > 38.0 && r[3] < 58.0, "{extra}: y {r:?}");
        assert!(r[2] - r[0] > (r[3] - r[1]) * 2.0, "{extra}: deitada {r:?}");
        assert_eq!(pixel(&edited, 0, 110, 130), [255, 0, 0], "{extra}: cobrir");
    }
}

#[test]
fn handles_indirect_annots_inherited_resources_and_content_arrays() {
    let pdf = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(
                2,
                "<< /Type /Pages /Kids [3 0 R] /Count 1 /Resources 8 0 R \
                 /MediaBox [0 0 200 200] >>",
            ),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Annots 7 0 R >>",
            ),
            obj(4, "[5 0 R 6 0 R]"),
            stream(5, "BT /F1 12 Tf 20 150 Td (Primeiro) Tj ET"),
            stream(6, "BT /F1 12 Tf 20 120 Td (Segundo) Tj ET"),
            obj(7, "[9 0 R]"),
            obj(8, "<< /Font << /F1 10 0 R /PapeoHelv 10 0 R >> >>"),
            obj(
                9,
                "<< /Type /Annot /Subtype /Text /Rect [0 0 10 10] /Contents (a) >>",
            ),
            obj(
                10,
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
            ),
        ],
        "",
    );
    let doc = open(pdf);
    let ops = [
        add(
            0,
            AnnotKind::Note {
                at: Point { x: 50.0, y: 50.0 },
                text: "nova".into(),
            },
        ),
        Op::AddText {
            page: 0,
            at: Point { x: 20.0, y: 150.0 },
            text: "Terceiro /PapeoHelv 12 Tf".into(),
            size: 12.0,
            color: BLUE,
        },
    ];
    let out = edit::build(&doc, &ops).unwrap();
    assert_eq!(annots(&out, 0).len(), 2);
    let edited = open(out.clone());
    let text = edited.page_plain_text(0).unwrap();
    for w in ["Primeiro", "Segundo", "Terceiro", "/PapeoHelv 12 Tf"] {
        assert!(text.contains(w), "{w} em {text:?}");
    }
    // A página já tinha um recurso com o nome do Papeo: o nosso ganha outro.
    let l = lopdf::Document::load_mem(&out).unwrap();
    let page = l
        .get_dictionary(*l.get_pages().values().next().unwrap())
        .unwrap();
    let fonts = page
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"Font")
        .unwrap()
        .as_dict()
        .unwrap();
    assert!(fonts.has(b"F1") && fonts.has(b"PapeoHelv") && fonts.has(b"PapeoHelv2"));

    // Segunda gravação de texto sobre o arquivo já editado.
    let again = edit::build(
        &edited,
        &[Op::AddText {
            page: 0,
            at: Point { x: 20.0, y: 20.0 },
            text: "Quarto".into(),
            size: 12.0,
            color: BLUE,
        }],
    )
    .unwrap();
    let text = open(again).page_plain_text(0).unwrap();
    assert!(
        text.contains("Terceiro") && text.contains("Quarto"),
        "{text:?}"
    );
}

#[test]
fn closes_saves_left_open_after_a_transform() {
    // `cm` antes de um `q` sem `Q`: só fechar o nosso `q` não bastaria.
    let doc = open(one_page(
        "/MediaBox [0 0 200 200]",
        "3 0 0 3 0 0 cm q 0 1 0 rg",
    ));
    let out = edit::build(
        &doc,
        &[Op::Cover {
            page: 0,
            rect: rect(10.0, 10.0, 20.0, 20.0),
            color: RED,
        }],
    )
    .unwrap();
    let edited = open(out);
    assert_eq!(pixel(&edited, 0, 20, 20), [255, 0, 0]);
    assert_eq!(pixel(&edited, 0, 100, 100), [255, 255, 255]);
}

#[test]
fn refuses_rebuilt_cross_reference_and_repeated_pages() {
    // `startxref` apontando para o lugar errado: o leitor repara, a
    // atualização incremental não teria tabela anterior válida.
    let mut pdf = one_page("/MediaBox [0 0 200 200]", "");
    let at = pdf.windows(9).rposition(|w| w == b"startxref").unwrap() + 10;
    let end = at + pdf[at..].iter().position(|&b| b == b'\n').unwrap();
    pdf.splice(at..end, b"17".iter().copied());
    let doc = open(pdf);
    let op = Op::Cover {
        page: 0,
        rect: rect(1.0, 1.0, 5.0, 5.0),
        color: RED,
    };
    assert_eq!(
        edit::build(&doc, std::slice::from_ref(&op)),
        Err(EditError::Unsupported)
    );

    // A mesma página duas vezes na árvore.
    let pdf = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R 3 0 R] /Count 2 >>"),
            obj(3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>"),
        ],
        "",
    );
    if let Ok(doc) = Document::open(pdf) {
        assert_eq!(edit::build(&doc, &[op]), Err(EditError::Unsupported));
    }
}

#[test]
fn refuses_out_of_page_points_and_budgets() {
    let doc = open(sample());
    let bad = |op: Op| edit::build(&doc, &[op]).unwrap_err();
    // Página 0 tem 200x300; a margem é de 72 pontos.
    assert!(matches!(
        bad(add(
            0,
            AnnotKind::Line {
                from: Point { x: 0.0, y: 0.0 },
                to: Point { x: 300.0, y: 10.0 },
                width: 1.0,
                arrow: false
            }
        )),
        EditError::Invalid(_)
    ));
    assert!(matches!(
        bad(add(
            0,
            AnnotKind::Note {
                at: Point {
                    x: f32::INFINITY,
                    y: 0.0
                },
                text: "x".into()
            }
        )),
        EditError::Invalid(_)
    ));
    assert!(matches!(
        bad(add(
            0,
            AnnotKind::Markup {
                kind: MarkupKind::Squiggly,
                rects: vec![rect(0.0, 0.0, 100_000.0, 0.1)]
            }
        )),
        EditError::Invalid(_)
    ));
    assert!(matches!(
        bad(add(
            0,
            AnnotKind::TextBox {
                rect: rect(0.0, 0.0, 50.0, 20.0),
                text: "a".into(),
                size: 10.0,
                border: Some(500.0)
            }
        )),
        EditError::Invalid(_)
    ));
    assert!(matches!(
        bad(add(
            0,
            AnnotKind::Markup {
                kind: MarkupKind::Highlight,
                rects: vec![rect(0.0, 0.0, 1.0, 1.0); edit::MAX_RECTS + 1]
            }
        )),
        EditError::Invalid(_)
    ));
    // O orçamento vale para a lista inteira, não para cada operação.
    let stroke = vec![Point { x: 1.0, y: 1.0 }; 1_000];
    let many: Vec<Op> = (0..=edit::MAX_POINTS / 1_000)
        .map(|_| {
            add(
                0,
                AnnotKind::Ink {
                    strokes: vec![stroke.clone()],
                    width: 1.0,
                },
            )
        })
        .collect();
    assert!(matches!(
        edit::build(&doc, &many),
        Err(EditError::Invalid(_))
    ));
    let texts: Vec<Op> = (0..=edit::MAX_TOTAL_TEXT / edit::MAX_TEXT)
        .map(|_| Op::AddText {
            page: 0,
            at: Point { x: 1.0, y: 1.0 },
            text: "a".repeat(edit::MAX_TEXT),
            size: 10.0,
            color: RED,
        })
        .collect();
    assert!(matches!(
        edit::build(&doc, &texts),
        Err(EditError::Invalid(_))
    ));
}

#[test]
fn deleting_removes_the_popup_at_once_so_later_indexes_match_the_result() {
    // Nota (0) com balão (1) e uma segunda nota (2): excluir a 0 tira o
    // balão junto, e a segunda nota passa a ser a 0 (como o resultado lista).
    let pdf = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [5 0 R 6 0 R 7 0 R] >>",
            ),
            obj(
                5,
                "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /Popup 6 0 R >>",
            ),
            obj(
                6,
                "<< /Type /Annot /Subtype /Popup /Rect [40 40 140 100] /Parent 5 0 R >>",
            ),
            obj(7, "<< /Type /Annot /Subtype /Text /Rect [50 50 70 70] >>"),
        ],
        "",
    );
    let doc = open(pdf);
    let out = edit::build(
        &doc,
        &[
            Op::DeleteAnnotation { page: 0, index: 0 },
            Op::DeleteAnnotation { page: 0, index: 0 },
        ],
    )
    .unwrap();
    assert!(annots(&out, 0).is_empty());
    // O índice 1 já não existe depois da primeira exclusão.
    let err = edit::build(
        &doc,
        &[
            Op::DeleteAnnotation { page: 0, index: 0 },
            Op::DeleteAnnotation { page: 0, index: 1 },
        ],
    )
    .unwrap_err();
    assert!(
        matches!(err, EditError::AnnotationOutOfRange { .. }),
        "{err:?}"
    );
}

// ---------- C3: excluir e trocar ----------

#[test]
fn deletes_and_replaces_existing_annotations() {
    let doc = open(sample());
    // Índice 3 é a nota (/Text) do original.
    let out = edit::build(&doc, &[Op::DeleteAnnotation { page: 0, index: 3 }]).unwrap();
    let list = annots(&out, 0);
    assert_eq!(list.len(), 4);
    assert!(list.iter().all(|d| subtype(d) == "Link"));

    let out = edit::build(
        &doc,
        &[Op::ReplaceAnnotation {
            page: 0,
            index: 3,
            annotation: annotation(AnnotKind::Note {
                at: Point { x: 30.0, y: 30.0 },
                text: "nova".into(),
            }),
        }],
    )
    .unwrap();
    let list = annots(&out, 0);
    assert_eq!(list.len(), 5);
    assert!(list[3].get(b"AP").is_ok());

    // Excluir todas tira o /Annots.
    let all: Vec<Op> = (0..5)
        .map(|_| Op::DeleteAnnotation { page: 0, index: 0 })
        .collect();
    let out = edit::build(&doc, &all).unwrap();
    assert!(annots(&out, 0).is_empty());

    assert_eq!(
        edit::build(&doc, &[Op::DeleteAnnotation { page: 2, index: 0 }]),
        Err(EditError::AnnotationOutOfRange { page: 2, index: 0 })
    );
}

#[test]
fn removing_an_annotation_removes_its_popup_and_keeps_form_fields() {
    let pdf = build(
        &[
            obj(
                1,
                "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [7 0 R] >> >>",
            ),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R \
                 /Annots [5 0 R 6 0 R 7 0 R] >>",
            ),
            stream(4, "0 0 1 rg 10 10 20 20 re f"),
            obj(
                5,
                "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /Contents (a) /Popup 6 0 R >>",
            ),
            obj(
                6,
                "<< /Type /Annot /Subtype /Popup /Rect [40 40 140 100] /Parent 5 0 R >>",
            ),
            obj(
                7,
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (nome) /Rect [10 150 100 170] >>",
            ),
        ],
        "",
    );
    let doc = open(pdf);
    let out = edit::build(&doc, &[Op::DeleteAnnotation { page: 0, index: 0 }]).unwrap();
    let list = annots(&out, 0);
    assert_eq!(list.len(), 1);
    assert_eq!(subtype(&list[0]), "Widget");
    assert_eq!(
        edit::build(&doc, &[Op::DeleteAnnotation { page: 0, index: 2 }]),
        Err(EditError::FormField { page: 0, index: 2 })
    );
}

// ---------- C4: texto adicionado ----------

#[test]
fn added_text_is_extracted_where_it_was_placed() {
    let doc = open(sample());
    let out = edit::build(
        &doc,
        &[Op::AddText {
            page: 2,
            at: Point { x: 20.0, y: 40.0 },
            text: "Papeo escreveu\nSegunda linha ç".into(),
            size: 12.0,
            color: BLUE,
        }],
    )
    .unwrap();
    let edited = open(out);
    let text = edited.text(2).unwrap();
    let w = text
        .words
        .iter()
        .find(|w| w.text == "Papeo")
        .expect("palavra");
    assert!((w.rect[0] - 20.0).abs() < 1.5, "x {:?}", w.rect);
    assert!(w.rect[1] > 38.0 && w.rect[3] < 56.0, "y {:?}", w.rect);
    let second = text.words.iter().find(|w| w.text == "Segunda").unwrap();
    assert!(second.rect[1] > w.rect[1] + 10.0);
    assert!(edited.page_plain_text(2).unwrap().contains("linha ç"));
    // O texto original continua.
    assert!(edited.page_plain_text(2).unwrap().contains("doce"));
}

#[test]
fn added_text_on_a_rotated_page_reads_upright() {
    let doc = open(sample());
    let out = edit::build(
        &doc,
        &[Op::AddText {
            page: 1,
            at: Point { x: 30.0, y: 50.0 },
            text: "Horizontal".into(),
            size: 14.0,
            color: BLUE,
        }],
    )
    .unwrap();
    let edited = open(out);
    let w = edited
        .text(1)
        .unwrap()
        .words
        .into_iter()
        .find(|w| w.text == "Horizontal")
        .expect("palavra");
    let (width, height) = (w.rect[2] - w.rect[0], w.rect[3] - w.rect[1]);
    assert!(width > height * 2.0, "deitada: {:?}", w.rect);
    assert!((w.rect[0] - 30.0).abs() < 1.5, "{:?}", w.rect);
}

#[test]
fn added_text_survives_unbalanced_original_content() {
    // Conteúdo original com `q` sem `Q` e uma escala: o nosso fica igual.
    let pdf = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R >>",
            ),
            stream(4, "q 3 0 0 3 0 0 cm 0 1 0 rg"),
        ],
        "",
    );
    let doc = open(pdf);
    let out = edit::build(
        &doc,
        &[Op::Cover {
            page: 0,
            rect: rect(10.0, 10.0, 20.0, 20.0),
            color: RED,
        }],
    )
    .unwrap();
    let edited = open(out);
    assert_eq!(pixel(&edited, 0, 20, 20), [255, 0, 0]);
    assert_eq!(pixel(&edited, 0, 100, 100), [255, 255, 255]);
}

// ---------- C5: cobrir ----------

#[test]
fn cover_paints_the_area() {
    let doc = open(sample());
    let out = edit::build(
        &doc,
        &[Op::Cover {
            page: 0,
            rect: rect(20.0, 40.0, 150.0, 30.0),
            color: Rgb {
                r: 1.0,
                g: 1.0,
                b: 1.0,
            },
        }],
    )
    .unwrap();
    let edited = open(out);
    // "Hello World" em 24 pt ficava ali; agora a área é branca.
    let r = edited.render(0, 1.0).unwrap();
    for y in 42..68 {
        for x in 22..168 {
            let i = ((y * r.width + x) * 4) as usize;
            assert_eq!(&r.rgba[i..i + 3], &[255, 255, 255], "({x}, {y})");
        }
    }
    // O texto continua no arquivo (não é tarja de sigilo).
    assert!(edited.page_plain_text(0).unwrap().contains("Hello"));
}

// ---------- C6: recusas ----------

#[test]
fn refuses_invalid_operations() {
    let doc = open(sample());
    let bad = |op: Op| edit::build(&doc, &[op]).unwrap_err();
    assert_eq!(
        bad(Op::Cover {
            page: 3,
            rect: rect(0.0, 0.0, 1.0, 1.0),
            color: RED
        }),
        EditError::PageOutOfRange(3)
    );
    assert!(matches!(
        bad(Op::Cover {
            page: 0,
            rect: rect(f32::NAN, 0.0, 1.0, 1.0),
            color: RED
        }),
        EditError::Invalid(_)
    ));
    assert!(matches!(
        bad(Op::Cover {
            page: 0,
            rect: rect(0.0, 0.0, 0.0, 1.0),
            color: RED
        }),
        EditError::Invalid(_)
    ));
    assert!(matches!(
        bad(Op::Cover {
            page: 0,
            rect: rect(0.0, 0.0, 1.0, 1.0),
            color: Rgb {
                r: 2.0,
                g: 0.0,
                b: 0.0
            }
        }),
        EditError::Invalid(_)
    ));
    assert!(matches!(
        bad(Op::AddText {
            page: 0,
            at: Point { x: 1.0, y: 1.0 },
            text: "x".repeat(edit::MAX_TEXT + 1),
            size: 10.0,
            color: RED
        }),
        EditError::Invalid(_)
    ));
    assert!(matches!(
        bad(Op::AddText {
            page: 0,
            at: Point { x: 1.0, y: 1.0 },
            text: "a".into(),
            size: 0.0,
            color: RED
        }),
        EditError::Invalid(_)
    ));
    assert_eq!(
        bad(Op::AddText {
            page: 0,
            at: Point { x: 1.0, y: 1.0 },
            text: "日本".into(),
            size: 10.0,
            color: RED
        }),
        EditError::Charset('日')
    );
    assert_eq!(
        bad(add(
            0,
            AnnotKind::TextBox {
                rect: rect(0.0, 0.0, 50.0, 20.0),
                text: "Привет".into(),
                size: 10.0,
                border: None
            }
        )),
        EditError::Charset('П')
    );
    assert!(matches!(
        bad(add(
            0,
            AnnotKind::Ink {
                strokes: vec![],
                width: 1.0
            }
        )),
        EditError::Invalid(_)
    ));
    assert!(matches!(
        bad(add(
            0,
            AnnotKind::Line {
                from: Point { x: 0.0, y: 0.0 },
                to: Point { x: 1.0, y: 1.0 },
                width: 0.0,
                arrow: false
            }
        )),
        EditError::Invalid(_)
    ));
    let many = vec![Op::DeleteAnnotation { page: 0, index: 0 }; edit::MAX_OPS + 1];
    assert!(matches!(
        edit::build(&doc, &many),
        Err(EditError::Invalid(_))
    ));
}

#[test]
fn edits_the_owner_password_fixture_keeping_its_protection() {
    // Cifrado com senha de dono e sem senha de abertura (AES-128, gerado pelo
    // qpdf): o editor aceita o que o `/P` permite e grava cifrado (spec 46
    // R5, R10, R11).
    let pdf = include_bytes!("fixtures/owner-password.pdf").to_vec();
    let doc = Document::open(pdf.clone()).expect("o leitor abre sem senha");
    let ops = [Op::Cover {
        page: 0,
        rect: rect(0.0, 0.0, 10.0, 10.0),
        color: RED,
    }];
    if !doc.allows(papeo_pdf::Perm::Modify) {
        assert_eq!(
            edit::build(&doc, &ops).unwrap_err(),
            EditError::Permission(papeo_pdf::Perm::Modify)
        );
        return;
    }
    let out = edit::build(&doc, &ops).unwrap();
    assert!(out.starts_with(&pdf));
    let again = Document::open(out).unwrap();
    assert_eq!(again.protection().unwrap().algorithm, "aes-128");
}

#[test]
fn edits_pages_whose_annotation_list_has_entries_that_do_not_resolve() {
    // `/Annots` com uma referência a objeto inexistente e um número: o
    // leitor pode contar menos entradas que a lista bruta.
    let pdf = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] \
                 /Annots [5 0 R 99 0 R 7 6 0 R] >>",
            ),
            obj(5, "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] >>"),
            obj(6, "<< /Type /Annot /Subtype /Text /Rect [50 50 70 70] >>"),
        ],
        "",
    );
    let doc = open(pdf);
    let note = add(
        0,
        AnnotKind::Note {
            at: Point { x: 100.0, y: 100.0 },
            text: "nova".into(),
        },
    );
    let out = edit::build(&doc, std::slice::from_ref(&note)).unwrap();
    let edited = open(out);
    let again = edit::build(&edited, &[note, Op::DeleteAnnotation { page: 0, index: 0 }]).unwrap();
    open(again);
}

#[test]
fn operations_round_trip_as_json() {
    let json = r#"[
        {"op":"addAnnotation","page":0,"annotation":{"kind":{"type":"markup","kind":"squiggly","rects":[{"x":1,"y":2,"w":3,"h":4}]},"color":{"r":1,"g":0,"b":0}}},
        {"op":"addAnnotation","page":0,"annotation":{"kind":{"type":"textBox","rect":{"x":1,"y":2,"w":30,"h":40},"text":"oi","size":10,"border":null},"color":{"r":0,"g":0,"b":1},"author":"Ana"}},
        {"op":"deleteAnnotation","page":1,"index":2},
        {"op":"addText","page":0,"at":{"x":5,"y":6},"text":"t","size":12,"color":{"r":0,"g":0,"b":0}},
        {"op":"cover","page":0,"rect":{"x":1,"y":1,"w":2,"h":2},"color":{"r":1,"g":1,"b":1}}
    ]"#;
    let ops: Vec<Op> = serde_json::from_str(json).unwrap();
    assert_eq!(ops.len(), 5);
    assert!(matches!(
        &ops[0],
        Op::AddAnnotation {
            annotation: Annotation {
                kind: AnnotKind::Markup {
                    kind: MarkupKind::Squiggly,
                    ..
                },
                author: None,
                ..
            },
            ..
        }
    ));
    let back: Vec<Op> = serde_json::from_str(&serde_json::to_string(&ops).unwrap()).unwrap();
    assert_eq!(back, ops);
    assert!(serde_json::from_str::<Op>(r#"{"op":"formatDisk"}"#).is_err());
}

#[test]
fn signed_documents_are_flagged() {
    assert!(!open(sample()).is_signed());
    let pdf = build(
        &[
            obj(
                1,
                "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [] /SigFlags 3 >> >>",
            ),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>"),
        ],
        "",
    );
    assert!(open(pdf).is_signed());
}
