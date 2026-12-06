//! Páginas (spec 37, tarefa 8; R24–R27): girar, excluir, mover, duplicar,
//! inserir, extrair e juntar, com sumário, links, destinos e campos.

mod common;

use common::{build, many_pages, obj, sample, stream};
use papeo_pdf::edit::{self, EditError, FieldValue, Op, Point, Rect, Rgb};
use papeo_pdf::{Document, LinkTarget, OutlineItem};

const BLACK: Rgb = Rgb {
    r: 0.0,
    g: 0.0,
    b: 0.0,
};

fn open(bytes: Vec<u8>) -> Document {
    Document::open(bytes).expect("abre")
}

fn run(bytes: &[u8], ops: &[Op]) -> Document {
    open(edit::build(&open(bytes.to_vec()), ops).expect("monta"))
}

fn words(doc: &Document, page: usize) -> String {
    let text = doc.text(page).unwrap();
    text.words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Título e página de cada item, em profundidade, com o nível.
fn outline(doc: &Document) -> Vec<(usize, String, Option<usize>)> {
    fn walk(items: &[OutlineItem], depth: usize, out: &mut Vec<(usize, String, Option<usize>)>) {
        for i in items {
            out.push((depth, i.title.clone(), i.page));
            walk(&i.children, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(doc.outline(), 0, &mut out);
    out
}

fn page_links(doc: &Document, page: usize) -> Vec<LinkTarget> {
    doc.links(page)
        .unwrap()
        .into_iter()
        .map(|l| l.target)
        .collect()
}

fn rotate_of(bytes: &[u8], page: usize) -> i64 {
    let doc = lopdf::Document::load_mem(bytes).unwrap();
    let id = *doc.get_pages().values().nth(page).unwrap();
    doc.get_dictionary(id)
        .unwrap()
        .get(b"Rotate")
        .and_then(lopdf::Object::as_i64)
        .unwrap_or(0)
}

#[test]
fn rotate_adds_quarters_to_the_page() {
    let original = open(sample());
    let ops = [
        Op::RotatePages {
            pages: vec![0],
            quarters: 1,
        },
        Op::RotatePages {
            pages: vec![1],
            quarters: 3,
        },
    ];
    let bytes = edit::build(&original, &ops).unwrap();
    assert_eq!(rotate_of(&bytes, 0), 90);
    assert_eq!(rotate_of(&bytes, 1), 0);
    let doc = open(bytes);
    assert_eq!(doc.page_size(0).unwrap(), (300.0, 200.0));
    assert_eq!(doc.page_size(1).unwrap(), (300.0, 200.0));
    // Girar não mexe no sumário nem nos links.
    assert_eq!(outline(&doc), outline(&original));
    assert_eq!(page_links(&doc, 1), vec![LinkTarget::Page(0)]);
}

#[test]
fn rotate_sums_indirect_real_and_inherited_values() {
    // /Rotate indireto (90), real (90.0 e -90.0) e herdado do pai (270).
    let pdf = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(
                2,
                "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /Count 4 /Rotate 270 >>",
            ),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Rotate 7 0 R >>",
            ),
            obj(
                4,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Rotate 90.0 >>",
            ),
            obj(
                5,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Rotate -90.0 >>",
            ),
            obj(6, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>"),
            obj(7, "90"),
        ],
        "",
    );
    let ops = [Op::RotatePages {
        pages: vec![0, 1, 2, 3],
        quarters: 1,
    }];
    let bytes = edit::build(&open(pdf), &ops).unwrap();
    assert_eq!(rotate_of(&bytes, 0), 180);
    assert_eq!(rotate_of(&bytes, 1), 180);
    assert_eq!(rotate_of(&bytes, 2), 0);
    assert_eq!(rotate_of(&bytes, 3), 0);
}

#[test]
fn text_added_after_rotation_is_where_the_screen_was() {
    let ops = [
        Op::RotatePages {
            pages: vec![0],
            quarters: 1,
        },
        Op::AddText {
            page: 0,
            at: Point { x: 20.0, y: 30.0 },
            text: "Girado".into(),
            size: 12.0,
            color: BLACK,
        },
    ];
    let doc = run(&sample(), &ops);
    let text = doc.text(0).unwrap();
    let w = text
        .words
        .iter()
        .find(|w| w.text == "Girado")
        .expect("texto");
    // De pé, na posição da tela girada.
    assert!((w.rect[0] - 20.0).abs() < 2.0, "{:?}", w.rect);
    assert!(w.rect[1] >= 28.0 && w.rect[3] <= 46.0, "{:?}", w.rect);
    assert!(w.rect[2] - w.rect[0] > w.rect[3] - w.rect[1]);
}

#[test]
fn delete_removes_outline_items_links_and_names_to_the_page() {
    let original = open(sample());
    let bytes = edit::build(&original, &[Op::DeletePages { pages: vec![2] }]).unwrap();
    let doc = open(bytes.clone());
    assert_eq!(doc.page_count(), 2);
    // "Seção" (nome1 → página 2) e "Cap 2" saem; "Capítulo 1" fica.
    assert_eq!(outline(&doc), vec![(0, "Capítulo 1".into(), Some(1))]);
    // Os links da página 0 para a página 2 ficam sem destino (a anotação
    // fica, para não mudar as posições da lista).
    assert_eq!(
        page_links(&doc, 0),
        vec![LinkTarget::Uri("https://exemplo.com/a".into())]
    );
    assert_eq!(
        doc.annotations(0).unwrap().len(),
        original.annotations(0).unwrap().len()
    );
    assert_eq!(page_links(&doc, 1), vec![LinkTarget::Page(0)]);
    let d = lopdf::Document::load_mem(&bytes).unwrap();
    assert!(d.trailer.get(b"Prev").is_err());
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("nome1"));
}

#[test]
fn delete_first_page_renumbers_targets() {
    let doc = run(&sample(), &[Op::DeletePages { pages: vec![0] }]);
    assert_eq!(doc.page_count(), 2);
    // A página girada sai letra a letra na extração.
    assert!(words(&doc, 0).replace(' ', "").contains("Paginadois"));
    assert_eq!(
        outline(&doc),
        vec![
            (0, "Capítulo 1".into(), Some(0)),
            (1, "Seção".into(), Some(1)),
            (0, "Cap 2".into(), Some(1)),
        ]
    );
    // O link da antiga página 1 apontava para a página excluída.
    assert!(page_links(&doc, 0).is_empty());
}

#[test]
fn move_reorders_and_keeps_targets() {
    let doc = run(
        &sample(),
        &[Op::MovePages {
            pages: vec![2],
            to: 0,
        }],
    );
    assert!(words(&doc, 0).contains("linha seguinte"));
    assert!(words(&doc, 1).contains("Hello"));
    assert_eq!(
        outline(&doc),
        vec![
            (0, "Capítulo 1".into(), Some(2)),
            (1, "Seção".into(), Some(0)),
            (0, "Cap 2".into(), Some(0)),
        ]
    );
    assert_eq!(page_links(&doc, 2), vec![LinkTarget::Page(1)]);
}

#[test]
fn duplicate_copies_content_and_earlier_edits() {
    let cover = |page| Op::Cover {
        page,
        rect: Rect {
            x: 10.0,
            y: 10.0,
            w: 20.0,
            h: 20.0,
        },
        color: BLACK,
    };
    let text = |page, t: &str, y: f32| Op::AddText {
        page,
        at: Point { x: 20.0, y },
        text: t.into(),
        size: 10.0,
        color: BLACK,
    };
    let original = open(sample());
    let ops = [
        text(0, "antes", 60.0),
        cover(0),
        Op::DuplicatePages { pages: vec![0] },
        text(1, "depois", 175.0),
    ];
    let doc = open(edit::build(&original, &ops).unwrap());
    assert_eq!(doc.page_count(), 4);
    let (a, b) = (words(&doc, 0), words(&doc, 1));
    assert!(a.contains("Hello") && a.contains("antes") && !a.contains("depois"));
    assert!(
        b.contains("Hello") && b.contains("antes") && b.contains("depois"),
        "{b}"
    );
    assert_eq!(
        doc.annotations(1).unwrap().len(),
        doc.annotations(0).unwrap().len()
    );
    assert_eq!(page_links(&doc, 1), page_links(&doc, 0));
    assert!(words(&doc, 2).replace(' ', "").contains("Paginadois"));
}

#[test]
fn insert_blank_and_from_another_pdf() {
    let original = open(sample());
    let other = open(many_pages(2));
    let ops = [
        Op::InsertBlank {
            at: 1,
            width: 100.0,
            height: 150.0,
        },
        Op::InsertPages { at: 4, source: 0 },
        Op::AddText {
            page: 1,
            at: Point { x: 10.0, y: 20.0 },
            text: "branca".into(),
            size: 10.0,
            color: BLACK,
        },
    ];
    let bytes = edit::build_with(&original, std::slice::from_ref(&other), &ops).unwrap();
    let doc = open(bytes);
    assert_eq!(doc.page_count(), 6);
    assert_eq!(doc.page_size(1).unwrap(), (100.0, 150.0));
    assert_eq!(words(&doc, 1), "branca");
    assert!(words(&doc, 4).contains("fimdapagina0"));
    assert!(words(&doc, 5).contains("fimdapagina1"));
    // Os destinos do original continuam certos (as páginas andaram uma).
    assert_eq!(outline(&doc)[0], (0, "Capítulo 1".into(), Some(2)));
    // Sem o documento citado, recusa.
    assert_eq!(
        edit::build(&original, &ops[1..2]),
        Err(EditError::Invalid("source"))
    );
}

#[test]
fn extract_and_merge() {
    let original = open(sample());
    let doc = open(edit::extract(&original, &[2, 0]).unwrap());
    assert_eq!(doc.page_count(), 2);
    assert!(words(&doc, 0).contains("Hello"));
    assert!(words(&doc, 1).contains("linha seguinte"));
    // "Capítulo 1" ia para a página que saiu: o filho sobe.
    assert_eq!(
        outline(&doc),
        vec![(0, "Seção".into(), Some(1)), (0, "Cap 2".into(), Some(1))]
    );
    let merged =
        open(edit::merge(&[open(many_pages(1)), open(sample()), open(many_pages(2))]).unwrap());
    assert_eq!(merged.page_count(), 6);
    assert!(words(&merged, 0).contains("fimdapagina0"));
    assert!(words(&merged, 1).contains("Hello"));
    assert!(words(&merged, 5).contains("fimdapagina1"));
    // Links internos do documento inserido seguem as páginas dele.
    assert_eq!(page_links(&merged, 2), vec![LinkTarget::Page(1)]);
}

#[test]
fn text_runs_follow_the_page_positions() {
    let original = open(sample());
    let ops = [Op::MovePages {
        pages: vec![2],
        to: 0,
    }];
    let runs = edit::text_runs(&original, &ops, 0).unwrap();
    assert!(runs.iter().any(|r| r.text.contains("linha seguinte")));
}

/// Duas páginas: a 0 com o campo fundido `nome`; a 1 com `pessoa.email`.
fn form_pdf() -> Vec<u8> {
    build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R /AcroForm 10 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 5 0 R \
                 /Annots [20 0 R] >>",
            ),
            obj(
                4,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 5 0 R \
                 /Annots [21 0 R] >>",
            ),
            stream(5, "0.9 g 0 0 300 400 re f"),
            obj(
                10,
                "<< /Fields [20 0 R 22 0 R] /DA (/Helv 0 Tf 0 g) \
                 /DR << /Font << /Helv 11 0 R >> >> >>",
            ),
            obj(
                11,
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
            ),
            obj(
                20,
                "<< /Type /Annot /Subtype /Widget /P 3 0 R /FT /Tx /T (nome) \
                 /Rect [20 340 200 360] /DA (/Helv 12 Tf 0 g) /V (Ana) >>",
            ),
            obj(22, "<< /T (pessoa) /Kids [23 0 R] >>"),
            obj(23, "<< /T (email) /FT /Tx /Parent 22 0 R /Kids [21 0 R] >>"),
            obj(
                21,
                "<< /Type /Annot /Subtype /Widget /P 4 0 R /Parent 23 0 R /Rect [20 280 200 330] >>",
            ),
        ],
        "",
    )
}

