//! Leitura das anotações (spec 37 R11, R13): o que o Papeo grava volta no
//! mesmo formato das operações, na tela, em páginas giradas também.

mod common;

use common::{build, obj, sample};
use papeo_pdf::edit::{self, AnnotKind, Annotation, MarkupKind, Op, Point, Rect, Rgb, ShapeKind};
use papeo_pdf::Document;
use serde_json::Value;

const RED: Rgb = Rgb {
    r: 1.0,
    g: 0.0,
    b: 0.0,
};

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn pt(x: f32, y: f32) -> Point {
    Point { x, y }
}

/// Iguais a menos de 0,01 em cada número.
fn close(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() < 0.01
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| close(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| close(v, w)))
        }
        _ => a == b,
    }
}

fn kinds() -> Vec<AnnotKind> {
    vec![
        AnnotKind::Markup {
            kind: MarkupKind::Highlight,
            rects: vec![rect(20.0, 30.0, 120.0, 25.0), rect(20.0, 60.0, 80.0, 25.0)],
        },
        AnnotKind::Markup {
            kind: MarkupKind::Squiggly,
            rects: vec![rect(20.0, 90.0, 100.0, 14.0)],
        },
        AnnotKind::Note {
            at: pt(150.0, 150.0),
            text: "Revisar\nesta parte".into(),
        },
        AnnotKind::TextBox {
            rect: rect(20.0, 100.0, 160.0, 40.0),
            text: "Caixa".into(),
            size: 14.0,
            border: Some(1.5),
        },
        AnnotKind::TextBox {
            rect: rect(20.0, 160.0, 100.0, 30.0),
            text: "Sem borda".into(),
            size: 10.0,
            border: None,
        },
        AnnotKind::Ink {
            strokes: vec![
                vec![pt(30.0, 30.0), pt(60.0, 50.0), pt(90.0, 40.0)],
                vec![pt(40.0, 80.0)],
            ],
            width: 2.0,
        },
        AnnotKind::Shape {
            kind: ShapeKind::Rectangle,
            rect: rect(40.0, 40.0, 80.0, 50.0),
            width: 3.0,
            fill: Some(Rgb {
                r: 0.0,
                g: 1.0,
                b: 0.0,
            }),
        },
        AnnotKind::Shape {
            kind: ShapeKind::Ellipse,
            rect: rect(40.0, 40.0, 80.0, 50.0),
            width: 1.0,
            fill: None,
        },
        AnnotKind::Line {
            from: pt(20.0, 20.0),
            to: pt(150.0, 120.0),
            width: 2.0,
            arrow: true,
        },
        AnnotKind::Line {
            from: pt(20.0, 200.0),
            to: pt(150.0, 200.0),
            width: 1.0,
            arrow: false,
        },
    ]
}

#[test]
fn what_papeo_writes_reads_back_as_the_same_operation() {
    let doc = Document::open(sample()).unwrap();
    // Página 0 sem rotação; página 1 com /Rotate 90.
    for page in [0, 1] {
        let before = doc.annotations(page).unwrap().len();
        let ops: Vec<Op> = kinds()
            .into_iter()
            .map(|kind| Op::AddAnnotation {
                page,
                annotation: Annotation {
                    kind,
                    color: RED,
                    author: Some("Ana".into()),
                },
            })
            .collect();
        let edited = Document::open(edit::build(&doc, &ops).unwrap()).unwrap();
        let read = edited.annotations(page).unwrap();
        assert_eq!(read.len(), before + ops.len(), "página {page}");
        for (got, want) in read[before..].iter().zip(kinds()) {
            let (g, w) = (
                serde_json::to_value(&got.kind).unwrap(),
                serde_json::to_value(Some(&want)).unwrap(),
            );
            assert!(close(&g, &w), "página {page}: {g} ≠ {w}");
            assert_eq!(got.author, "Ana");
            assert!(close(
                &serde_json::to_value(got.color).unwrap(),
                &serde_json::to_value(Some(RED)).unwrap()
            ));
            if let AnnotKind::Note { text, .. } = &want {
                assert_eq!(&got.text, text);
            }
        }
    }
}

