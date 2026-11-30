//! Troca de texto limitada (spec 37, tarefa 7; R21, R22): trechos da
//! página, troca na mesma fonte com o resto do conteúdo intacto, recusas.

mod common;

use common::{build, obj, sample, stream};
use papeo_pdf::edit::{self, EditError, Op, Point, Rgb, TextRun};
use papeo_pdf::Document;

const BLACK: Rgb = Rgb {
    r: 0.0,
    g: 0.0,
    b: 0.0,
};

fn open(b: Vec<u8>) -> Document {
    Document::open(b).expect("abre")
}

/// Página com texto em grego e cirílico na fonte embutida do Papeo (Type0,
/// `Identity-H`, `/ToUnicode`), mais uma linha em Helvetica.
fn embedded() -> Document {
    let base = open(build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R \
                 /Resources << /Font << /F1 5 0 R >> >> >>",
            ),
            stream(4, "BT /F1 12 Tf 20 40 Td (Linha em Helvetica) Tj ET"),
            obj(
                5,
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
            ),
        ],
        "",
    ));
    let bytes = edit::build(
        &base,
        &[Op::AddText {
            page: 0,
            at: Point { x: 20.0, y: 30.0 },
            text: "Ωμέγα Привет".into(),
            size: 14.0,
            color: Rgb {
                r: 0.0,
                g: 0.0,
                b: 0.6,
            },
        }],
    )
    .unwrap();
    open(bytes)
}

fn run_with<'a>(runs: &'a [TextRun], text: &str) -> &'a TextRun {
    runs.iter()
        .find(|r| r.text == text)
        .unwrap_or_else(|| panic!("sem o trecho {text:?} em {runs:#?}"))
}

#[test]
fn lists_runs_with_position_and_refusal() {
    let doc = open(sample());
    let runs = edit::text_runs(&doc, &[], 0).unwrap();
    let hello = run_with(&runs, "Hello World");
    // Helvetica padrão, não embutida: a troca é recusada (R22).
    assert_eq!(hello.refusal, Some("fontNotEmbedded"));
    assert!(hello.upright);
    // Mesmo lugar que o leitor vê a palavra.
    let w = doc
        .text(0)
        .unwrap()
        .words
        .into_iter()
        .find(|w| w.text == "Hello")
        .unwrap();
    assert!(
        (hello.rect[0] - w.rect[0]).abs() < 2.0,
        "{:?} {:?}",
        hello.rect,
        w.rect
    );
    assert!(hello.rect[1] <= w.rect[1] + 2.0 && hello.rect[3] >= w.rect[3] - 2.0);
    assert!((hello.size - 24.0).abs() < 0.01);
    // Recuo grande no `TJ` vira espaço; o pequeno, não.
    run_with(&runs, "Hello mundo");
    // Linha de base: o texto novo por cima começa onde o antigo começava.
    let base_y = hello.at.y + 24.0 * 0.718;
    assert!((base_y - 50.0).abs() < 0.5, "{}", hello.at.y);
}

#[test]
fn replaces_text_in_the_embedded_font_in_place() {
    let doc = embedded();
    let runs = edit::text_runs(&doc, &[], 0).unwrap();
    let greek = run_with(&runs, "Ωμέγα Привет");
    assert_eq!(greek.refusal, None);
    assert!(greek.chars.contains('Ω') && greek.chars.contains('т'));
    assert!((greek.color.b - 0.6).abs() < 0.01);
    let op = Op::ReplaceText {
        page: 0,
        run: greek.index,
        text: "Привет Ωμέγα".into(),
    };
    let out = edit::build(&doc, std::slice::from_ref(&op)).unwrap();
    // Incremental: o arquivo anterior intacto no começo.
    assert!(out.starts_with(doc.bytes()));
    let edited = open(out);
    let text = edited.page_plain_text(0).unwrap();
    assert!(text.contains("Привет Ωμέγα"), "{text}");
    assert!(!text.contains("Ωμέγα Привет"), "{text}");
    assert!(text.contains("Linha em Helvetica"), "{text}");
    // A lista de trechos já mostra a troca, no mesmo índice.
    let after = edit::text_runs(&doc, std::slice::from_ref(&op), 0).unwrap();
    assert_eq!(run_with(&after, "Привет Ωμέγα").index, greek.index);
    // Trocar de novo o mesmo trecho vale a última.
    let twice = [
        op.clone(),
        Op::ReplaceText {
            page: 0,
            run: greek.index,
            text: "Ωμέγα".into(),
        },
    ];
    let edited = open(edit::build(&doc, &twice).unwrap());
    let text = edited.page_plain_text(0).unwrap();
    assert!(text.contains("Ωμέγα") && !text.contains("Привет"), "{text}");
}

#[test]
fn replacement_keeps_the_rest_of_the_content_and_other_edits() {
    let doc = embedded();
    let runs = edit::text_runs(&doc, &[], 0).unwrap();
    let greek = run_with(&runs, "Ωμέγα Привет");
    let ops = [
        Op::AddText {
            page: 0,
            at: Point { x: 20.0, y: 100.0 },
            text: "Nota nova".into(),
            size: 10.0,
            color: BLACK,
        },
        Op::ReplaceText {
            page: 0,
            run: greek.index,
            text: "Ωμέγα".into(),
        },
    ];
    let edited = open(edit::build(&doc, &ops).unwrap());
    let text = edited.page_plain_text(0).unwrap();
    for want in ["Nota nova", "Ωμέγα", "Linha em Helvetica"] {
        assert!(text.contains(want), "{want}: {text}");
    }
    assert!(!text.contains("Привет"), "{text}");
}

#[test]
fn refusals_say_why() {
    let doc = embedded();
    let runs = edit::text_runs(&doc, &[], 0).unwrap();
    let greek = run_with(&runs, "Ωμέγα Привет");
    let helv = run_with(&runs, "Linha em Helvetica");
    let replace = |run: usize, text: &str| {
        edit::build(
            &doc,
            &[Op::ReplaceText {
                page: 0,
                run,
                text: text.into(),
            }],
        )
    };
    // Caractere que a fonte não desenha nesta página.
    assert_eq!(replace(greek.index, "Ωx"), Err(EditError::Charset('x')));
    // Fonte não embutida.
    assert_eq!(
        replace(helv.index, "Outra"),
        Err(EditError::TextLocked("fontNotEmbedded"))
    );
    // Trecho que não existe; texto com quebra de linha.
    assert!(matches!(replace(9_999, "a"), Err(EditError::Invalid(_))));
    assert!(matches!(
        replace(greek.index, "a\nb"),
        Err(EditError::Invalid(_))
    ));
    assert!(matches!(
        edit::text_runs(&doc, &[], 5),
        Err(EditError::PageOutOfRange(5))
    ));
}

#[test]
fn background_is_the_most_common_color_around() {
    // Página com fundo amarelo e um texto: o anel em volta do trecho é
    // amarelo.
    let doc = open(build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R \
                 /Resources << /Font << /F1 5 0 R >> >> >>",
            ),
            stream(
                4,
                "1 1 0 rg 0 0 200 100 re f 0 g BT /F1 12 Tf 20 50 Td (Sobre amarelo) Tj ET",
            ),
            obj(5, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"),
        ],
        "",
    ));
    let runs = edit::text_runs(&doc, &[], 0).unwrap();
    let r = run_with(&runs, "Sobre amarelo");
    let pixels = doc.render(0, 1.0).unwrap();
    let bg = edit::backgrounds(&pixels, &[r.rect])[0];
    assert!(bg.r > 0.9 && bg.g > 0.9 && bg.b < 0.1, "{bg:?}");
}