fn field_names(doc: &Document, page: usize) -> Vec<(String, String)> {
    doc.fields(page)
        .unwrap()
        .into_iter()
        .map(|f| (f.name, f.text))
        .collect()
}

#[test]
fn duplicated_widgets_share_the_field_and_deleted_ones_leave_the_form() {
    let original = open(form_pdf());
    let ops = [
        Op::DuplicatePages { pages: vec![0] },
        Op::SetField {
            name: "nome".into(),
            value: FieldValue::Text { text: "Bia".into() },
        },
        Op::DeletePages { pages: vec![2] },
    ];
    let bytes = edit::build(&original, &ops).unwrap();
    let doc = open(bytes.clone());
    assert_eq!(doc.page_count(), 2);
    assert_eq!(field_names(&doc, 0), vec![("nome".into(), "Bia".into())]);
    assert_eq!(field_names(&doc, 1), vec![("nome".into(), "Bia".into())]);
    // `pessoa.email` só tinha widget na página excluída.
    let d = lopdf::Document::load_mem(&bytes).unwrap();
    let form = d
        .catalog()
        .unwrap()
        .get(b"AcroForm")
        .and_then(|f| d.dereference(f))
        .unwrap()
        .1
        .as_dict()
        .unwrap()
        .clone();
    let fields = form.get(b"Fields").unwrap().as_array().unwrap();
    assert_eq!(fields.len(), 1);
    let field = d.get_dictionary(fields[0].as_reference().unwrap()).unwrap();
    assert_eq!(field.get(b"Kids").unwrap().as_array().unwrap().len(), 2);
}