#[test]
fn index_is_the_raw_position_and_unknown_kinds_can_only_be_deleted() {
    // Referência que não resolve, número solto, link e balão contam na
    // posição mas não aparecem; o carimbo aparece sem `kind`.
    let pdf = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] \
                 /Annots [5 0 R 99 0 R 7 6 0 R 8 0 R 9 0 R] >>",
            ),
            obj(
                5,
                "<< /Type /Annot /Subtype /Text /Rect [10 170 30 190] \
                 /Contents (oi) /T (Bia) /C [0 0 1] >>",
            ),
            obj(
                6,
                "<< /Type /Annot /Subtype /Stamp /Rect [50 50 120 80] /C [0.5] >>",
            ),
            obj(8, "<< /Type /Annot /Subtype /Link /Rect [0 0 10 10] >>"),
            obj(9, "<< /Type /Annot /Subtype /Popup /Rect [0 0 10 10] >>"),
        ],
        "",
    );
    let doc = Document::open(pdf).unwrap();
    let list = doc.annotations(0).unwrap();
    assert_eq!(list.iter().map(|a| a.index).collect::<Vec<_>>(), [0, 3]);
    let note = &list[0];
    assert_eq!((note.subtype.as_str(), note.text.as_str()), ("Text", "oi"));
    assert_eq!(note.author, "Bia");
    // Origem no topo: o canto de cima do retângulo [10 170 30 190].
    assert_eq!(note.rect, [10.0, 10.0, 30.0, 30.0]);
    assert!(matches!(note.kind, Some(AnnotKind::Note { at, .. }) if at == pt(10.0, 10.0)));
    let stamp = &list[1];
    assert_eq!(stamp.subtype, "Stamp");
    assert!(stamp.kind.is_none());
    assert_eq!(stamp.color.map(|c| c.g), Some(0.5));
    // Excluir pela posição lida tira o carimbo.
    let out = edit::build(&doc, &[Op::DeleteAnnotation { page: 0, index: 3 }]).unwrap();
    let after = Document::open(out).unwrap().annotations(0).unwrap();
    assert_eq!(
        after.iter().map(|a| a.subtype.as_str()).collect::<Vec<_>>(),
        ["Text"]
    );
}

#[test]
fn malformed_entries_are_skipped_or_left_without_kind() {
    let pdf = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] \
                 /Annots [<< /Subtype /Highlight /Rect [0 0 10 10] /QuadPoints [1 2 3] >> \
                 << /Subtype /Ink /Rect [0 0 10 10] /InkList [] >> \
                 << /Subtype /Line /Rect [0 0 10 10] /L [1 2] >> \
                 << /Subtype /Square >> \
                 << /Rect [0 0 10 10] >>] >>",
            ),
        ],
        "",
    );
    let list = Document::open(pdf).unwrap().annotations(0).unwrap();
    // Sem /Rect ou sem /Subtype não aparecem; os outros, só para excluir.
    assert_eq!(list.len(), 3);
    assert!(list.iter().all(|a| a.kind.is_none()));
}

fn ink_page(ink_list: &str) -> Vec<u8> {
    build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                &format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] \
                     /Annots [<< /Subtype /Ink /Rect [0 0 100 100] /InkList {ink_list} >>] >>"
                ),
            ),
        ],
        "",
    )
}

#[test]
fn ink_ignores_empty_strokes_and_caps_the_number_of_strokes() {
    // Traços vazios são ignorados; o que sobra continua editável.
    let pdf = ink_page("[[] [10 10 20 20] []]");
    let list = Document::open(pdf).unwrap().annotations(0).unwrap();
    match &list[0].kind {
        Some(AnnotKind::Ink { strokes, .. }) => {
            assert_eq!(strokes.len(), 1);
            assert_eq!(strokes[0].len(), 2);
        }
        other => panic!("esperava tinta, veio {other:?}"),
    }
    // Só traços vazios: sem o que desenhar, só excluir.
    let list = Document::open(ink_page("[[] []]"))
        .unwrap()
        .annotations(0)
        .unwrap();
    assert!(list[0].kind.is_none());
    // Traços demais (mesmo vazios, que não gastam pontos): só excluir.
    for stroke in ["[]", "[1 2]"] {
        let many = format!("[{}]", stroke.repeat(5_000));
        let list = Document::open(ink_page(&many))
            .unwrap()
            .annotations(0)
            .unwrap();
        assert!(list[0].kind.is_none(), "traço {stroke}");
    }
}

