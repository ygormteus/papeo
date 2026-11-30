//! Testes do leitor de PDF sobre arquivos montados em código (spec 36).

mod common;

use common::{build, obj, sample};
use papeo_pdf::{Document, Error, LinkTarget};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

fn open() -> Document {
    Document::open(sample()).expect("abre o exemplo")
}

fn near(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
}

// ---------- C1: abertura ----------

#[test]
fn document_is_send_and_sync() {
    fn check<T: Send + Sync>() {}
    check::<Document>();
}

#[test]
fn opens_and_counts_pages() {
    assert_eq!(open().page_count(), 3);
}

#[test]
fn rejects_what_is_not_a_pdf() {
    assert_eq!(Document::open(vec![]).err(), Some(Error::NotPdf));
    assert_eq!(
        Document::open(b"PK\x03\x04 isto e um zip".to_vec()).err(),
        Some(Error::NotPdf)
    );
    assert_eq!(Document::open(vec![0xAB; 5000]).err(), Some(Error::NotPdf));
}

#[test]
fn header_only_or_garbage_after_header_is_corrupt() {
    for bytes in [
        b"%PDF-1.7\n".to_vec(),
        b"%PDF-1.7\n\x00\x01\x02 lixo sem objetos".to_vec(),
    ] {
        assert!(
            matches!(
                Document::open(bytes),
                Err(Error::Corrupt(_) | Error::NoPage)
            ),
            "esperava Corrupt ou NoPage"
        );
    }
}

#[test]
fn password_protected_asks_for_the_password() {
    let zeros = "0".repeat(64);
    let pdf = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>"),
        ],
        &format!(
            "/Encrypt << /Filter /Standard /V 1 /R 2 /O <{zeros}> /U <{zeros}> /P -4 >> \
             /ID [<00000000000000000000000000000000> <00000000000000000000000000000000>]"
        ),
    );
    assert_eq!(Document::open(pdf).err(), Some(Error::Encrypted));
}

#[test]
fn document_without_pages_says_so() {
    let pdf = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [] /Count 0 >>"),
        ],
        "",
    );
    assert_eq!(Document::open(pdf).err(), Some(Error::NoPage));
}

#[test]
fn page_out_of_range_and_bad_scale_are_errors() {
    let d = open();
    assert_eq!(d.page_size(3), Err(Error::PageOutOfRange(3)));
    assert_eq!(d.text(9).err(), Some(Error::PageOutOfRange(9)));
    assert_eq!(d.links(3).err(), Some(Error::PageOutOfRange(3)));
    assert_eq!(d.render(0, 0.0).err(), Some(Error::BadScale));
    assert_eq!(d.render(0, f32::NAN).err(), Some(Error::BadScale));
    assert_eq!(d.render(0, -1.0).err(), Some(Error::BadScale));
}

#[test]
fn malformed_input_never_panics() {
    let good = sample();
    let exercise = |bytes: Vec<u8>, render: bool| {
        if let Ok(d) = Document::open(bytes) {
            let _ = d.outline();
            for i in 0..d.page_count() {
                let _ = d.page_size(i);
                let _ = d.text(i);
                let _ = d.links(i);
                if render {
                    let _ = d.render(i, 0.5);
                }
            }
            let _ = d.find_all("hello", &AtomicBool::new(false), |_, _| {});
        }
    };
    // Truncado em todos os tamanhos.
    for n in 0..good.len() {
        exercise(good[..n].to_vec(), n % 61 == 0);
    }
    // Um byte estragado de cada vez (de 3 em 3).
    for i in (0..good.len()).step_by(3) {
        for fill in [0x00, 0xFF, b'<'] {
            let mut b = good.clone();
            b[i] = fill;
            exercise(b, i % 99 == 0);
        }
    }
    // Lixo com cabeçalho.
    for seed in 0..20u8 {
        let mut b = b"%PDF-1.4\n".to_vec();
        b.extend((0..2000u32).map(|k| (k as u8).wrapping_mul(seed.wrapping_add(7)) ^ 0x5A));
        exercise(b, true);
    }
}

// ---------- C2: tamanho, rotação e desenho ----------

#[test]
fn page_sizes_include_rotation() {
    let d = open();
    assert_eq!(d.page_size(0), Ok((200.0, 300.0)));
    assert_eq!(d.page_size(1), Ok((200.0, 300.0))); // 300x200 girada 90
    assert_eq!(d.page_size(2), Ok((300.0, 200.0)));
}

