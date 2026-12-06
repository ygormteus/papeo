//! Spec 50, etapa 5: o `.docx` em PDF paginado (R18). Fontes fixas (as
//! livres do papeo-pdf) para dar o mesmo resultado em qualquer máquina; o
//! PDF é lido de volta pelo papeo-pdf.

mod common;
use common::*;

use papeo_office::docx::layout::{to_pdf, FontBook, PdfOptions};
use papeo_office::docx::Document;
use std::path::PathBuf;
use std::sync::OnceLock;

static SANS: &[u8] = include_bytes!("../../papeo-pdf/fonts/NotoSans-Regular.ttf");

fn book() -> &'static FontBook {
    static BOOK: OnceLock<FontBook> = OnceLock::new();
    BOOK.get_or_init(|| {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../papeo-pdf/fonts");
        FontBook::new(&[dir], SANS).unwrap()
    })
}

fn pdf(doc: &Document) -> Vec<u8> {
    let label = |k: &KeptKindAlias| format!("{k:?}");
    to_pdf(
        doc,
        book(),
        &PdfOptions {
            title: "Teste",
            lang: "pt-BR",
            label: &label,
        },
    )
    .unwrap()
}

type KeptKindAlias = papeo_office::docx::KeptKind;

/// Texto de cada página.
fn pages(bytes: &[u8]) -> Vec<String> {
    let d = papeo_pdf::Document::open(bytes.to_vec()).unwrap();
    (0..d.page_count())
        .map(|i| d.page_plain_text(i).unwrap())
        .collect()
}