#[test]
fn inserted_form_fields_join_the_document() {
    let original = open(sample());
    let form = open(form_pdf());
    let doc = open(
        edit::build_with(
            &original,
            std::slice::from_ref(&form),
            &[Op::InsertPages { at: 3, source: 0 }],
        )
        .unwrap(),
    );
    assert_eq!(doc.page_count(), 5);
    assert_eq!(field_names(&doc, 3), vec![("nome".into(), "Ana".into())]);
    assert_eq!(
        field_names(&doc, 4),
        vec![("pessoa.email".into(), String::new())]
    );
}

/// Uma página com o widget fundido `grupo.nome` (campo terminal com pai) e
/// `/DR` sem a Helvetica.
fn nested_form_pdf() -> Vec<u8> {
    build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R /AcroForm 10 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 5 0 R \
                 /Annots [20 0 R] >>",
            ),
            stream(5, "0.9 g 0 0 300 400 re f"),
            obj(
                10,
                "<< /Fields [22 0 R] /DR << /Font << /ZaDb 11 0 R >> >> >>",
            ),
            obj(
                11,
                "<< /Type /Font /Subtype /Type1 /BaseFont /ZapfDingbats >>",
            ),
            obj(22, "<< /T (grupo) /Kids [20 0 R] >>"),
            obj(
                20,
                "<< /Type /Annot /Subtype /Widget /P 3 0 R /Parent 22 0 R /FT /Tx /T (nome) \
                 /Rect [20 340 200 360] /DA (/ZaDb 12 Tf 0 g) /V (Ana) >>",
            ),
        ],
        "",
    )
}