#[test]
fn render_has_the_right_size_and_dark_pixels_only_where_there_is_text() {
    let d = open();
    let r = d.render(0, 2.0).unwrap();
    assert_eq!((r.width, r.height), (400, 600));
    assert_eq!(r.rgba.len(), 400 * 600 * 4);
    assert!(
        r.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255),
        "imagem opaca"
    );
    let dark = |x0: usize, y0: usize, x1: usize, y1: usize| {
        (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .filter(|&(x, y)| r.rgba[(y * 400 + x) * 4] < 128)
            .count()
    };
    // "Hello World" em 24 pt, linha de base em y = 50 pt (100 px).
    assert!(dark(40, 60, 300, 110) > 100);
    // Rodapé vazio.
    assert_eq!(dark(0, 500, 400, 600), 0);
    // Fundo branco.
    assert_eq!(&r.rgba[..4], &[255, 255, 255, 255]);
}

#[test]
fn rotated_page_renders_with_swapped_size() {
    let r = open().render(1, 1.0).unwrap();
    assert_eq!((r.width, r.height), (200, 300));
}

#[test]
fn png_is_valid_rgb_with_the_same_size() {
    let d = open();
    let png_bytes = d.render_png(0, 1.5).unwrap();
    assert_eq!(&png_bytes[..8], b"\x89PNG\r\n\x1a\n");
    let mut reader = png::Decoder::new(std::io::Cursor::new(&png_bytes))
        .read_info()
        .unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!((info.width, info.height), (300, 450));
    assert_eq!(info.color_type, png::ColorType::Rgb);
    // Mesmos pixels do `render` (menos o canal alfa).
    let raw = d.render(0, 1.5).unwrap();
    let rgb: Vec<u8> = raw
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    assert_eq!(&buf[..rgb.len()], &rgb[..]);
}

#[test]
fn pixel_limit_refuses_huge_images() {
    let d = open();
    // 200x300 a 100x = 20 000 x 30 000 px: acima de 40 megapixels.
    assert_eq!(d.render(0, 100.0).err(), Some(Error::TooLarge));
    assert_eq!(d.render_png(0, 100.0).err(), Some(Error::TooLarge));
    // Lado acima de 65 535 px.
    assert_eq!(d.render(0, 1000.0).err(), Some(Error::TooLarge));
    // Abaixo do limite passa: 200x300 a 20x = 24 megapixels.
    assert!(d.render(0, 20.0).is_ok());
}

// ---------- C3: texto ----------

#[test]
fn text_has_lines_words_spaces_and_rects() {
    let t = open().text(0).unwrap();
    let plain = t.plain_text();
    let lines: Vec<&str> = plain.lines().collect();
    assert_eq!(lines[0], "Hello World", "{plain:?}");
    // "Hel" colado em "lo" (-20), vão de 3,6 pt antes de "mundo" (-300).
    assert_eq!(lines[1], "Hello mundo", "{plain:?}");
    // Texto invisível (modo 3, OCR) entra; texto fora da página sai.
    assert_eq!(lines[2], "Texto invisivel", "{plain:?}");
    assert_eq!(lines.len(), 3, "{plain:?}");
    let w = &t.words[0];
    assert_eq!(w.text, "Hello");
    // 24 pt, origem em x=20; linha de base em y=50 pt do topo.
    assert!((w.rect[0] - 20.0).abs() < 0.5, "{:?}", w.rect);
    assert!(w.rect[1] < 50.0 && w.rect[3] > 50.0, "{:?}", w.rect);
    assert!(w.rect[2] > 60.0 && w.rect[2] < 90.0, "{:?}", w.rect);
    assert!(t.lines.iter().all(|l| !l.rtl));
}

#[test]
fn accented_text_comes_out_in_unicode() {
    let d = open();
    assert_eq!(
        d.page_plain_text(2).unwrap(),
        "Café Açúcar doce\nlinha seguinte"
    );
}

// ---------- C4: busca ----------

#[test]
fn find_ignores_case_and_accents() {
    let d = open();
    for q in ["cafe", "CAFÉ", "acucar", "AÇÚCAR doce"] {
        let hits = d.find_in_page(2, q).unwrap();
        assert_eq!(hits.len(), 1, "{q}");
        assert_eq!(hits[0].page, 2);
        assert_eq!(hits[0].rects.len(), 1);
    }
    assert!(d.find_in_page(2, "zzz").unwrap().is_empty());
    assert!(d.find_in_page(2, "   ").unwrap().is_empty());
}

#[test]
fn find_crosses_words_and_lines() {
    let d = open();
    let one_line = d.find_in_page(2, "acucar   doce").unwrap();
    assert_eq!(one_line.len(), 1);
    assert_eq!(one_line[0].rects.len(), 1);
    let two_lines = d.find_in_page(2, "doce linha").unwrap();
    assert_eq!(two_lines.len(), 1);
    assert_eq!(two_lines[0].rects.len(), 2);
    // A segunda linha está abaixo da primeira.
    assert!(two_lines[0].rects[1][1] > two_lines[0].rects[0][1]);
}

