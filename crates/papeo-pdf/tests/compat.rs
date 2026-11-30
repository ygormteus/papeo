//! Arquivos para a conferência de compatibilidade (spec 37 R31): cada tipo
//! de alteração gravado pelo Papeo, para abrir no Acrobat Reader, no
//! Preview do macOS, no Chrome/Edge e no Firefox. Grava em
//! `PAPEO_COMPAT_DIR`:
//! `PAPEO_COMPAT_DIR=work/compat cargo test -p papeo-pdf --test compat -- --ignored`.

mod common;

use common::{many_pages, sample};
use papeo_pdf::edit::{
    self, AnnotKind, Annotation, Mark, MarkupKind, Op, Point, Rect, Rgb, ShapeKind,
};
use papeo_pdf::Document;

const RED: Rgb = Rgb {
    r: 0.9,
    g: 0.1,
    b: 0.1,
};
const BLUE: Rgb = Rgb {
    r: 0.1,
    g: 0.3,
    b: 0.85,
};
const YELLOW: Rgb = Rgb {
    r: 1.0,
    g: 0.85,
    b: 0.0,
};

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn annot(page: usize, kind: AnnotKind, color: Rgb) -> Op {
    Op::AddAnnotation {
        page,
        annotation: Annotation {
            kind,
            color,
            author: Some("Papeo".into()),
        },
    }
}

fn open(bytes: Vec<u8>) -> Document {
    Document::open(bytes).expect("abre")
}

#[test]
#[ignore = "gera arquivos para conferência manual (R31)"]
fn write_compat_samples() {
    let Ok(dir) = std::env::var("PAPEO_COMPAT_DIR") else {
        eprintln!("PAPEO_COMPAT_DIR não definido");
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = open(many_pages(3));
    let annotations = vec![
        annot(
            0,
            AnnotKind::Markup {
                kind: MarkupKind::Highlight,
                rects: vec![rect(50.0, 40.0, 200.0, 14.0)],
            },
            YELLOW,
        ),
        annot(
            0,
            AnnotKind::Markup {
                kind: MarkupKind::Underline,
                rects: vec![rect(50.0, 59.0, 200.0, 14.0)],
            },
            BLUE,
        ),
        annot(
            0,
            AnnotKind::Markup {
                kind: MarkupKind::StrikeOut,
                rects: vec![rect(50.0, 78.0, 200.0, 14.0)],
            },
            RED,
        ),
        annot(
            0,
            AnnotKind::Markup {
                kind: MarkupKind::Squiggly,
                rects: vec![rect(50.0, 97.0, 200.0, 14.0)],
            },
            RED,
        ),
        annot(
            0,
            AnnotKind::Note {
                at: Point { x: 400.0, y: 40.0 },
                text: "Nota com acentuação".into(),
            },
            YELLOW,
        ),
        annot(
            0,
            AnnotKind::TextBox {
                rect: rect(300.0, 120.0, 220.0, 60.0),
                text: "Caixa de texto do Papeo, quebrada na largura".into(),
                size: 11.0,
                border: Some(1.0),
            },
            RED,
        ),
        annot(
            0,
            AnnotKind::Ink {
                strokes: vec![vec![
                    Point { x: 60.0, y: 300.0 },
                    Point { x: 90.0, y: 280.0 },
                    Point { x: 120.0, y: 320.0 },
                    Point { x: 150.0, y: 290.0 },
                ]],
                width: 2.0,
            },
            BLUE,
        ),
        annot(
            0,
            AnnotKind::Shape {
                kind: ShapeKind::Rectangle,
                rect: rect(200.0, 280.0, 100.0, 60.0),
                width: 2.0,
                fill: None,
            },
            RED,
        ),
        annot(
            0,
            AnnotKind::Shape {
                kind: ShapeKind::Ellipse,
                rect: rect(320.0, 280.0, 100.0, 60.0),
                width: 2.0,
                fill: Some(YELLOW),
            },
            RED,
        ),
        annot(
            0,
            AnnotKind::Line {
                from: Point { x: 60.0, y: 380.0 },
                to: Point { x: 260.0, y: 420.0 },
                width: 2.0,
                arrow: true,
            },
            BLUE,
        ),
    ];
    let content = vec![
        Op::AddText {
            page: 1,
            at: Point { x: 50.0, y: 200.0 },
            text: "Texto do Papeo — Ωμέγα Привет ação".into(),
            size: 14.0,
            color: BLUE,
        },
        Op::Cover {
            page: 1,
            rect: rect(50.0, 40.0, 300.0, 20.0),
            color: Rgb {
                r: 1.0,
                g: 1.0,
                b: 1.0,
            },
        },
        Op::Stamp {
            page: 1,
            rect: rect(50.0, 400.0, 200.0, 60.0),
            color: BLUE,
            mark: Mark::Typed {
                text: "Ana Souza".into(),
            },
        },
    ];
    let pages = vec![
        Op::RotatePages {
            pages: vec![2],
            quarters: 1,
        },
        Op::DuplicatePages { pages: vec![0] },
        Op::InsertBlank {
            at: 4,
            width: 595.0,
            height: 842.0,
        },
        Op::MovePages {
            pages: vec![3],
            to: 0,
        },
    ];
    let write = |name: &str, bytes: Vec<u8>| {
        let doc = open(bytes.clone());
        assert!(doc.page_count() > 0);
        std::fs::write(dir.join(name), bytes).unwrap();
    };
    write("1-anotacoes.pdf", edit::build(&doc, &annotations).unwrap());
    write("2-conteudo.pdf", edit::build(&doc, &content).unwrap());
    let mut all = annotations.clone();
    all.extend(content.clone());
    all.extend(pages);
    write("3-paginas.pdf", edit::build(&doc, &all).unwrap());
    write(
        "4-sumario-excluido.pdf",
        edit::build(&open(sample()), &[Op::DeletePages { pages: vec![2] }]).unwrap(),
    );
    write(
        "5-juntado.pdf",
        edit::merge(&[open(sample()), open(many_pages(2))]).unwrap(),
    );
    // Um PDF já editado e editado de novo (duas atualizações incrementais).
    let once = open(edit::build(&doc, &annotations[..3]).unwrap());
    write(
        "6-duas-atualizacoes.pdf",
        edit::build(&once, &annotations[3..6]).unwrap(),
    );
}