/// Conteúdo descomprimido de todos os fluxos.
fn streams(bytes: &[u8]) -> String {
    use std::io::Read;
    let mut out = String::new();
    let mut at = 0;
    while let Some(i) = find(
        &bytes[at..],
        b">>
stream
",
    ) {
        let start = at + i + 10;
        let Some(len) = find(
            &bytes[start..],
            b"
endstream",
        ) else {
            break;
        };
        let mut raw = Vec::new();
        if flate2::read::ZlibDecoder::new(&bytes[start..start + len])
            .read_to_end(&mut raw)
            .is_ok()
        {
            out.push_str(&String::from_utf8_lossy(&raw));
        }
        at = start + len;
    }
    out
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

fn p(text: &str) -> String {
    format!(r#"<w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

/// Parágrafo de umas tantas linhas com palavras numeradas (`t007`).
fn long(tag: &str, words: usize) -> String {
    let t: Vec<String> = (0..words).map(|i| format!("{tag}{i:03}")).collect();
    p(&t.join(" "))
}

const A4: &str = r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1417" w:right="1701" w:bottom="1417" w:left="1701" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>"#;

#[test]
fn pages_text_and_same_bytes_every_time() {
    let mut body = p("Relatório trimestral");
    for i in 0..120 {
        body.push_str(&p(&format!("Parágrafo número {i} com texto suficiente para ocupar uma linha inteira e um pouco mais.")));
    }
    body.push_str(A4);
    let doc = Pkg::new(&body).open();
    let a = pdf(&doc);
    let b = pdf(&doc);
    assert!(a == b, "mesmo documento, mesmos bytes");
    let pages = pages(&a);
    assert!(pages.len() >= 3, "{} páginas", pages.len());
    assert!(pages[0].contains("Relatório trimestral"), "{}", pages[0]);
    // Todo o texto, na ordem, e cada parágrafo numa página só.
    let all = pages.join("\n");
    let mut at = 0;
    for i in 0..120 {
        let needle = format!("número {i} ");
        let found = all[at..]
            .find(&needle)
            .unwrap_or_else(|| panic!("falta {needle}"));
        at += found + needle.len();
    }
    // Tamanho A4 em pontos.
    let d = papeo_pdf::Document::open(a).unwrap();
    let (w, h) = d.page_size(0).unwrap();
    assert!(
        (w - 595.3).abs() < 0.5 && (h - 841.9).abs() < 0.5,
        "{w}x{h}"
    );
}

#[test]
fn page_breaks_sections_headers_and_page_numbers() {
    let mut pkg = Pkg::new(&format!(
        "{}{}{}{}{}",
        p("Antes da quebra"),
        r#"<w:p><w:r><w:br w:type="page"/></w:r><w:r><w:t>Depois da quebra</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:sectPr><w:footerReference w:type="default" r:id="rF1"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1417" w:right="1701" w:bottom="1417" w:left="1701" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr></w:pPr><w:r><w:t>Fim da seção</w:t></w:r></w:p>"#,
        p("Seção deitada"),
        r#"<w:sectPr><w:footerReference w:type="default" r:id="rF1"/><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:pgMar w:top="1417" w:right="1701" w:bottom="1417" w:left="1701" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>"#,
    ));
    pkg.rels = vec![("rF1", "footer", "footer1.xml", false)];
    pkg.parts = vec![(
        "word/footer1.xml".into(),
        format!(
            r#"<w:ftr {NS}><w:p><w:r><w:t xml:space="preserve">Página </w:t></w:r><w:fldSimple w:instr=" PAGE "><w:r><w:t>9</w:t></w:r></w:fldSimple><w:r><w:t xml:space="preserve"> de </w:t></w:r><w:fldSimple w:instr="NUMPAGES"><w:r><w:t>9</w:t></w:r></w:fldSimple></w:p></w:ftr>"#
        )
        .into_bytes(),
    )];
    let bytes = pdf(&pkg.open());
    let pages = pages(&bytes);
    assert_eq!(pages.len(), 3, "{pages:?}");
    assert!(pages[0].contains("Antes da quebra") && !pages[0].contains("Depois"));
    assert!(pages[1].contains("Depois da quebra") && pages[1].contains("Fim da seção"));
    assert!(pages[2].contains("Seção deitada"));
    for (i, t) in pages.iter().enumerate() {
        assert!(
            t.contains(&format!("Página {} de 3", i + 1)),
            "página {i}: {t}"
        );
    }
    let d = papeo_pdf::Document::open(bytes).unwrap();
    let (w, h) = d.page_size(2).unwrap();
    assert!(w > h, "seção deitada: {w}x{h}");
}

#[test]
fn keep_with_next_and_widow_control_hold_on_every_page_position() {
    // Em várias posições da página, o título nunca fica sozinho no fim e o
    // parágrafo longo nunca deixa uma linha só numa página.
    for filler in 30..52 {
        let mut body = String::new();
        for i in 0..filler {
            body.push_str(&p(&format!("Linha de enchimento {i}")));
        }
        body.push_str(r#"<w:p><w:pPr><w:keepNext/></w:pPr><w:r><w:t>Titulo</w:t></w:r></w:p>"#);
        body.push_str(&long("w", 70));
        body.push_str(A4);
        let pages = pages(&pdf(&Pkg::new(&body).open()));
        let title = pages.iter().position(|t| t.contains("Titulo")).unwrap();
        assert!(
            pages[title].contains("w000"),
            "enchimento {filler}: título separado do texto"
        );
        for t in &pages {
            let lines = t
                .lines()
                .filter(|l| {
                    l.contains('w')
                        && l.split_whitespace()
                            .any(|x| x.starts_with('w') && x.len() == 4)
                })
                .count();
            assert!(
                lines == 0 || lines >= 2,
                "enchimento {filler}: linha sozinha:\n{t}"
            );
        }
    }
}

#[test]
fn table_header_repeats_and_footnote_sits_on_its_page() {
    let mut rows = String::from(
        r#"<w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:p><w:r><w:t>Cabecalho A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Cabecalho B</w:t></w:r></w:p></w:tc></w:tr>"#,
    );
    for i in 0..90 {
        rows.push_str(&format!(
            r#"<w:tr><w:tc><w:p><w:r><w:t>linha {i}</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>valor {i}</w:t></w:r></w:p></w:tc></w:tr>"#
        ));
    }
    let table = format!(
        r#"<w:tbl><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="4"/><w:insideH w:val="single" w:sz="4"/></w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/><w:gridCol w:w="4000"/></w:tblGrid>{rows}</w:tbl>"#
    );
    let mut pkg = Pkg::new(&format!(
        "{}{table}{}",
        r#"<w:p><w:r><w:t>Texto com nota</w:t></w:r><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteReference w:id="1"/></w:r></w:p>"#,
        A4
    ));
    pkg.footnotes = Some(format!(
        r#"<w:footnotes {NS}><w:footnote w:id="1"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> Nota de rodape</w:t></w:r></w:p></w:footnote></w:footnotes>"#
    ));
    let pages = pages(&pdf(&pkg.open()));
    assert!(pages.len() >= 2);
    assert!(
        pages[0].contains("Nota de rodape"),
        "nota na página da chamada"
    );
    assert!(!pages[1].contains("Nota de rodape"));
    for (i, t) in pages.iter().enumerate() {
        assert!(
            t.contains("Cabecalho A"),
            "cabeçalho repetido na página {i}"
        );
    }
    let all = pages.join("\n");
    assert!(all.contains("linha 89") && all.contains("valor 0"));
}

#[test]
fn links_images_lists_and_missing_fonts() {
    // PNG 1x1 vermelho.
    let png: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
        0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00,
        0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let mut pkg = Pkg::new(&format!(
        "{}{}{}{}{}",
        r#"<w:p><w:r><w:t xml:space="preserve">Veja </w:t></w:r><w:hyperlink r:id="rL1"><w:r><w:t>o site</w:t></w:r></w:hyperlink><w:hyperlink r:id="rL2"><w:r><w:t xml:space="preserve"> e o script</w:t></w:r></w:hyperlink></w:p>"#,
        r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="1270000" cy="635000"/><wp:docPr id="1" name="img" descr="Logo"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:blipFill><a:blip r:embed="rI1"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr><w:ind w:left="720" w:hanging="360"/></w:pPr><w:r><w:t>Primeiro item</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:rPr><w:rFonts w:ascii="Fonte Que Nao Existe"/><w:b/><w:i/></w:rPr><w:t>Sem a fonte</w:t></w:r></w:p>"#,
        A4
    ));
    pkg.numbering = Some(format!(
        r#"<w:numbering {NS}><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#
    ));
    pkg.rels = vec![
        ("rL1", "hyperlink", "https://exemplo.com/a", true),
        ("rL2", "hyperlink", "javascript:alert(1)", true),
        ("rI1", "image", "media/image1.png", false),
    ];
    pkg.parts = vec![("word/media/image1.png".into(), png.to_vec())];
    let bytes = pdf(&pkg.open());
    let d = papeo_pdf::Document::open(bytes.clone()).unwrap();
    let text = d.page_plain_text(0).unwrap();
    assert!(text.contains("Veja o site e o script"), "{text}");
    assert!(
        text.contains("1.") && text.contains("Primeiro item"),
        "{text}"
    );
    assert!(text.contains("Sem a fonte"), "fonte de reserva: {text}");
    let links = d.links(0).unwrap();
    assert_eq!(links.len(), 1, "só o http vira link: {links:?}");
    let raw = String::from_utf8_lossy(&bytes);
    assert!(raw.contains("/Subtype /Image") && raw.contains("/Width 1 /Height 1"));
    assert!(raw.contains("https://exemplo.com/a") && !raw.contains("javascript"));
    // Negrito e itálico simulados na fonte que só tem o regular.
    let content = streams(&bytes);
    assert!(
        content.contains(" 2 Tr ") && content.contains(" 1 0 0.21 1 "),
        "negrito e itálico simulados"
    );
}

#[test]
fn link_to_a_bookmark_goes_to_its_page() {
    let pkg = Pkg::new(&format!(
        "{}{}{}{}",
        r#"<w:p><w:hyperlink w:anchor="_Alvo"><w:r><w:t>Ir ao alvo</w:t></w:r></w:hyperlink><w:r><w:t xml:space="preserve"> e </w:t></w:r><w:hyperlink w:anchor="_Nada"><w:r><w:t>a lugar nenhum</w:t></w:r></w:hyperlink></w:p>"#,
        r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#,
        r#"<w:p><w:bookmarkStart w:id="0" w:name="_Alvo"/><w:r><w:t>Aqui</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>"#,
        A4
    ));
    let doc = pkg.open();
    let names: Vec<_> = doc
        .body()
        .iter()
        .filter_map(|b| match b {
            papeo_office::docx::Block::Paragraph(p) => Some(p),
            _ => None,
        })
        .flat_map(|p| &p.items)
        .filter_map(|i| match i {
            papeo_office::docx::Inline::Mark { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        names,
        [Some("_Alvo".to_string()), None],
        "nome só no início"
    );
    let d = papeo_pdf::Document::open(pdf(&doc)).unwrap();
    assert_eq!(d.page_count(), 2);
    assert!(d.page_plain_text(1).unwrap().contains("Aqui"));
    let links = d.links(0).unwrap();
    assert_eq!(
        links.len(),
        1,
        "marcador inexistente não vira link: {links:?}"
    );
    assert_eq!(links[0].target, papeo_pdf::LinkTarget::Page(1));
}

#[test]
fn blank_document_is_one_page() {
    let doc = Document::blank("pt-BR").unwrap();
    let bytes = pdf(&doc);
    let d = papeo_pdf::Document::open(bytes).unwrap();
    assert_eq!(d.page_count(), 1);
}

/// Conferência visual com as fontes do sistema:
/// `PAPEO_DOCX_PDF=arquivo.docx cargo test -p papeo-office --test docx_pdf visual -- --ignored`
/// grava `arquivo.pdf` e `arquivo-N.png` ao lado.
#[test]
#[ignore]
fn visual_check_with_system_fonts() {
    let Ok(path) = std::env::var("PAPEO_DOCX_PDF") else {
        return;
    };
    let path = PathBuf::from(path);
    let book = FontBook::new(&papeo_office::fonts::system_font_dirs(), SANS).unwrap();
    let start = std::time::Instant::now();
    let label = |k: &KeptKindAlias| format!("{k:?}");
    // Um PDF (o de outro programa, para comparar) só é desenhado.
    let bytes = if path.extension().is_some_and(|e| e == "pdf") {
        std::fs::read(&path).unwrap()
    } else {
        let doc = Document::open(std::fs::read(&path).unwrap()).unwrap();
        let bytes = to_pdf(
            &doc,
            &book,
            &PdfOptions {
                title: "Conferência",
                lang: "pt-BR",
                label: &label,
            },
        )
        .unwrap();
        println!("PDF em {:?}, {} bytes", start.elapsed(), bytes.len());
        std::fs::write(path.with_extension("pdf"), &bytes).unwrap();
        bytes
    };
    let d = papeo_pdf::Document::open(bytes).unwrap();
    for i in 0..d.page_count().min(6) {
        let png = d.render_png(i, 1.5).unwrap();
        let stem = path.file_stem().unwrap().to_string_lossy();
        std::fs::write(path.with_file_name(format!("{stem}-{}.png", i + 1)), png).unwrap();
    }
}

#[test]
fn hostile_tables_and_margins_do_not_break_the_export() {
    let body = format!(
        "{}{}",
        r#"<w:tbl><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:trPr><w:gridBefore w:val="4294967295"/></w:trPr><w:tc><w:tcPr><w:gridSpan w:val="4000000000"/></w:tcPr><w:p><w:r><w:t>enorme</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:gridSpan w:val="4000000000"/></w:tcPr><w:p><w:r><w:t>outra</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#,
        r#"<w:p><w:r><w:t>fim</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="-100000000000000000000" w:right="1701" w:bottom="-100000000000000000000" w:left="1701" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>"#
    );
    let start = std::time::Instant::now();
    let bytes = pdf(&Pkg::new(&body).open());
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    assert!(!pages(&bytes).is_empty());
}

#[test]
fn a_word_without_break_points_is_cut_in_linear_time() {
    // Palavra de 600 letras: cortada em linhas, sem perder nem trocar nada.
    let word: String = (0..600).map(|i| (b'a' + (i % 26) as u8) as char).collect();
    let body = format!("{}{A4}", p(&word));
    let text: String = pages(&pdf(&Pkg::new(&body).open()))
        .join("")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    assert_eq!(text, word);
    // 200 mil letras seguidas (antes, quadrático nos cortes).
    let huge = "m".repeat(200_000);
    let body = format!("{}{A4}", p(&huge));
    let start = std::time::Instant::now();
    let bytes = pdf(&Pkg::new(&body).open());
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
    assert!(!pages(&bytes).is_empty());
}

#[test]
fn margins_wider_than_the_page_still_lay_out_text() {
    let sect = r#"<w:sectPr><w:pgSz w:w="2000" w:h="4000"/><w:pgMar w:top="200" w:right="3000" w:bottom="200" w:left="3000" w:header="100" w:footer="100" w:gutter="0"/></w:sectPr>"#;
    let body = format!("{}{sect}", p(&"palavra ".repeat(200)));
    let start = std::time::Instant::now();
    let bytes = pdf(&Pkg::new(&body).open());
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    assert!(!pages(&bytes).is_empty());
}

#[test]
fn right_to_left_paragraph_and_footnote_in_a_table() {
    let mut pkg = Pkg::new(&format!(
        "{}{}{}{}",
        // Parágrafo RTL: alinhado à direita; "alfa" (primeira na ordem
        // lógica) fica à direita de "beta" (a marca RLM separa as duas).
        "<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:t xml:space=\"preserve\">alfa \u{200F} beta</w:t></w:r></w:p>",
        p("esquerda"),
        r#"<w:tbl><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>Na tabela</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r></w:p></w:tc></w:tr></w:tbl>"#,
        A4
    ));
    pkg.footnotes = Some(format!(
        r#"<w:footnotes {NS}><w:footnote w:id="1"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> Nota da celula</w:t></w:r></w:p></w:footnote></w:footnotes>"#
    ));
    let bytes = pdf(&pkg.open());
    let d = papeo_pdf::Document::open(bytes).unwrap();
    let text = d.text(0).unwrap();
    let x = |w: &str| {
        text.words
            .iter()
            .find(|x| x.text.contains(w))
            .map(|x| x.rect)
            .unwrap_or_else(|| panic!("falta {w}: {:?}", text.words))
    };
    let (alfa, beta, left) = (x("alfa"), x("beta"), x("esquerda"));
    assert!(
        alfa[0] > beta[0],
        "ordem visual RTL: alfa {alfa:?} beta {beta:?}"
    );
    assert!(
        alfa[2] > 480.0 && left[0] < 100.0,
        "RTL à direita: {alfa:?}, LTR à esquerda: {left:?}"
    );
    assert!(
        d.page_plain_text(0).unwrap().contains("Nota da celula"),
        "nota chamada na tabela"
    );
}