#[test]
fn duplicated_nested_merged_widget_stays_one_field() {
    let original = open(nested_form_pdf());
    let bytes = edit::build(&original, &[Op::DuplicatePages { pages: vec![0] }]).unwrap();
    let doc = open(bytes.clone());
    assert_eq!(
        field_names(&doc, 0),
        vec![("grupo.nome".into(), "Ana".into())]
    );
    assert_eq!(
        field_names(&doc, 1),
        vec![("grupo.nome".into(), "Ana".into())]
    );
    let d = lopdf::Document::load_mem(&bytes).unwrap();
    let catalog = d.catalog().unwrap();
    let form = d
        .dereference(catalog.get(b"AcroForm").unwrap())
        .unwrap()
        .1
        .as_dict()
        .unwrap();
    let fields = form.get(b"Fields").unwrap().as_array().unwrap();
    let grupo = d.get_dictionary(fields[0].as_reference().unwrap()).unwrap();
    let kids = grupo.get(b"Kids").unwrap().as_array().unwrap();
    assert_eq!(kids.len(), 1);
    let nome = d.get_dictionary(kids[0].as_reference().unwrap()).unwrap();
    assert_eq!(nome.get(b"Kids").unwrap().as_array().unwrap().len(), 2);
}

#[test]
fn inserted_form_brings_missing_fonts() {
    let original = open(nested_form_pdf());
    let bytes = edit::build_with(
        &original,
        &[open(form_pdf())],
        &[Op::InsertPages { at: 1, source: 0 }],
    )
    .unwrap();
    let d = lopdf::Document::load_mem(&bytes).unwrap();
    let form = d
        .dereference(d.catalog().unwrap().get(b"AcroForm").unwrap())
        .unwrap()
        .1
        .as_dict()
        .unwrap();
    let dr = d
        .dereference(form.get(b"DR").unwrap())
        .unwrap()
        .1
        .as_dict()
        .unwrap();
    let fonts = d
        .dereference(dr.get(b"Font").unwrap())
        .unwrap()
        .1
        .as_dict()
        .unwrap();
    assert!(fonts.has(b"ZaDb") && fonts.has(b"Helv"));
    let doc = open(bytes);
    assert_eq!(field_names(&doc, 1), vec![("nome".into(), "Ana".into())]);
}