#[test]
fn find_all_reports_each_page_and_can_be_cancelled() {
    let d = open();
    let mut seen = Vec::new();
    let done = d.find_all("hello", &AtomicBool::new(false), |p, h| {
        seen.push((p, h.len()))
    });
    assert!(done);
    assert_eq!(seen, [(0, 2), (1, 0), (2, 0)]);

    // Cancelar no meio: para antes da página seguinte.
    let cancel = AtomicBool::new(false);
    let mut calls = 0;
    let done = d.find_all("hello", &cancel, |_, _| {
        calls += 1;
        cancel.store(true, Ordering::Relaxed);
    });
    assert!(!done);
    assert_eq!(calls, 1);

    // Já cancelada: nem começa.
    let mut calls = 0;
    assert!(!d.find_all("hello", &AtomicBool::new(true), |_, _| calls += 1));
    assert_eq!(calls, 0);
}

// ---------- C5: sumário e links ----------

#[test]
fn outline_has_two_levels_and_named_destinations() {
    let d = open();
    let o = d.outline();
    assert_eq!(o.len(), 2);
    assert_eq!(o[0].title, "Capítulo 1");
    assert_eq!(o[0].page, Some(1));
    assert_eq!(o[0].children.len(), 1);
    assert_eq!(o[0].children[0].title, "Seção"); // UTF-16BE
    assert_eq!(o[0].children[0].page, Some(2)); // destino nomeado
    assert!(o[0].children[0].children.is_empty());
    assert_eq!(o[1].title, "Cap 2");
    assert_eq!(o[1].page, Some(2)); // /A /GoTo
}

#[test]
fn outline_without_outlines_is_empty() {
    let pdf = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>"),
        ],
        "",
    );
    let d = Document::open(pdf).unwrap();
    assert!(d.outline().is_empty());
}

#[test]
fn outline_cycles_terminate() {
    let pdf = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R /Outlines 10 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>"),
            obj(10, "<< /Type /Outlines /First 11 0 R /Last 11 0 R >>"),
            // Irmão que aponta para si e filho que aponta para o pai.
            obj(
                11,
                "<< /Title (A) /Next 11 0 R /First 11 0 R /Dest [3 0 R /Fit] >>",
            ),
        ],
        "",
    );
    let d = Document::open(pdf).unwrap();
    let o = d.outline();
    assert_eq!(o.len(), 1);
    assert_eq!(o[0].page, Some(0));
    let mut depth = 0;
    let mut cur = &o[0];
    while let Some(c) = cur.children.first() {
        depth += 1;
        cur = c;
    }
    assert!(depth <= 32, "profundidade {depth}");
}

#[test]
fn links_to_pages_and_uris_with_rects_in_page_space() {
    let d = open();
    let links = d.links(0).unwrap();
    // O link de lançar programa e a anotação de texto ficam de fora.
    assert_eq!(links.len(), 3, "{links:?}");
    assert_eq!(
        links[0].target,
        LinkTarget::Uri("https://exemplo.com/a".into())
    );
    // PDF [20 240 120 270] numa página de 300 pt: topo = 300 - 270.
    assert!(
        near(links[0].rect, [20.0, 30.0, 120.0, 60.0]),
        "{:?}",
        links[0].rect
    );
    assert_eq!(links[1].target, LinkTarget::Page(2)); // /Dest direto
    assert_eq!(links[2].target, LinkTarget::Page(2)); // /GoTo nomeado
    assert!(d.links(2).unwrap().is_empty());
}

#[test]
fn link_rect_follows_page_rotation() {
    // [10 20 50 60] na página 300x200 girada 90 graus vira x=y, y=x.
    let links = open().links(1).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].target, LinkTarget::Page(0));
    assert!(
        near(links[0].rect, [20.0, 10.0, 60.0, 50.0]),
        "{:?}",
        links[0].rect
    );
}

// ---------- limites contra PDFs hostis ----------

#[test]
fn shared_huge_title_in_mutually_referring_nodes_stays_small() {
    let big = format!("({})", "A".repeat(2_000_000));
    let pdf = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R /Outlines 10 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>"),
            obj(10, "<< /Type /Outlines /First 11 0 R /Last 12 0 R >>"),
            obj(11, "<< /Title 13 0 R /First 12 0 R /Next 12 0 R >>"),
            obj(12, "<< /Title 13 0 R /First 11 0 R /Next 11 0 R >>"),
            obj(13, &big),
        ],
        "",
    );
    let t = Instant::now();
    let d = Document::open(pdf).unwrap();
    let o = d.outline();
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    fn count(items: &[papeo_pdf::OutlineItem]) -> usize {
        items.iter().map(|i| 1 + count(&i.children)).sum()
    }
    // Cada nó entra uma vez no sumário inteiro, e o título é cortado.
    assert!(count(o) <= 2, "{} itens", count(o));
    assert!(o[0].title.chars().count() <= 1024);
}