/// Anotação com balão antes de outra: `[A (Text, /Popup P), P, B]`.
fn with_popup() -> Vec<u8> {
    build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [5 0 R 6 0 R 7 0 R] >>",
            ),
            obj(
                5,
                "<< /Type /Annot /Subtype /Text /Rect [10 170 28 188] /Contents (A) /Popup 6 0 R >>",
            ),
            obj(6, "<< /Type /Annot /Subtype /Popup /Rect [30 100 130 160] /Parent 5 0 R >>"),
            obj(7, "<< /Type /Annot /Subtype /Square /Rect [50 50 90 80] /C [0 0 1] /BS << /W 2 >> >>"),
        ],
        "",
    )
}

#[test]
fn indexes_read_after_each_operation_stay_valid_with_popups() {
    let doc = Document::open(with_popup()).unwrap();
    // Excluir A tira o balão junto, na hora: B passa a ser o índice 0, e é
    // esse o índice que a interface lê no resultado.
    let ops = vec![Op::DeleteAnnotation { page: 0, index: 0 }];
    let shown = Document::open(edit::build(&doc, &ops).unwrap()).unwrap();
    let list = shown.annotations(0).unwrap();
    assert_eq!(
        list.iter()
            .map(|a| (a.index, a.subtype.as_str()))
            .collect::<Vec<_>>(),
        [(0, "Square")]
    );
    // A próxima operação usa o índice lido e, refeita a lista inteira desde o
    // original, pega a mesma anotação.
    let b = list[0].clone();
    let moved = match b.kind.clone().unwrap() {
        AnnotKind::Shape {
            kind,
            rect,
            width,
            fill,
        } => AnnotKind::Shape {
            kind,
            rect: Rect {
                x: rect.x + 30.0,
                ..rect
            },
            width,
            fill,
        },
        other => panic!("{other:?}"),
    };
    let mut ops2 = ops.clone();
    ops2.push(Op::ReplaceAnnotation {
        page: 0,
        index: b.index,
        annotation: Annotation {
            kind: moved,
            color: b.color.unwrap(),
            author: None,
        },
    });
    let after = Document::open(edit::build(&doc, &ops2).unwrap())
        .unwrap()
        .annotations(0)
        .unwrap();
    assert_eq!(after.len(), 1, "{after:?}");
    assert_eq!(after[0].rect[0], b.rect[0] + 30.0);
    // Excluir de novo pelo índice lido não sobra nada.
    let mut ops3 = ops.clone();
    ops3.push(Op::DeleteAnnotation {
        page: 0,
        index: b.index,
    });
    let empty = Document::open(edit::build(&doc, &ops3).unwrap())
        .unwrap()
        .annotations(0)
        .unwrap();
    assert!(empty.is_empty(), "{empty:?}");
}

#[test]
fn replacing_keeps_positions_and_hands_the_popup_over() {
    let doc = Document::open(with_popup()).unwrap();
    let a = doc.annotations(0).unwrap()[0].clone();
    let op = Op::ReplaceAnnotation {
        page: 0,
        index: a.index,
        annotation: Annotation {
            kind: AnnotKind::Note {
                at: pt(40.0, 40.0),
                text: "nova".into(),
            },
            color: RED,
            author: None,
        },
    };
    let out = edit::build(&doc, &[op]).unwrap();
    let list = Document::open(out.clone()).unwrap().annotations(0).unwrap();
    assert_eq!(list.iter().map(|a| a.index).collect::<Vec<_>>(), [0, 2]);
    assert_eq!(list[0].text, "nova");
    // O balão continua na lista, agora da anotação nova.
    let l = lopdf::Document::load_mem(&out).unwrap();
    let page = *l.get_pages().values().next().unwrap();
    let annots = l
        .get_dictionary(page)
        .unwrap()
        .get(b"Annots")
        .unwrap()
        .as_array()
        .unwrap()
        .clone();
    let new = annots[0].as_reference().unwrap();
    let popup = annots[1].as_reference().unwrap();
    assert_eq!(
        l.get_dictionary(new)
            .unwrap()
            .get(b"Popup")
            .unwrap()
            .as_reference()
            .unwrap(),
        popup
    );
    assert_eq!(
        l.get_dictionary(popup)
            .unwrap()
            .get(b"Parent")
            .unwrap()
            .as_reference()
            .unwrap(),
        new
    );
}