/// R30: 500 páginas com anotações; gravação incremental até 2 s e
/// reescrita (páginas) até 10 s, no mesmo processo que o trabalhador.
#[test]
#[ignore = "medição de desempenho: rodar com --release"]
fn five_hundred_pages_save_within_limits() {
    use papeo_pdf::edit::{AnnotKind, Annotation, ShapeKind};
    use std::time::Instant;
    let doc = open(many_pages(500));
    let shape = |page| Op::AddAnnotation {
        page,
        annotation: Annotation {
            kind: AnnotKind::Shape {
                kind: ShapeKind::Rectangle,
                rect: Rect {
                    x: 50.0,
                    y: 50.0,
                    w: 100.0,
                    h: 60.0,
                },
                width: 2.0,
                fill: None,
            },
            color: BLACK,
            author: None,
        },
    };
    let annotated: Vec<Op> = (0..500).step_by(5).map(shape).collect();
    let start = Instant::now();
    let bytes = edit::build(&doc, &annotated).unwrap();
    let incremental = start.elapsed();
    let edited = open(bytes);
    let mut ops = annotated.clone();
    ops.push(Op::MovePages {
        pages: vec![499],
        to: 0,
    });
    ops.push(Op::DeletePages {
        pages: vec![10, 20, 30],
    });
    ops.push(Op::RotatePages {
        pages: (0..100).collect(),
        quarters: 1,
    });
    let start = Instant::now();
    let rewritten = edit::build(&doc, &ops).unwrap();
    let rewrite = start.elapsed();
    let extract_start = Instant::now();
    let extracted = edit::extract(&edited, &(0..250).collect::<Vec<_>>()).unwrap();
    let extract = extract_start.elapsed();
    eprintln!(
        "500 páginas: incremental {incremental:?}, reescrita {rewrite:?}, extrair 250 {extract:?}"
    );
    assert_eq!(open(rewritten).page_count(), 497);
    assert_eq!(open(extracted).page_count(), 250);
    assert!(
        incremental.as_secs_f32() < 2.0,
        "incremental {incremental:?}"
    );
    assert!(rewrite.as_secs_f32() < 10.0, "reescrita {rewrite:?}");
}