#[test]
fn self_referring_kids_in_the_name_tree_terminate() {
    let kids = "20 0 R ".repeat(50_000);
    let pdf = build(
        &[
            obj(
                1,
                "<< /Type /Catalog /Pages 2 0 R /Outlines 10 0 R /Names << /Dests 20 0 R >> >>",
            ),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>"),
            obj(10, "<< /Type /Outlines /First 11 0 R /Last 11 0 R >>"),
            obj(11, "<< /Title (A) /Dest (a) >>"),
            obj(
                20,
                &format!("<< /Kids [{kids}] /Names [(a) [3 0 R /Fit]] >>"),
            ),
        ],
        "",
    );
    let t = Instant::now();
    let d = Document::open(pdf).unwrap();
    let o = d.outline();
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    assert_eq!(o.len(), 1);
    assert_eq!(o[0].page, Some(0)); // o par do nó raiz ainda vale
}

#[test]
fn only_http_https_and_mailto_links_survive() {
    let uris = [
        "https://exemplo.com/",
        "HTTP://Exemplo.com/x",
        "mailto:alguem@exemplo.com",
        "javascript:alert(1)",
        "file:///C:/Windows/win.ini",
        "smb://servidor/pasta",
        "data:text/html,<b>x</b>",
        "www.exemplo.com",
        "http://exemplo.com/\u{202E}gpj.exe",
        "http://exemplo.com/\u{2066}x",
        "http://exemplo.com/a\u{1}b",
    ];
    let mut objs = vec![
        obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
        obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
    ];
    let annots: Vec<String> = (0..uris.len()).map(|k| format!("{} 0 R", 10 + k)).collect();
    objs.push(obj(
        3,
        &format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [{}] >>",
            annots.join(" ")
        ),
    ));
    for (k, u) in uris.iter().enumerate() {
        objs.push(obj(
            10 + k as u32,
            &format!(
                "<< /Type /Annot /Subtype /Link /Rect [0 0 10 10] /A << /S /URI /URI ({u}) >> >>"
            ),
        ));
    }
    let d = Document::open(build(&objs, "")).unwrap();
    let got: Vec<String> = d
        .links(0)
        .unwrap()
        .into_iter()
        .map(|l| match l.target {
            LinkTarget::Uri(u) => u,
            LinkTarget::Page(_) => panic!("link de página inesperado"),
        })
        .collect();
    assert_eq!(
        got,
        [
            "https://exemplo.com/",
            "HTTP://Exemplo.com/x",
            "mailto:alguem@exemplo.com"
        ]
    );
}

#[test]
fn find_range_searches_only_the_given_pages() {
    let d = open();
    let run = |range: std::ops::Range<usize>| {
        let mut seen = Vec::new();
        let done = d.find_range("hello", range, &AtomicBool::new(false), |p, h| {
            seen.push((p, h.len()))
        });
        assert!(done);
        seen
    };
    assert_eq!(run(0..1), [(0, 2)]);
    assert_eq!(run(1..3), [(1, 0), (2, 0)]);
    // Faixa além do fim é cortada; faixa vazia não chama nada.
    assert_eq!(run(2..99), [(2, 0)]);
    assert_eq!(run(3..3), []);
}

// ---------- R15: documento longo ----------

#[test]
fn five_hundred_pages_open_and_reach_the_last_page() {
    let doc = Document::open(common::many_pages(500)).expect("abre");
    assert_eq!(doc.page_count(), 500);
    assert!(doc.render_png(499, 0.5).is_ok());
    let text = doc.text(499).expect("texto");
    assert!(text.words.iter().any(|w| w.text == "fimdapagina499"));
}

/// R15 em build otimizado: `cargo test -p papeo-pdf --release -- --ignored`.
/// Abrir e desenhar a primeira página (escala 1,5, a da tela comum) em até
/// 2 s; a busca percorre as 500 páginas.
#[test]
#[ignore = "medição de desempenho: rodar com --release"]
fn five_hundred_pages_first_page_within_two_seconds() {
    let bytes = common::many_pages(500);
    let start = Instant::now();
    let doc = Document::open(bytes).expect("abre");
    let png = doc.render_png(0, 1.5).expect("primeira página");
    let first = start.elapsed();
    assert!(png.starts_with(b"\x89PNG"));
    let start = Instant::now();
    let mut pages = 0;
    let done = doc.find_all("fimdapagina", &AtomicBool::new(false), |_, hits| {
        pages += usize::from(!hits.is_empty());
    });
    let find = start.elapsed();
    println!("500 páginas: primeira página em {first:?}; busca em {find:?}");
    assert!(done && pages == 500, "busca: {pages} páginas");
    assert!(
        first < Duration::from_secs(2),
        "primeira página em {first:?}"
    );
}