#[test]
fn repeated_entries_share_a_page_budget_and_bad_numbers_fall_back() {
    // A mesma tinta de 15 000 pontos repetida 40 vezes: só as primeiras
    // cabem no orçamento da página; as outras vêm sem `kind`.
    let pts: String = (0..15_000)
        .map(|i| format!("{} {} ", 10 + i % 100, 10 + i % 50))
        .collect();
    let refs = "5 0 R ".repeat(40);
    let long = "x".repeat(10_050);
    let pdf = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                &format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [{refs} 6 0 R 7 0 R 8 0 R] >>"
                ),
            ),
            obj(5, &format!("<< /Subtype /Ink /Rect [0 0 120 70] /InkList [[{pts}]] >>")),
            // Espessura absurda e cor não finita: padrão e sem cor.
            obj(
                6,
                &format!(
                    "<< /Subtype /Square /Rect [10 10 50 50] /BS << /W 9{zeros} >> /C [9{zeros}{zeros} 0 0] >>",
                    zeros = "0".repeat(200)
                ),
            ),
            // Caixa de texto de outro programa: cor do texto no /DA, tabulação.
            obj(
                7,
                "<< /Subtype /FreeText /Rect [10 100 150 140] /C [1 1 0.8] /DA (/Helv 9 Tf 0 0 1 rg) /Contents (a\tb) >>",
            ),
            // Texto acima do teto: só excluir.
            obj(8, &format!("<< /Subtype /Text /Rect [0 0 18 18] /Contents ({long}) >>")),
        ],
        "",
    );
    let list = Document::open(pdf).unwrap().annotations(0).unwrap();
    assert_eq!(list.len(), 43);
    let with_kind = list[..40].iter().filter(|a| a.kind.is_some()).count();
    assert!((1..40).contains(&with_kind), "{with_kind} tintas com kind");
    let square = &list[40];
    assert!(square.color.is_none());
    assert!(matches!(square.kind, Some(AnnotKind::Shape { width, .. }) if width == 1.0));
    let text_box = &list[41];
    assert_eq!(text_box.text, "a\tb");
    assert_eq!(
        text_box.color,
        Some(Rgb {
            r: 0.0,
            g: 0.0,
            b: 1.0
        })
    );
    assert!(
        matches!(text_box.kind, Some(AnnotKind::TextBox { size, border: None, .. }) if size == 9.0)
    );
    let note = &list[42];
    assert_eq!(note.text.chars().count(), 10_000);
    assert!(note.kind.is_none());
}

#[test]
fn a_popup_key_that_points_to_a_field_or_itself_is_not_a_popup() {
    // A diz que o balão é o campo 6; B diz que é ela mesma.
    let pdf = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [5 0 R 6 0 R 7 0 R] >>",
            ),
            obj(5, "<< /Type /Annot /Subtype /Text /Rect [10 170 28 188] /Popup 6 0 R >>"),
            obj(6, "<< /Type /Annot /Subtype /Widget /FT /Tx /T (campo) /Rect [30 100 130 120] >>"),
            obj(7, "<< /Type /Annot /Subtype /Text /Rect [50 50 68 68] /Popup 7 0 R >>"),
        ],
        "",
    );
    let doc = Document::open(pdf).unwrap();
    let note = |at: Point| Annotation {
        kind: AnnotKind::Note {
            at,
            text: "x".into(),
        },
        color: RED,
        author: None,
    };
    // Trocar A não mexe no campo; excluir A e B deixa só o campo.
    let out = edit::build(
        &doc,
        &[
            Op::ReplaceAnnotation {
                page: 0,
                index: 0,
                annotation: note(pt(40.0, 40.0)),
            },
            Op::ReplaceAnnotation {
                page: 0,
                index: 2,
                annotation: note(pt(80.0, 80.0)),
            },
        ],
    )
    .unwrap();
    let l = lopdf::Document::load_mem(&out).unwrap();
    let field = l.get_dictionary((6, 0)).unwrap();
    assert!(field.get(b"Parent").is_err(), "o campo ganhou /Parent");
    let out = edit::build(
        &doc,
        &[
            Op::DeleteAnnotation { page: 0, index: 0 },
            Op::DeleteAnnotation { page: 0, index: 1 },
        ],
    )
    .unwrap();
    let l = lopdf::Document::load_mem(&out).unwrap();
    let page = *l.get_pages().values().next().unwrap();
    let list = l
        .get_dictionary(page)
        .unwrap()
        .get(b"Annots")
        .unwrap()
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].as_reference().unwrap(), (6, 0));
}