/// Duas páginas com anexo, scripts, ação de abertura, `/Info` e `/Metadata`.
fn active_pdf() -> Vec<u8> {
    build(
        &[
            obj(
                1,
                "<< /Type /Catalog /Pages 2 0 R /OpenAction 50 0 R /AA << /WC 50 0 R >> \
                 /AF [40 0 R] /Metadata 60 0 R \
                 /Names << /EmbeddedFiles 41 0 R /JavaScript 42 0 R >> >>",
            ),
            obj(2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 6 0 R >>",
            ),
            obj(
                4,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 6 0 R >>",
            ),
            stream(6, "BT /F1 12 Tf 20 100 Td (x) Tj ET"),
            obj(40, "<< /Type /Filespec /F (a.txt) /EF << /F 43 0 R >> >>"),
            obj(41, "<< /Names [(a.txt) 40 0 R] >>"),
            obj(42, "<< /Names [(js) 50 0 R] >>"),
            stream(43, "SEGREDO-ANEXO"),
            obj(50, "<< /S /JavaScript /JS (app.alert) >>"),
            obj(
                60,
                "<< /Type /Metadata /Subtype /XML /Length 4 >>\nstream\nMETA\nendstream",
            ),
            obj(61, "<< /Title (Titulo) >>"),
        ],
        "/Info 61 0 R",
    )
}

#[test]
fn extract_drops_attachments_scripts_and_open_action_but_keeps_info() {
    let out = edit::extract(&open(active_pdf()), &[0]).unwrap();
    let d = lopdf::Document::load_mem(&out).unwrap();
    let catalog = d.catalog().unwrap();
    for key in [b"OpenAction".as_slice(), b"AA", b"AF"] {
        assert!(!catalog.has(key), "{}", String::from_utf8_lossy(key));
    }
    if let Ok(names) = catalog.get(b"Names").and_then(|n| d.dereference(n)) {
        let names = names.1.as_dict().unwrap();
        assert!(!names.has(b"EmbeddedFiles") && !names.has(b"JavaScript"));
    }
    let text = String::from_utf8_lossy(&out);
    assert!(!text.contains("SEGREDO-ANEXO") && !text.contains("app.alert"));
    assert!(catalog.has(b"Metadata"));
    assert!(d.trailer.has(b"Info"));
    assert!(text.contains("Titulo"));
    // Reorganizar no próprio documento não mexe nisso.
    let moved = edit::build(&open(active_pdf()), &[Op::DeletePages { pages: vec![1] }]);
    let moved = lopdf::Document::load_mem(&moved.unwrap()).unwrap();
    assert!(moved.catalog().unwrap().has(b"OpenAction"));
}

#[test]
fn merge_drops_structure_references_of_imported_pages() {
    let other = build(
        &[
            obj(
                1,
                "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 70 0 R >>",
            ),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 6 0 R \
                 /StructParents 0 /Tabs /S /Annots [30 0 R] >>",
            ),
            stream(6, "BT /F1 12 Tf 20 100 Td (y) Tj ET"),
            obj(
                30,
                "<< /Type /Annot /Subtype /Text /Rect [0 0 10 10] /StructParent 1 >>",
            ),
            obj(70, "<< /Type /StructTreeRoot /ParentTree << /Nums [] >> >>"),
        ],
        "",
    );
    let out = edit::merge(&[open(many_pages(1)), open(other)]).unwrap();
    let d = lopdf::Document::load_mem(&out).unwrap();
    let pages: Vec<_> = d.get_pages().into_values().collect();
    assert_eq!(pages.len(), 2);
    let page = d.get_dictionary(pages[1]).unwrap();
    assert!(!page.has(b"StructParents") && !page.has(b"Tabs"));
    for o in d.objects.values() {
        if let Ok(dict) = o.as_dict() {
            assert!(!dict.has(b"StructParent") && !dict.has(b"StructParents"));
        }
    }
}
