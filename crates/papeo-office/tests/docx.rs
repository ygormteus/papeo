//! Spec 50, etapas 1 e 2: leitura e gravação de `.docx`. Pacotes montados à
//! mão, com dados sintéticos.

use std::io::{Cursor, Write};

use papeo_office::docx::*;
use papeo_office::Error;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const NS: &str = concat!(
    r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
    r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
    r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
    r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" "#,
    r#"xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" "#,
    r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" "#,
    r#"xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" "#,
    r#"xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" "#,
    r#"xmlns:v="urn:schemas-microsoft-com:vml""#
);
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAIN_CT: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";

fn zip_of(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, content) in parts {
        w.start_file(name.as_str(), opts).unwrap();
        w.write_all(content).unwrap();
    }
    w.finish().unwrap().into_inner()
}

#[derive(Default)]
struct Pkg {
    body: String,
    styles: Option<String>,
    numbering: Option<String>,
    settings: Option<String>,
    theme: Option<String>,
    footnotes: Option<String>,
    comments: Option<String>,
    /// (id, tipo, alvo, externo)
    rels: Vec<(&'static str, &'static str, &'static str, bool)>,
    parts: Vec<(String, Vec<u8>)>,
    main_ct: Option<&'static str>,
}

impl Pkg {
    fn new(body: &str) -> Pkg {
        Pkg {
            body: body.into(),
            ..Pkg::default()
        }
    }

    fn document(&self) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {NS}><w:body>{}</w:body></w:document>"#,
            self.body
        )
    }

    fn build(&self) -> Vec<u8> {
        let mut rels = String::new();
        let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
        let mut n = 0;
        let mut add = |kind: &str, name: &str, xml: &Option<String>, parts: &mut Vec<_>| {
            if let Some(x) = xml {
                n += 1;
                rels.push_str(&format!(
                    r#"<Relationship Id="rIdx{n}" Type="{REL}/{kind}" Target="{name}"/>"#
                ));
                parts.push((format!("word/{name}"), x.clone().into_bytes()));
            }
        };
        add("styles", "styles.xml", &self.styles, &mut parts);
        add("numbering", "numbering.xml", &self.numbering, &mut parts);
        add("settings", "settings.xml", &self.settings, &mut parts);
        add("theme", "theme/theme1.xml", &self.theme, &mut parts);
        add("footnotes", "footnotes.xml", &self.footnotes, &mut parts);
        add("comments", "comments.xml", &self.comments, &mut parts);
        for (id, kind, target, external) in &self.rels {
            let mode = if *external {
                r#" TargetMode="External""#
            } else {
                ""
            };
            rels.push_str(&format!(
                r#"<Relationship Id="{id}" Type="{REL}/{kind}" Target="{target}"{mode}/>"#
            ));
        }
        let ct = self.main_ct.unwrap_or(MAIN_CT);
        let mut all = vec![
            (
                "[Content_Types].xml".to_string(),
                format!(
                    r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/word/document.xml" ContentType="{ct}"/></Types>"#
                )
                .into_bytes(),
            ),
            (
                "_rels/.rels".to_string(),
                format!(
                    r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/></Relationships>"#
                )
                .into_bytes(),
            ),
            ("word/document.xml".to_string(), self.document().into_bytes()),
            (
                "word/_rels/document.xml.rels".to_string(),
                format!(
                    r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#
                )
                .into_bytes(),
            ),
        ];
        all.extend(parts);
        all.extend(self.parts.iter().cloned());
        zip_of(&all)
    }

    fn open(&self) -> Document {
        Document::open(self.build()).unwrap()
    }
}

fn styles_xml(inner: &str) -> String {
    format!(
        r#"<w:styles {NS}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:asciiTheme="minorHAnsi" w:hAnsiTheme="minorHAnsi"/><w:sz w:val="22"/><w:lang w:val="pt-BR"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>
<w:style w:type="paragraph" w:styleId="Ttulo1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="9"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="240" w:after="0"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi"/><w:b/><w:color w:val="2F5496"/><w:sz w:val="32"/></w:rPr></w:style>
<w:style w:type="character" w:styleId="Forte"><w:name w:val="Strong"/><w:rPr><w:b/><w:i/></w:rPr></w:style>
<w:style w:type="table" w:default="1" w:styleId="TabelaNormal"><w:name w:val="Normal Table"/></w:style>
<w:style w:type="table" w:styleId="Grade"><w:name w:val="Table Grid"/><w:basedOn w:val="TabelaNormal"/><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="4" w:color="auto"/><w:left w:val="single" w:sz="4"/><w:bottom w:val="single" w:sz="4"/><w:right w:val="single" w:sz="4"/><w:insideH w:val="single" w:sz="4"/><w:insideV w:val="single" w:sz="4"/></w:tblBorders></w:tblPr></w:style>
{inner}</w:styles>"#
    )
}

const THEME: &str = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:fontScheme name="x"><a:majorFont><a:latin typeface="Aptos Display"/><a:ea typeface=""/></a:majorFont><a:minorFont><a:latin typeface="Aptos"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#;

fn paragraphs(blocks: &[Block]) -> Vec<&Paragraph> {
    blocks
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph(p) => Some(p),
            _ => None,
        })
        .collect()
}

fn text(p: &Paragraph) -> String {
    p.items
        .iter()
        .map(|i| match i {
            Inline::Text { text, .. } => text.clone(),
            Inline::Tab { .. } => "\t".into(),
            Inline::Break { .. } => "\n".into(),
            Inline::Kept { text, .. } => format!("[{text}]"),
            Inline::Image { .. } => "[img]".into(),
            Inline::NoteRef { number, .. } => format!("^{number}"),
            _ => String::new(),
        })
        .collect()
}

fn texts(p: &Paragraph) -> Vec<(&str, &RunFmt)> {
    p.items
        .iter()
        .filter_map(|i| match i {
            Inline::Text { text, fmt, .. } => Some((text.as_str(), fmt)),
            _ => None,
        })
        .collect()
}

#[test]
fn formatting_is_inherited_like_word() {
    let mut pkg = Pkg::new(concat!(
        r#"<w:p><w:pPr><w:pStyle w:val="Ttulo1"/></w:pPr><w:r><w:t>Relatório</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:jc w:val="center"/><w:ind w:left="720" w:hanging="360"/><w:spacing w:before="120" w:line="360" w:lineRule="auto"/></w:pPr>"#,
        r#"<w:r><w:t xml:space="preserve">Texto </w:t></w:r>"#,
        r#"<w:r><w:rPr><w:b/><w:color w:val="ff0000"/></w:rPr><w:t>negrito</w:t></w:r>"#,
        r#"<w:r><w:rPr><w:rStyle w:val="Forte"/><w:i w:val="0"/></w:rPr><w:t>forte</w:t></w:r>"#,
        r#"<w:r><w:rPr><w:highlight w:val="yellow"/><w:u w:val="double"/><w:vertAlign w:val="superscript"/><w:rFonts w:ascii="Arial"/><w:sz w:val="18"/></w:rPr><w:t>a&amp;b</w:t><w:tab/><w:t>c</w:t></w:r>"#,
        r#"</w:p>"#,
        r#"<w:p/>"#,
    ));
    pkg.styles = Some(styles_xml(""));
    pkg.theme = Some(THEME.into());
    let doc = pkg.open();
    let ps = paragraphs(doc.body());
    assert_eq!(ps.len(), 3);

    let h = ps[0];
    assert_eq!(h.style.as_deref(), Some("Ttulo1"));
    assert_eq!(h.fmt.outline, Some(0));
    assert!(h.fmt.keep_next);
    assert_eq!(h.fmt.space_before, 240);
    assert_eq!(h.fmt.space_after, 0);
    let (t, f) = texts(h)[0];
    assert_eq!(t, "Relatório");
    assert!(f.bold);
    assert_eq!(f.size, Some(32));
    assert_eq!(f.font.as_deref(), Some("Aptos Display"));
    assert_eq!(f.color.as_deref(), Some("2F5496"));
    assert_eq!(f.lang.as_deref(), Some("pt-BR"));

    let p = ps[1];
    assert_eq!(p.style, None);
    assert_eq!(p.fmt.align, Align::Center);
    assert_eq!((p.fmt.ind_left, p.fmt.ind_first), (720, -360));
    assert_eq!(p.fmt.space_before, 120);
    assert_eq!(p.fmt.space_after, 160, "do pPrDefault");
    assert_eq!(p.fmt.line, Some((360, LineRule::Auto)));
    let runs = texts(p);
    assert_eq!(runs[0].0, "Texto ");
    assert_eq!(runs[0].1.font.as_deref(), Some("Aptos"));
    assert_eq!(runs[0].1.size, Some(22));
    assert!(!runs[0].1.bold);
    assert!(runs[1].1.bold);
    assert_eq!(runs[1].1.color.as_deref(), Some("FF0000"));
    assert_eq!(runs[2].0, "forte");
    assert!(runs[2].1.bold && !runs[2].1.italic, "direto vence o estilo");
    assert_eq!(runs[2].1.style.as_deref(), Some("Forte"));
    assert_eq!(runs[3].0, "a&b");
    let f = runs[3].1;
    assert_eq!(f.highlight.as_deref(), Some("FFFF00"));
    assert_eq!(f.underline.as_deref(), Some("double"));
    assert_eq!(f.vert, VertAlign::Super);
    assert_eq!(f.font.as_deref(), Some("Arial"));
    assert_eq!(f.size, Some(18));
    assert_eq!(text(p), "Texto negritofortea&b\tc");

    assert!(ps[2].items.is_empty());
    assert_eq!(ps[2].mark_fmt.size, Some(22));

    let names: Vec<_> = doc.styles().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Normal",
            "heading 1",
            "Strong",
            "Normal Table",
            "Table Grid"
        ]
    );
    assert_eq!(doc.styles()[1].kind, StyleKind::Paragraph);
    assert_eq!(doc.styles()[2].kind, StyleKind::Character);
}

#[test]
fn sources_point_at_the_xml() {
    let pkg = Pkg::new(concat!(
        r#"<w:p><w:r><w:t>um</w:t></w:r><w:bookmarkStart w:id="0" w:name="x"/><w:r><w:t>dois</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>"#,
        r#"<w:tbl><w:tr><w:tc><w:p><w:r><w:t>c</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#,
        r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>"#,
    ));
    let doc = pkg.open();
    let xml = pkg.document();
    let Block::Paragraph(p) = &doc.body()[0] else {
        panic!()
    };
    let s = &xml[p.src.clone()];
    assert!(s.starts_with("<w:p>") && s.ends_with("</w:p>"), "{s}");
    let srcs: Vec<&str> = p
        .items
        .iter()
        .map(|i| match i {
            Inline::Text { src, .. } | Inline::Mark { src, .. } => &xml[src.clone()],
            _ => "",
        })
        .collect();
    assert_eq!(
        srcs,
        [
            "<w:r><w:t>um</w:t></w:r>",
            r#"<w:bookmarkStart w:id="0" w:name="x"/>"#,
            "<w:r><w:t>dois</w:t></w:r>",
            r#"<w:bookmarkEnd w:id="0"/>"#,
        ]
    );
    let Block::Table(t) = &doc.body()[1] else {
        panic!()
    };
    let s = &xml[t.src.clone()];
    assert!(s.starts_with("<w:tbl>") && s.ends_with("</w:tbl>"));
    assert!(xml[t.rows[0].cells[0].src.clone()].starts_with("<w:tc>"));
    // Ids únicos.
    let mut ids = vec![p.id, t.id];
    if let Block::Paragraph(c) = &t.rows[0].cells[0].blocks[0] {
        ids.push(c.id);
    }
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 3);
    assert_eq!(doc.sections().len(), 1);
    assert_eq!(doc.sections()[0].page_width, 11_906);
}

const NUMBERING: &str = r#"<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:abstractNum w:abstractNumId="0">
 <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl>
 <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%2)"/></w:lvl>
 <w:lvl w:ilvl="2"><w:start w:val="1"/><w:numFmt w:val="lowerRoman"/><w:lvlText w:val="%1.%2.%3"/><w:isLgl/></w:lvl>
</w:abstractNum>
<w:abstractNum w:abstractNumId="1">
 <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="&#61623;"/><w:rPr><w:rFonts w:ascii="Symbol" w:hAnsi="Symbol"/></w:rPr></w:lvl>
 <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="o"/><w:rPr><w:rFonts w:ascii="Courier New"/></w:rPr></w:lvl>
</w:abstractNum>
<w:abstractNum w:abstractNumId="2">
 <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="upperRoman"/><w:lvlText w:val="%1"/></w:lvl>
 <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1-%2"/><w:lvlRestart w:val="0"/></w:lvl>
</w:abstractNum>
<w:abstractNum w:abstractNumId="3"><w:numStyleLink w:val="ListaEstilo"/></w:abstractNum>
<w:abstractNum w:abstractNumId="4">
 <w:styleLink w:val="ListaEstilo"/>
 <w:lvl w:ilvl="0"><w:start w:val="5"/><w:numFmt w:val="upperLetter"/><w:lvlText w:val="%1:"/></w:lvl>
</w:abstractNum>
<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
<w:num w:numId="2"><w:abstractNumId w:val="0"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride></w:num>
<w:num w:numId="3"><w:abstractNumId w:val="0"/></w:num>
<w:num w:numId="4"><w:abstractNumId w:val="1"/></w:num>
<w:num w:numId="5"><w:abstractNumId w:val="2"/></w:num>
<w:num w:numId="6"><w:abstractNumId w:val="3"/></w:num>
<w:num w:numId="7"><w:abstractNumId w:val="4"/></w:num>
</w:numbering>"#;

fn li(num: u32, lvl: u8, t: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{lvl}"/><w:numId w:val="{num}"/></w:numPr></w:pPr><w:r><w:t>{t}</w:t></w:r></w:p>"#
    )
}

#[test]
fn numbering_like_word() {
    let mut body = String::new();
    for (n, l) in [
        (1, 0), // 1.
        (1, 1), // a)
        (1, 1), // b)
        (1, 2), // 1.2.1 (isLgl: tudo decimal)
        (1, 0), // 2.
        (1, 1), // a) reinicia
        (3, 0), // 3. outro numId, mesma abstrata: continua
        (2, 0), // 1. startOverride no primeiro uso
        (2, 0), // 2.
        (4, 0), // •
        (4, 1), // o
        (5, 0), // I
        (5, 1), // I-1
        (5, 0), // II
        (5, 1), // II-2 (lvlRestart 0: não reinicia)
        (6, 0), // E: (numStyleLink → abstrata 4, start 5)
    ] {
        body.push_str(&li(n, l, "x"));
    }
    // Lista pelo estilo do parágrafo: numId 1 continua a abstrata 0 (a
    // contagem por abstrata, reiniciada pelo startOverride do numId 2).
    body.push_str(
        r#"<w:p><w:pPr><w:pStyle w:val="ComLista"/></w:pPr><w:r><w:t>y</w:t></w:r></w:p>"#,
    );
    body.push_str(&li(0, 0, "sem lista"));
    let mut pkg = Pkg::new(&body);
    pkg.numbering = Some(NUMBERING.into());
    pkg.styles = Some(styles_xml(
        r#"<w:style w:type="numbering" w:styleId="ListaEstilo"><w:name w:val="Lista estilo"/><w:pPr><w:numPr><w:numId w:val="7"/></w:numPr></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="ComLista"><w:name w:val="Com lista"/><w:basedOn w:val="Normal"/><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:style>"#,
    ));
    let doc = pkg.open();
    let labels: Vec<String> = paragraphs(doc.body())
        .iter()
        .map(|p| p.list.as_ref().map_or("-".into(), |l| l.label.clone()))
        .collect();
    assert_eq!(
        labels,
        [
            "1.", "a)", "b)", "1.2.1", "2.", "a)", "3.", "1.", "2.", "•", "o", "I", "I-1", "II",
            "II-2", "E:", "3.", "-"
        ]
    );
    let ps = paragraphs(doc.body());
    let l = ps[0].list.as_ref().unwrap();
    assert!(!l.bullet);
    assert_eq!((ps[0].fmt.ind_left, ps[0].fmt.ind_first), (720, -360));
    assert!(ps[9].list.as_ref().unwrap().bullet);
    assert_eq!(
        ps[9].list.as_ref().unwrap().fmt.font.as_deref(),
        Some("Symbol")
    );
}

#[test]
fn style_linked_list_starts_at_its_start() {
    // A abstrata 4 (por estilo) começa em 5 (E) no primeiro uso.
    let mut pkg = Pkg::new(&li(6, 0, "x"));
    pkg.numbering = Some(NUMBERING.into());
    pkg.styles = Some(styles_xml(
        r#"<w:style w:type="numbering" w:styleId="ListaEstilo"><w:name w:val="Lista estilo"/><w:pPr><w:numPr><w:numId w:val="7"/></w:numPr></w:pPr></w:style>"#,
    ));
    let doc = pkg.open();
    let p = paragraphs(doc.body())[0];
    assert_eq!(p.list.as_ref().unwrap().label, "E:");
}

#[test]
fn tables_with_merges_and_style_borders() {
    let mut pkg = Pkg::new(concat!(
        r#"<w:tbl><w:tblPr><w:tblStyle w:val="Grade"/><w:jc w:val="center"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="3000"/><w:gridCol w:w="1000"/></w:tblGrid>"#,
        r#"<w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:tcPr><w:gridSpan w:val="2"/><w:shd w:val="clear" w:fill="D9E2F3"/></w:tcPr><w:p><w:r><w:t>Cabeçalho</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:vMerge w:val="restart"/><w:vAlign w:val="center"/></w:tcPr><w:p><w:r><w:t>M</w:t></w:r></w:p></w:tc></w:tr>"#,
        r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/><w:tcBorders><w:top w:val="nil"/></w:tcBorders></w:tcPr><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:tbl><w:tr><w:tc><w:p><w:r><w:t>dentro</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/></w:tc><w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc></w:tr>"#,
        r#"<w:tr><w:trPr><w:gridBefore w:val="2"/></w:trPr><w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc></w:tr>"#,
        r#"</w:tbl>"#,
        r#"<w:tbl><w:tr><w:tc><w:p><w:r><w:t>sem estilo</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#,
    ));
    pkg.styles = Some(styles_xml(""));
    let doc = pkg.open();
    let Block::Table(t) = &doc.body()[0] else {
        panic!()
    };
    assert_eq!(t.style.as_deref(), Some("Grade"));
    assert_eq!(t.grid, [2000, 3000, 1000]);
    assert_eq!(t.align, Align::Center);
    assert_eq!(t.borders.inside_h.as_ref().unwrap().size, 4);
    assert!(t.rows[0].header);
    let c = &t.rows[0].cells;
    assert_eq!(
        (c[0].grid_span, c[0].shading.as_deref()),
        (2, Some("D9E2F3"))
    );
    assert_eq!((c[1].v_merge, c[1].row_span), (VMerge::Restart, 3));
    assert_eq!(c[1].v_align, CellAlign::Center);
    let c = &t.rows[1].cells;
    assert_eq!(c[0].width, Some(2000));
    assert!(c[0].borders.top.is_none());
    let Block::Table(inner) = &c[1].blocks[0] else {
        panic!("tabela aninhada")
    };
    let Block::Paragraph(p) = &inner.rows[0].cells[0].blocks[0] else {
        panic!()
    };
    assert_eq!(text(p), "dentro");
    assert_eq!(c[2].row_span, 0);
    assert_eq!(t.rows[2].grid_before, 2);
    assert_eq!(t.rows[2].cells[0].row_span, 0);
    let Block::Table(plain) = &doc.body()[1] else {
        panic!()
    };
    assert_eq!(plain.style, None);
    assert!(plain.borders.top.is_none(), "estilo padrão sem bordas");
}

fn drawing(rel_attr: &str, anchor: bool, uri: &str) -> String {
    let (open, close) = if anchor {
        ("<wp:anchor>", "</wp:anchor>")
    } else {
        ("<wp:inline>", "</wp:inline>")
    };
    format!(
        r#"<w:r><w:drawing>{open}<wp:extent cx="1905000" cy="952500"/><wp:docPr id="1" name="Imagem 1" descr="Logotipo"/><a:graphic><a:graphicData uri="{uri}"><pic:pic><pic:blipFill><a:blip {rel_attr}/></pic:blipFill></pic:pic></a:graphicData></a:graphic>{close}</w:drawing></w:r>"#
    )
}

const PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";

#[test]
fn images_and_links() {
    let body = format!(
        concat!(
            r#"<w:p>{}{}{}</w:p>"#,
            r#"<w:p><w:hyperlink r:id="rLink"><w:r><w:t>site</w:t></w:r></w:hyperlink><w:hyperlink w:anchor="sec2"><w:r><w:t>seção</w:t></w:r></w:hyperlink></w:p>"#,
            r#"<w:p><w:r><w:pict><v:shape style="width:36pt;height:18pt"><v:imagedata r:id="rImg" o:title="" xmlns:o="urn:schemas-microsoft-com:office:office"/></v:shape></w:pict></w:r></w:p>"#,
        ),
        drawing(r#"r:embed="rImg""#, false, PIC),
        drawing(r#"r:link="rFora""#, false, PIC),
        drawing(r#"r:embed="rImg""#, true, PIC),
    );
    let mut pkg = Pkg::new(&body);
    pkg.rels = vec![
        ("rImg", "image", "media/image1.png", false),
        ("rFora", "image", "https://example.invalid/x.png", true),
        ("rLink", "hyperlink", "https://example.invalid/pagina", true),
    ];
    let png = b"\x89PNG\r\n\x1a\nfalso".to_vec();
    pkg.parts = vec![("word/media/image1.png".into(), png.clone())];
    let doc = pkg.open();
    let ps = paragraphs(doc.body());
    let Inline::Image { image, .. } = &ps[0].items[0] else {
        panic!("{:?}", ps[0].items[0])
    };
    assert_eq!(image.part, "word/media/image1.png");
    assert_eq!((image.width_emu, image.height_emu), (1_905_000, 952_500));
    assert_eq!(image.alt, "Logotipo");
    assert!(!image.floating);
    assert!(matches!(
        &ps[0].items[1],
        Inline::Kept {
            kind: KeptKind::LinkedImage,
            ..
        }
    ));
    let Inline::Image { image, .. } = &ps[0].items[2] else {
        panic!()
    };
    assert!(image.floating);
    assert_eq!(doc.image("word/media/image1.png").unwrap(), png);
    assert_eq!(image_mime(&image.part), "image/png");
    // Só imagens do documento; nada de ler outras partes.
    assert!(doc.image("word/document.xml").is_err());

    let links: Vec<_> = ps[1]
        .items
        .iter()
        .map(|i| match i {
            Inline::Text { link, .. } => doc.links()[link.unwrap() as usize].clone(),
            _ => panic!(),
        })
        .collect();
    assert_eq!(
        links,
        [
            LinkTarget::Url("https://example.invalid/pagina".into()),
            LinkTarget::Anchor("sec2".into())
        ]
    );
    let Inline::Image { image, .. } = &ps[2].items[0] else {
        panic!("{:?}", ps[2].items)
    };
    assert_eq!((image.width_emu, image.height_emu), (457_200, 228_600));
}

#[test]
fn fields_show_their_last_result() {
    let fld = |t: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{t}"/></w:r>"#);
    let instr =
        |t: &str| format!(r#"<w:r><w:instrText xml:space="preserve">{t}</w:instrText></w:r>"#);
    let run = |t: &str| format!(r#"<w:r><w:t>{t}</w:t></w:r>"#);
    let body = [
        // Campo dentro do parágrafo.
        format!(
            "<w:p>{}{}{}{}{}{}{}</w:p>",
            run("Página "),
            fld("begin"),
            instr(" PAGE "),
            fld("separate"),
            run("3"),
            fld("end"),
            run(" fim")
        ),
        // Sumário: atravessa parágrafos.
        format!(
            "<w:p>{}{}{}{}</w:p>",
            fld("begin"),
            instr(r#"TOC \o "1-3" \h"#),
            fld("separate"),
            run("Introdução 1")
        ),
        format!("<w:p>{}</w:p>", run("Métodos 2")),
        format!("<w:p>{}{}</w:p>", run("Fim 3"), fld("end")),
        r#"<w:p><w:fldSimple w:instr=" DATE "><w:r><w:t>06/12/2026</w:t></w:r></w:fldSimple></w:p>"#
            .to_string(),
        "<w:p><w:r><w:t>livre</w:t></w:r></w:p>".to_string(),
        // Campo aninhado na instrução: só o resultado de fora aparece.
        format!(
            "<w:p>{}{}{}{}{}{}{}{}{}{}</w:p>",
            fld("begin"),
            instr("IF "),
            fld("begin"),
            instr("MERGEFIELD x"),
            fld("separate"),
            run("interno"),
            fld("end"),
            fld("separate"),
            run("externo"),
            fld("end")
        ),
    ]
    .concat();
    let pkg = Pkg::new(&body);
    let doc = pkg.open();
    let xml = pkg.document();
    let ps = paragraphs(doc.body());
    assert_eq!(text(ps[0]), "Página [3] fim");
    let Inline::Kept { kind, src, .. } = &ps[0].items[1] else {
        panic!()
    };
    assert_eq!(kind, &KeptKind::Field("PAGE".into()));
    let s = &xml[src.clone()];
    assert!(s.starts_with(r#"<w:r><w:fldChar w:fldCharType="begin"/>"#));
    assert!(s.ends_with(r#"<w:fldChar w:fldCharType="end"/></w:r>"#));
    assert_eq!(ps[0].lock, None);

    assert_eq!(text(ps[1]), "[Introdução 1]");
    assert!(
        matches!(&ps[1].items[0], Inline::Kept { kind: KeptKind::Field(i), .. } if i.starts_with("TOC"))
    );
    assert_eq!(ps[1].lock, Some(Lock::Field));
    assert_eq!(text(ps[2]), "Métodos 2");
    assert_eq!(ps[2].lock, Some(Lock::Field));
    assert_eq!(text(ps[3]), "Fim 3");
    assert_eq!(ps[3].lock, Some(Lock::Field));
    assert_eq!(text(ps[4]), "[06/12/2026]");
    assert_eq!(text(ps[5]), "livre");
    assert_eq!(ps[5].lock, None);
    assert_eq!(text(ps[6]), "[externo]");
    assert!(matches!(&ps[6].items[0], Inline::Kept { kind: KeptKind::Field(i), .. } if i == "IF"));
}

#[test]
fn tracked_changes_lock_the_paragraph() {
    let mut pkg = Pkg::new(concat!(
        r#"<w:p><w:r><w:t xml:space="preserve">Era </w:t></w:r><w:del w:id="1" w:author="Ana"><w:r><w:delText>velho</w:delText></w:r></w:del><w:ins w:id="2" w:author="Bia"><w:r><w:t>novo</w:t></w:r></w:ins></w:p>"#,
        r#"<w:p><w:r><w:rPr><w:b/><w:rPrChange w:id="3" w:author="Ana"><w:rPr/></w:rPrChange></w:rPr><w:t>formato</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:rPr><w:ins w:id="4" w:author="Ana"/></w:rPr></w:pPr><w:r><w:t>marca</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>limpo</w:t></w:r></w:p>"#,
    ));
    pkg.settings = Some(format!(
        r#"<w:settings {NS}><w:trackRevisions/><w:defaultTabStop w:val="708"/><w:rsids><w:rsid w:val="00AB"/></w:rsids></w:settings>"#
    ));
    let doc = pkg.open();
    assert!(doc.track_revisions());
    assert_eq!(doc.default_tab(), 708);
    let ps = paragraphs(doc.body());
    assert_eq!(text(ps[0]), "Era velhonovo");
    let revs: Vec<_> = ps[0]
        .items
        .iter()
        .map(|i| match i {
            Inline::Text { rev, .. } => rev.as_ref().map(|r| (r.kind, r.author.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        revs,
        [
            None,
            Some((RevKind::Delete, "Ana".into())),
            Some((RevKind::Insert, "Bia".into()))
        ]
    );
    assert_eq!(ps[0].lock, Some(Lock::Revision));
    assert_eq!(ps[1].lock, Some(Lock::Revision));
    assert_eq!(ps[2].lock, Some(Lock::Revision));
    assert_eq!(ps[2].mark_rev, Some(RevKind::Insert));
    assert_eq!(ps[3].lock, None);
}

#[test]
fn unsupported_content_is_kept_and_shown() {
    let pkg = Pkg::new(concat!(
        // Caixa de texto com alternativa VML: o texto aparece uma vez só.
        r#"<w:p><w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor><wp:extent cx="10" cy="10"/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:txbx><w:txbxContent><w:p><w:r><w:t>Na caixa</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict><v:shape><v:textbox><w:txbxContent><w:p><w:r><w:t>Na caixa</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>"#,
        r#"<w:p><m:oMath><m:r><m:t>x=2</m:t></m:r></m:oMath></w:p>"#,
        r#"<w:p><w:sdt><w:sdtPr><w:alias w:val="Nome"/><w:placeholder><w:docPart w:val="x"/></w:placeholder></w:sdtPr><w:sdtContent><w:r><w:t>Fulano</w:t></w:r></w:sdtContent></w:sdt></w:p>"#,
        r#"<w:sdt><w:sdtPr/><w:sdtContent><w:p><w:r><w:t>bloco</w:t></w:r></w:p></w:sdtContent></w:sdt>"#,
        r#"<w:altChunk r:id="rHtml"/>"#,
        r#"<w:p><w:r><w:drawing><wp:inline><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rC"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#,
        r#"<w:p><w:r><w:object><v:shape><v:imagedata r:id="rX"/></v:shape></w:object></w:r></w:p>"#,
        r#"<w:novidade><w:p><w:r><w:t>desconhecido</w:t></w:r></w:p></w:novidade>"#,
    ));
    let doc = pkg.open();
    let kinds: Vec<(KeptKind, String)> = doc
        .body()
        .iter()
        .flat_map(|b| match b {
            Block::Paragraph(p) => p
                .items
                .iter()
                .filter_map(|i| match i {
                    Inline::Kept { kind, text, .. } => Some((kind.clone(), text.clone())),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            Block::Kept(k) => vec![(
                k.kind.clone(),
                paragraphs(&k.blocks)
                    .iter()
                    .map(|p| text(p))
                    .collect::<String>(),
            )],
            Block::Table(_) => vec![],
        })
        .collect();
    assert_eq!(
        kinds,
        [
            (KeptKind::TextBox, "Na caixa".into()),
            (KeptKind::Equation, "x=2".into()),
            (KeptKind::ContentControl, "Fulano".into()),
            (KeptKind::ContentControl, "bloco".into()),
            (KeptKind::Embedded, String::new()),
            (KeptKind::Chart, String::new()),
            (KeptKind::Object, String::new()),
            (KeptKind::Unknown("novidade".into()), "desconhecido".into()),
        ]
    );
}

#[test]
fn sections_headers_notes_and_comments() {
    let mut pkg = Pkg::new(concat!(
        r#"<w:p><w:r><w:t>um</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r><w:commentRangeStart w:id="0"/><w:r><w:t>dois</w:t></w:r><w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rH1"/><w:footerReference w:type="first" r:id="rF1"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1417" w:right="1701" w:bottom="1417" w:left="1701" w:header="708" w:footer="708" w:gutter="0"/><w:titlePg/></w:sectPr></w:pPr><w:r><w:footnoteReference w:id="1"/></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>seção 2</w:t></w:r></w:p>"#,
        r#"<w:sectPr><w:type w:val="continuous"/><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:cols w:num="2"/></w:sectPr>"#,
    ));
    pkg.rels = vec![
        ("rH1", "header", "header1.xml", false),
        ("rF1", "footer", "footer1.xml", false),
    ];
    pkg.parts = vec![
        (
            "word/header1.xml".into(),
            format!(r#"<w:hdr {NS}><w:p><w:r><w:t>Cabeçalho</w:t></w:r></w:p></w:hdr>"#)
                .into_bytes(),
        ),
        (
            "word/footer1.xml".into(),
            format!(r#"<w:ftr {NS}><w:p><w:fldSimple w:instr="PAGE"><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p></w:ftr>"#)
                .into_bytes(),
        ),
    ];
    pkg.footnotes = Some(format!(
        r#"<w:footnotes {NS}><w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:id="1"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> Nota B</w:t></w:r></w:p></w:footnote><w:footnote w:id="2"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> Nota A</w:t></w:r></w:p></w:footnote></w:footnotes>"#
    ));
    pkg.comments = Some(format!(
        r#"<w:comments {NS}><w:comment w:id="0" w:author="Revisor" w:initials="R" w:date="2026-12-06T10:00:00Z"><w:p><w:r><w:annotationRef/></w:r><w:r><w:t>Conferir</w:t></w:r></w:p></w:comment></w:comments>"#
    ));
    let doc = pkg.open();
    let ps = paragraphs(doc.body());
    assert_eq!(text(ps[0]), "um^1dois");
    assert!(ps[0]
        .items
        .iter()
        .any(|i| matches!(i, Inline::CommentRef { id: 0, .. })));
    assert!(ps[0].items.iter().any(|i| matches!(
        i,
        Inline::Mark {
            kind: MarkKind::CommentStart,
            id: Some(0),
            ..
        }
    )));
    assert_eq!(text(ps[1]), "^2");
    assert_eq!(ps[1].section_end, Some(0));

    let s = doc.sections();
    assert_eq!(s.len(), 2);
    assert_eq!(
        (s[0].page_width, s[0].margin_left, s[0].margin_header),
        (11_906, 1701, 708)
    );
    assert!(s[0].title_page);
    assert_eq!(s[0].headers.default.as_deref(), Some("word/header1.xml"));
    assert_eq!(s[0].footers.first.as_deref(), Some("word/footer1.xml"));
    assert!(s[1].landscape);
    assert_eq!((s[1].columns, s[1].start), (2, SectionStart::Continuous));
    assert_eq!(
        s[1].headers.default.as_deref(),
        Some("word/header1.xml"),
        "herdado da seção anterior"
    );
    let h = doc.story("word/header1.xml").unwrap();
    assert_eq!(text(paragraphs(h)[0]), "Cabeçalho");
    let f = doc.story("word/footer1.xml").unwrap();
    assert_eq!(text(paragraphs(f)[0]), "[1]");

    let notes = doc.notes();
    assert_eq!(notes.len(), 2, "separador fica de fora");
    let n2 = notes.iter().find(|n| n.id == 2).unwrap();
    assert_eq!(text(paragraphs(&n2.blocks)[0]), "^1 Nota A");
    let n1 = notes.iter().find(|n| n.id == 1).unwrap();
    assert_eq!(text(paragraphs(&n1.blocks)[0]), "^2 Nota B");

    let c = &doc.comments()[0];
    assert_eq!((c.author.as_str(), c.initials.as_str()), ("Revisor", "R"));
    assert_eq!(c.date.as_deref(), Some("2026-12-06T10:00:00Z"));
    assert_eq!(text(paragraphs(&c.blocks)[0]), "Conferir");
}

fn ole(stream: &str) -> Vec<u8> {
    let mut v = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    v.resize(512, 0);
    v.extend(stream.encode_utf16().flat_map(u16::to_le_bytes));
    v.resize(2048, 0);
    v
}

#[test]
fn refuses_what_is_not_a_docx() {
    assert_eq!(Document::open(b"nada".to_vec()).err(), Some(Error::NotDocx));
    assert_eq!(
        Document::open(ole("WordDocument")).err(),
        Some(Error::OldWord)
    );
    assert_eq!(
        Document::open(ole("EncryptedPackage")).err(),
        Some(Error::Encrypted)
    );
    assert_eq!(Document::open(ole("Workbook")).err(), Some(Error::NotDocx));

    let mut pkg = Pkg::new("<w:p/>");
    pkg.main_ct = Some("application/vnd.ms-word.document.macroEnabled.main+xml");
    assert_eq!(Document::open(pkg.build()).err(), Some(Error::MacroEnabled));

    let mut pkg = Pkg::new("<w:p/>");
    pkg.parts = vec![("word/vbaProject.bin".into(), vec![1, 2, 3])];
    assert_eq!(Document::open(pkg.build()).err(), Some(Error::MacroEnabled));

    let mut pkg = Pkg::new("<w:p/>");
    pkg.main_ct =
        Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml");
    assert_eq!(Document::open(pkg.build()).err(), Some(Error::NotDocx));

    let zip = zip_of(&[("a.txt".into(), b"x".to_vec())]);
    assert_eq!(Document::open(zip).err(), Some(Error::NotDocx));

    let pkg = Pkg::new(&"<w:p><w:r><w:t>muito texto</w:t></w:r></w:p>".repeat(2000));
    assert_eq!(
        Document::open_with_limit(pkg.build(), 10_000).err(),
        Some(Error::TooLarge)
    );

    let pkg = Pkg::new("<w:p><w:r><w:t>sem fim</w:r></w:p>");
    assert!(matches!(
        Document::open(pkg.build()).err(),
        Some(Error::Corrupt(_))
    ));

    // Aninhamento hostil não estoura a pilha.
    let deep = "<w:tbl><w:tr><w:tc>".repeat(500) + &"</w:tc></w:tr></w:tbl>".repeat(500);
    assert!(matches!(
        Document::open(Pkg::new(&deep).build()).err(),
        Some(Error::Corrupt(_))
    ));
}

#[test]
fn minimal_package_without_styles() {
    let doc = Pkg::new(r#"<w:p><w:r><w:t>só texto</w:t></w:r></w:p>"#).open();
    let p = paragraphs(doc.body())[0];
    assert_eq!(text(p), "só texto");
    assert_eq!(
        p.fmt,
        ParaFmt {
            widow_control: true,
            ..ParaFmt::default()
        }
    );
    assert_eq!(doc.sections(), [Section::default()]);
    assert!(doc.styles().is_empty());
    assert_eq!(doc.main_part(), "word/document.xml");
}

/// R26 (parte do crate): 300 páginas com 50 imagens. Rodar em release:
/// `cargo test -p papeo-office --release --test docx -- --ignored --nocapture`.
#[test]
#[ignore]
fn opens_300_pages_quickly() {
    let mut body = String::new();
    for i in 0..9000 {
        body.push_str(&format!(
            r#"<w:p><w:pPr><w:spacing w:after="120"/></w:pPr><w:r><w:t xml:space="preserve">Parágrafo {i} com algum texto de exemplo para ocupar a linha </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>em negrito</w:t></w:r><w:r><w:t xml:space="preserve"> e mais um trecho comum até o fim.</w:t></w:r></w:p>"#
        ));
        if i % 180 == 0 {
            body.push_str(&format!(
                "<w:p>{}</w:p>",
                drawing(r#"r:embed="rImg""#, false, PIC)
            ));
        }
    }
    let mut pkg = Pkg::new(&body);
    pkg.styles = Some(styles_xml(""));
    pkg.rels = vec![("rImg", "image", "media/image1.png", false)];
    pkg.parts = vec![("word/media/image1.png".into(), vec![0u8; 200_000])];
    let bytes = pkg.build();
    let t = std::time::Instant::now();
    let doc = Document::open(bytes).unwrap();
    let ms = t.elapsed().as_millis();
    println!("abrir 300 páginas: {ms} ms, {} blocos", doc.body().len());
    assert!(ms < 1000, "{ms} ms");
}

/// Achados da revisão: entrada hostil não derruba o app e os intervalos
/// de campos ficam bem formados (base da gravação sem perdas).
#[test]
fn hostile_input_and_field_spans() {
    // Unidade com caractere de vários bytes e números enormes.
    let pkg = Pkg::new(concat!(
        r#"<w:p><w:pPr><w:ind w:left="1€" w:hanging="-1e20"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#,
        r#"<w:tbl><w:tr><w:trPr><w:gridBefore w:val="4294967295"/></w:trPr><w:tc><w:tcPr><w:gridSpan w:val="4294967295"/><w:vMerge w:val="restart"/></w:tcPr><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr>"#,
        r#"<w:tr><w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>"#,
    ));
    let doc = pkg.open();
    assert_eq!(text(paragraphs(doc.body())[0]), "x");

    // customXml aninhado sem fim em volta das linhas: erro, não estouro.
    let deep = 10_000;
    let pkg = Pkg::new(&format!(
        "<w:tbl>{}{}</w:tbl>",
        "<w:customXml>".repeat(deep),
        "</w:customXml>".repeat(deep)
    ));
    assert!(matches!(
        Document::open(pkg.build()),
        Err(Error::Corrupt(_))
    ));

    // `blip` apontando para uma parte que não é imagem.
    let mut pkg = Pkg::new(&format!(
        "<w:p>{}</w:p>",
        drawing(r#"r:embed="rSt""#, false, PIC)
    ));
    pkg.styles = Some(styles_xml(""));
    pkg.rels = vec![("rSt", "styles", "styles.xml", false)];
    let doc = pkg.open();
    assert!(!matches!(
        &paragraphs(doc.body())[0].items[0],
        Inline::Image { .. }
            | Inline::Kept {
                kind: KeptKind::LinkedImage,
                ..
            }
    ));
    assert!(doc.image("word/styles.xml").is_err());

    // Campos: intervalos bem formados, ordem e travas.
    let fld = |t: &str| format!(r#"<w:fldChar w:fldCharType="{t}"/>"#);
    let body = [
        // 0: `begin` dentro do link, `end` fora: parágrafo travado.
        format!(
            r#"<w:p><w:hyperlink w:anchor="a"><w:r>{}</w:r><w:r><w:instrText>PAGE</w:instrText></w:r><w:r>{}</w:r><w:r><w:t>1</w:t></w:r></w:hyperlink><w:r>{}</w:r></w:p>"#,
            fld("begin"),
            fld("separate"),
            fld("end")
        ),
        // 1: texto depois do `end` no mesmo trecho e dois campos num trecho.
        format!(
            r#"<w:p><w:r>{b}<w:instrText>A</w:instrText>{s}<w:t>1</w:t>{e}{b}<w:instrText>B</w:instrText>{s}<w:t>2</w:t>{e}<w:t>depois</w:t></w:r></w:p>"#,
            b = fld("begin"),
            s = fld("separate"),
            e = fld("end")
        ),
        // 2–3: campo que atravessa parágrafos com revisão no primeiro.
        format!(
            r#"<w:p>
  <w:ins w:author="Ana"><w:r><w:t>novo</w:t></w:r></w:ins>
  <w:r>{}</w:r><w:r><w:instrText>TOC</w:instrText></w:r><w:r>{}</w:r>
</w:p>"#,
            fld("begin"),
            fld("separate")
        ),
        format!(r#"<w:p><w:r><w:t>item</w:t></w:r><w:r>{}</w:r></w:p>"#, fld("end")),
        // 4: XML indentado, campo no mesmo contêiner.
        format!(
            "<w:p>\n  <w:r>{}</w:r>\n  <w:r><w:instrText>DATE</w:instrText></w:r>\n  <w:r>{}</w:r>\n  <w:r><w:t>hoje</w:t></w:r>\n  <w:r>{}</w:r>\n</w:p>",
            fld("begin"),
            fld("separate"),
            fld("end")
        ),
        // 5: `begin` num link e `end` num contêiner irmão (mesma profundidade).
        format!(
            r#"<w:p><w:hyperlink w:anchor="a"><w:r>{}</w:r><w:r><w:instrText>PAGE</w:instrText></w:r><w:r>{}</w:r><w:r><w:t>7</w:t></w:r></w:hyperlink><w:smartTag><w:r>{}</w:r></w:smartTag></w:p>"#,
            fld("begin"),
            fld("separate"),
            fld("end")
        ),
    ]
    .concat();
    let pkg = Pkg::new(&body);
    let doc = pkg.open();
    let xml = pkg.document();
    let ps = paragraphs(doc.body());

    assert_eq!(text(ps[0]), "[1]");
    assert_eq!(ps[0].lock, Some(Lock::Field));

    assert_eq!(text(ps[1]), "[1][2]depois");
    assert_eq!(ps[1].lock, Some(Lock::Field));

    assert_eq!(ps[2].lock, Some(Lock::Revision));
    let Some(Inline::Kept { src, .. }) = ps[2].items.last() else {
        panic!()
    };
    let s = &xml[src.clone()];
    assert!(s.starts_with("<w:p>") && s.ends_with("</w:p>"), "{s}");
    assert_eq!(ps[3].lock, Some(Lock::Field));

    assert_eq!(text(ps[4]), "[hoje]");
    assert_eq!(ps[4].lock, None);
    let Inline::Kept { src, .. } = &ps[4].items[0] else {
        panic!()
    };
    let s = &xml[src.clone()];
    assert!(
        s.starts_with("<w:r><w:fldChar") && s.ends_with("</w:r>"),
        "{s}"
    );
    let s = &xml[ps[4].src.clone()];
    assert!(s.starts_with("<w:p>") && s.ends_with("</w:p>"), "{s}");

    assert_eq!(text(ps[5]), "[7]");
    assert_eq!(ps[5].lock, Some(Lock::Field));
}

// ---------------------------------------------------------------- etapa 2

fn parts_of(bytes: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut v = Vec::new();
            f.read_to_end(&mut v).unwrap();
            (f.name().unwrap().to_string(), v)
        })
        .collect()
}

fn doc_xml(bytes: &[u8]) -> String {
    String::from_utf8(parts_of(bytes)["word/document.xml"].clone()).unwrap()
}

fn para_edit(doc: &Document, i: usize) -> EditPara {
    EditPara::from_paragraph(paragraphs(doc.body())[i])
}

/// Edição que troca só o bloco `i` do corpo.
fn replace(doc: &Document, i: usize, b: EditBlock) -> Edit {
    let mut e = Edit::unchanged(doc.body());
    e.body[i] = b;
    e
}

fn set_text(p: &mut EditPara, k: usize, t: &str) {
    match &mut p.items[k] {
        EditInline::Text { text, .. } => *text = t.into(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn saving_keeps_what_was_not_edited() {
    let body = concat!(
        r#"<w:p w14:paraId="1A2B3C4D" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"><w:pPr><w:pStyle w:val="Ttulo1"/></w:pPr><w:r><w:t>Título</w:t></w:r></w:p>"#,
        "\n  ",
        r#"<w:bookmarkStart w:id="9" w:name="solto"/>"#,
        r#"<w:p><w:r><w:rPr><w:b/><w:color w:val="FF0000"/></w:rPr><w:t xml:space="preserve">Olá </w:t></w:r><w:bookmarkStart w:id="1" w:name="m"/><w:r><w:t>mundo</w:t></w:r><w:bookmarkEnd w:id="1"/><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PAGE</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>4</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t xml:space="preserve"> fim</w:t></w:r></w:p>"#,
        r#"<w:bookmarkEnd w:id="9"/>"#,
        r#"<w:p><w:r><w:t>terceiro</w:t></w:r></w:p>"#,
        r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>"#,
    );
    let mut pkg = Pkg::new(body);
    pkg.styles = Some(styles_xml(""));
    pkg.theme = Some(THEME.into());
    let original = pkg.build();
    let doc = Document::open(original.clone()).unwrap();

    // Sem edição: o mesmo arquivo.
    assert_eq!(doc.save(&Edit::unchanged(doc.body())).unwrap(), original);

    // Troca uma palavra do segundo parágrafo.
    let mut p = para_edit(&doc, 1);
    set_text(&mut p, 2, "Papeo");
    let saved = doc
        .save(&replace(&doc, 1, EditBlock::Paragraph(p)))
        .unwrap();
    let (a, b) = (parts_of(&original), parts_of(&saved));
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
    for (name, data) in &a {
        if name != "word/document.xml" {
            assert_eq!(data, &b[name], "{name}");
        }
    }
    let old = doc_xml(&original);
    let new = doc_xml(&saved);
    let ps = paragraphs(doc.body());
    // O primeiro e o terceiro parágrafos e o que fica entre os blocos saem iguais.
    assert!(new.contains(&old[ps[0].src.clone()]));
    assert!(new.contains(&old[ps[2].src.clone()]));
    assert!(new.contains("\n  <w:bookmarkStart w:id=\"9\" w:name=\"solto\"/>"));
    assert!(new.contains(r#"<w:bookmarkEnd w:id="9"/><w:p><w:r><w:t>terceiro"#));
    assert!(new.ends_with(&old[old.find("<w:sectPr>").unwrap()..]));
    // O trecho não reformatado mantém o rPr; marcador e campo no lugar.
    assert!(new.contains(
        r#"<w:rPr><w:b/><w:color w:val="FF0000"/></w:rPr><w:t xml:space="preserve">Olá </w:t>"#
    ));
    let again = Document::open(saved).unwrap();
    let qs = paragraphs(again.body());
    assert_eq!(text(qs[1]), "Olá Papeo[4] fim");
    let kinds: Vec<_> = qs[1]
        .items
        .iter()
        .map(|i| match i {
            Inline::Text { text, .. } => text.clone(),
            Inline::Mark { kind, .. } => format!("{kind:?}"),
            Inline::Kept { kind, .. } => format!("{kind:?}"),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "Olá ",
            "BookmarkStart",
            "Papeo",
            "BookmarkEnd",
            "Field(\"PAGE\")",
            " fim"
        ]
    );
    assert!(texts(qs[1])[0].1.bold);
    assert_eq!(qs[0].style.as_deref(), Some("Ttulo1"));
}

#[test]
fn reformatting_writes_props_in_schema_order() {
    let body = concat!(
        r#"<w:p><w:pPr><w:pStyle w:val="Normal"/><w:spacing w:after="0"/><w:rPr><w:sz w:val="30"/></w:rPr></w:pPr>"#,
        r#"<w:r><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial"/><w:sz w:val="28"/><w:lang w:val="pt-BR"/></w:rPr><w:t>um</w:t></w:r></w:p>"#,
    );
    let mut pkg = Pkg::new(body);
    pkg.styles = Some(styles_xml(""));
    let doc = pkg.open();
    let mut p = para_edit(&doc, 0);
    // Centraliza, recua 1 cm e põe itálico e realce amarelo.
    let f = p.fmt.as_mut().unwrap();
    f.align = Align::Center;
    f.ind_left = 567;
    if let EditInline::Text { fmt: Some(r), .. } = &mut p.items[0] {
        r.italic = true;
        r.highlight = Some("FFFF00".into());
    }
    let saved = doc
        .save(&replace(&doc, 0, EditBlock::Paragraph(p)))
        .unwrap();
    let xml = doc_xml(&saved);
    assert!(
        xml.contains(r#"<w:pPr><w:pStyle w:val="Normal"/><w:spacing w:after="0"/><w:ind w:left="567" w:right="0" w:firstLine="0"/><w:jc w:val="center"/><w:rPr><w:sz w:val="30"/></w:rPr></w:pPr>"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial"/><w:i/><w:iCs/><w:sz w:val="28"/><w:highlight w:val="yellow"/><w:lang w:val="pt-BR"/></w:rPr>"#),
        "{xml}"
    );
    let again = Document::open(saved).unwrap();
    let q = paragraphs(again.body())[0];
    assert_eq!(q.fmt.align, Align::Center);
    assert_eq!(q.fmt.ind_left, 567);
    let r = texts(q)[0].1;
    assert!(r.italic);
    assert_eq!(r.highlight.as_deref(), Some("FFFF00"));
    assert_eq!(r.font.as_deref(), Some("Arial"));
}

#[test]
fn splitting_a_paragraph_keeps_one_section_break() {
    let body = concat!(
        r#"<w:p w14:paraId="00000001" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:pPr><w:r><w:t>antes depois</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>seção 2</w:t></w:r></w:p>"#,
        r#"<w:sectPr><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/></w:sectPr>"#,
    );
    let doc = Pkg::new(body).open();
    let mut a = para_edit(&doc, 0);
    let mut b = a.clone();
    set_text(&mut a, 0, "antes");
    set_text(&mut b, 0, "depois");
    let mut e = Edit::unchanged(doc.body());
    e.body
        .splice(0..1, [EditBlock::Paragraph(a), EditBlock::Paragraph(b)]);
    let saved = doc.save(&e).unwrap();
    let xml = doc_xml(&saved);
    assert_eq!(xml.matches("w14:paraId").count(), 1);
    assert_eq!(xml.matches("<w:sectPr>").count(), 2);
    let again = Document::open(saved).unwrap();
    let ps = paragraphs(again.body());
    assert_eq!(
        ps.iter().map(|p| text(p)).collect::<Vec<_>>(),
        ["antes", "depois", "seção 2"]
    );
    assert_eq!(ps[0].section_end, None);
    assert_eq!(ps[1].section_end, Some(0));
    assert_eq!(again.sections().len(), 2);
}

#[test]
fn deleting_and_inserting_blocks() {
    let body = concat!(
        r#"<w:p><w:r><w:t>um</w:t></w:r></w:p>"#,
        r#"<w:bookmarkStart w:id="3" w:name="b"/><w:p><w:r><w:t>dois</w:t></w:r></w:p><w:bookmarkEnd w:id="3"/>"#,
        r#"<w:p><w:r><w:t>três</w:t></w:r></w:p>"#,
    );
    let mut pkg = Pkg::new(body);
    pkg.styles = Some(styles_xml(""));
    let doc = pkg.open();
    let ids: Vec<u32> = doc.body().iter().map(|b| b.id()).collect();
    let novo = EditPara {
        style: Some("Ttulo1".into()),
        items: vec![EditInline::Text {
            text: "novo\tcom tab".into(),
            fmt: None,
            link: None,
            from: None,
        }],
        ..EditPara::default()
    };
    let e = Edit {
        body: vec![
            EditBlock::Keep(ids[0]),
            EditBlock::Paragraph(novo),
            EditBlock::Keep(ids[2]),
        ],
        images: vec![],
    };
    let saved = doc.save(&e).unwrap();
    let xml = doc_xml(&saved);
    // Os marcadores em volta do excluído ficam.
    assert!(xml.contains(r#"<w:bookmarkStart w:id="3" w:name="b"/>"#));
    assert!(xml.contains(r#"<w:bookmarkEnd w:id="3"/>"#));
    let again = Document::open(saved).unwrap();
    let ps = paragraphs(again.body());
    assert_eq!(
        ps.iter().map(|p| text(p)).collect::<Vec<_>>(),
        ["um", "novo\tcom tab", "três"]
    );
    assert_eq!(ps[1].style.as_deref(), Some("Ttulo1"));

    // Tudo apagado: sobra um parágrafo vazio.
    let saved = doc
        .save(&Edit {
            body: vec![],
            images: vec![],
        })
        .unwrap();
    let again = Document::open(saved).unwrap();
    assert_eq!(paragraphs(again.body()).len(), 1);
}

#[test]
fn table_rows_columns_and_merges() {
    let body = concat!(
        r#"<w:tbl><w:tblPr><w:tblStyle w:val="Grade"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>"#,
        r#"<w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:shd w:val="clear" w:fill="EEEEEE"/></w:tcPr><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr>"#,
        r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:vMerge/></w:tcPr><w:p/></w:tc><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>D</w:t></w:r></w:p></w:tc></w:tr>"#,
        r#"</w:tbl><w:p/>"#,
    );
    let mut pkg = Pkg::new(body);
    pkg.styles = Some(styles_xml(""));
    let doc = pkg.open();
    let Block::Table(t) = &doc.body()[0] else {
        panic!()
    };
    // Edita o texto de B e acrescenta uma linha no fim e uma coluna.
    let b = paragraphs(&t.rows[0].cells[1].blocks)[0];
    let mut pb = EditPara::from_paragraph(b);
    set_text(&mut pb, 0, "B2");
    let mut et = EditTable::from_table(t);
    et.rows[0] = EditRow::New {
        like: Some(t.rows[0].src.clone()),
        grid_before: 0,
        cells: vec![
            EditCell::Keep(t.rows[0].cells[0].src.clone()),
            EditCell::New {
                like: Some(t.rows[0].cells[1].src.clone()),
                width: None,
                grid_span: 1,
                v_merge: VMerge::None,
                blocks: vec![EditBlock::Paragraph(pb)],
            },
        ],
    };
    let new_cell = |t: &str| EditCell::New {
        like: None,
        width: Some(3000),
        grid_span: 1,
        v_merge: VMerge::None,
        blocks: vec![EditBlock::Paragraph(EditPara {
            items: vec![EditInline::Text {
                text: t.into(),
                fmt: None,
                link: None,
                from: None,
            }],
            ..EditPara::default()
        })],
    };
    et.rows.push(EditRow::New {
        like: Some(t.rows[1].src.clone()),
        grid_before: 0,
        cells: vec![new_cell("E"), new_cell("F")],
    });
    let saved = doc
        .save(&replace(&doc, 0, EditBlock::Table(et.clone())))
        .unwrap();
    let xml = doc_xml(&saved);
    assert!(xml.contains(
        r#"<w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:shd w:val="clear" w:fill="EEEEEE"/></w:tcPr>"#
    ));
    assert!(xml.contains(r#"<w:trPr><w:tblHeader/></w:trPr>"#));
    let again = Document::open(saved).unwrap();
    let Block::Table(u) = &again.body()[0] else {
        panic!()
    };
    let cell_text = |r: usize, c: usize| text(paragraphs(&u.rows[r].cells[c].blocks)[0]);
    assert_eq!(u.rows.len(), 3);
    assert_eq!(cell_text(0, 1), "B2");
    assert_eq!(cell_text(2, 0), "E");
    assert_eq!(u.rows[0].cells[0].row_span, 2);
    assert_eq!(u.rows[0].cells[1].shading.as_deref(), Some("EEEEEE"));
    assert!(u.rows[0].header);

    // Mescla vertical sem célula em cima e linha mais larga que a grade: recusadas.
    let mut bad = et.clone();
    bad.rows.insert(
        0,
        EditRow::New {
            like: None,
            grid_before: 0,
            cells: vec![
                EditCell::New {
                    like: None,
                    width: None,
                    grid_span: 1,
                    v_merge: VMerge::Continue,
                    blocks: vec![],
                },
                new_cell("x"),
            ],
        },
    );
    assert!(matches!(
        doc.save(&replace(&doc, 0, EditBlock::Table(bad))),
        Err(Error::BadEdit(_))
    ));
    let mut wide = et.clone();
    wide.rows.push(EditRow::New {
        like: None,
        grid_before: 1,
        cells: vec![new_cell("1"), new_cell("2")],
    });
    assert!(matches!(
        doc.save(&replace(&doc, 0, EditBlock::Table(wide))),
        Err(Error::BadEdit(_))
    ));

    // Tabela nova no fim do corpo: o Word quer um parágrafo depois dela.
    let mut e = Edit::unchanged(doc.body());
    e.body.pop();
    e.body.push(EditBlock::Table(EditTable {
        from: None,
        grid: vec![4000],
        rows: vec![EditRow::New {
            like: None,
            grid_before: 0,
            cells: vec![new_cell("só")],
        }],
    }));
    let xml = doc_xml(&doc.save(&e).unwrap());
    assert!(
        xml.contains("</w:tbl><w:p/><w:sectPr")
            || xml.ends_with("</w:tbl><w:p/></w:body></w:document>"),
        "{xml}"
    );
}

#[test]
fn new_list_image_and_style_read_back() {
    let doc = Document::blank("pt-BR").unwrap();
    let sec = &doc.sections()[0];
    assert_eq!((sec.page_width, sec.page_height), (11_906, 16_838));
    assert_eq!((sec.margin_left, sec.margin_top), (1417, 1417));
    assert!(doc.styles().iter().any(|s| s.id == "Heading1"));
    // PNG 2×1 válido o bastante para o cabeçalho.
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&2u32.to_be_bytes());
    png.extend_from_slice(&1u32.to_be_bytes());
    png.extend_from_slice(b"\x08\x06\0\0\0rest");
    assert_eq!(
        image_info(&png),
        Some(ImageInfo {
            ext: "png",
            width: 2,
            height: 1
        })
    );
    assert_eq!(image_info(b"<svg/>"), None);
    let item = |t: &str| EditInline::Text {
        text: t.into(),
        fmt: None,
        link: None,
        from: None,
    };
    let list = |level| {
        Some(ListRef::New {
            key: 1,
            bullet: false,
            level,
            restart_of: None,
        })
    };
    let mut first = para_edit(&doc, 0);
    first.style = Some("Heading1".into());
    first.items = vec![item("Capítulo")];
    let body = vec![
        EditBlock::Paragraph(first),
        EditBlock::Paragraph(EditPara {
            list: list(0),
            items: vec![item("um")],
            ..EditPara::default()
        }),
        EditBlock::Paragraph(EditPara {
            list: list(1),
            items: vec![item("um.a")],
            ..EditPara::default()
        }),
        EditBlock::Paragraph(EditPara {
            list: list(0),
            items: vec![item("dois")],
            ..EditPara::default()
        }),
        EditBlock::Paragraph(EditPara {
            style: Some("Quote".into()),
            items: vec![EditInline::Image {
                src: None,
                part: "new:0".into(),
                width_emu: 2 * 9525,
                height_emu: 9525,
                alt: "logo <teste>".into(),
                link: None,
            }],
            ..EditPara::default()
        }),
    ];
    let saved = doc
        .save(&Edit {
            body,
            images: vec![png.clone()],
        })
        .unwrap();
    let parts = parts_of(&saved);
    assert!(parts.contains_key("word/numbering.xml"));
    assert_eq!(parts["word/media/papeo1.png"], png);
    let ct = String::from_utf8(parts["[Content_Types].xml"].clone()).unwrap();
    assert!(ct.contains(r#"<Default Extension="png" ContentType="image/png"/>"#));
    assert!(ct.contains("numbering+xml"));
    let again = Document::open(saved).unwrap();
    let ps = paragraphs(again.body());
    assert_eq!(ps[0].style.as_deref(), Some("Heading1"));
    assert_eq!(ps[0].fmt.outline, Some(0));
    let labels: Vec<_> = ps[1..4]
        .iter()
        .map(|p| p.list.as_ref().unwrap().label.clone())
        .collect();
    assert_eq!(labels, ["1.", "a.", "2."]);
    assert_eq!(ps[2].fmt.ind_left, 1440);
    let Inline::Image { image, .. } = &ps[4].items[0] else {
        panic!("{:?}", ps[4].items)
    };
    assert_eq!(image.part, "word/media/papeo1.png");
    assert_eq!(image.alt, "logo <teste>");
    assert_eq!(again.image(&image.part).unwrap(), png);

    // Estilo que o documento não tinha entra no styles.xml.
    let mut pkg = Pkg::new(r#"<w:p><w:r><w:t>x</w:t></w:r></w:p>"#);
    pkg.styles = Some(styles_xml(""));
    let doc = pkg.open();
    let mut p = para_edit(&doc, 0);
    p.style = Some("Quote".into());
    let saved = doc
        .save(&replace(&doc, 0, EditBlock::Paragraph(p)))
        .unwrap();
    let again = Document::open(saved).unwrap();
    let q = paragraphs(again.body())[0];
    assert_eq!(q.style.as_deref(), Some("Quote"));
    assert_eq!(q.fmt.align, Align::Center);
    assert!(texts(q)[0].1.italic);
}

#[test]
fn resized_image_and_restarted_list() {
    let mut body = format!(r#"<w:p>{}</w:p>"#, drawing(r#"r:embed="rImg""#, false, PIC));
    body.push_str(concat!(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>a</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>b</w:t></w:r></w:p>"#,
    ));
    let mut pkg = Pkg::new(&body);
    pkg.rels = vec![("rImg", "image", "media/image1.png", false)];
    pkg.parts = vec![(
        "word/media/image1.png".into(),
        b"\x89PNG\r\n\x1a\nfalso".to_vec(),
    )];
    pkg.numbering = Some(format!(
        r#"<w:numbering {NS}><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1)"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#
    ));
    let doc = pkg.open();
    let mut img = para_edit(&doc, 0);
    if let EditInline::Image {
        width_emu,
        height_emu,
        ..
    } = &mut img.items[0]
    {
        *width_emu /= 2;
        *height_emu /= 2;
    }
    let mut b = para_edit(&doc, 2);
    b.list = Some(ListRef::New {
        key: 7,
        bullet: false,
        level: 0,
        restart_of: Some(1),
    });
    let mut e = Edit::unchanged(doc.body());
    e.body[0] = EditBlock::Paragraph(img);
    e.body[2] = EditBlock::Paragraph(b);
    let saved = doc.save(&e).unwrap();
    let numbering = String::from_utf8(parts_of(&saved)["word/numbering.xml"].clone()).unwrap();
    // `num` novo depois dos existentes, apontando a mesma definição.
    assert!(numbering.ends_with(r#"<w:num w:numId="2"><w:abstractNumId w:val="0"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride><w:lvlOverride w:ilvl="1"><w:startOverride w:val="1"/></w:lvlOverride><w:lvlOverride w:ilvl="2"><w:startOverride w:val="1"/></w:lvlOverride><w:lvlOverride w:ilvl="3"><w:startOverride w:val="1"/></w:lvlOverride><w:lvlOverride w:ilvl="4"><w:startOverride w:val="1"/></w:lvlOverride><w:lvlOverride w:ilvl="5"><w:startOverride w:val="1"/></w:lvlOverride><w:lvlOverride w:ilvl="6"><w:startOverride w:val="1"/></w:lvlOverride><w:lvlOverride w:ilvl="7"><w:startOverride w:val="1"/></w:lvlOverride><w:lvlOverride w:ilvl="8"><w:startOverride w:val="1"/></w:lvlOverride></w:num></w:numbering>"#), "{numbering}");
    let again = Document::open(saved).unwrap();
    let ps = paragraphs(again.body());
    let Inline::Image { image, .. } = &ps[0].items[0] else {
        panic!()
    };
    assert_eq!((image.width_emu, image.height_emu), (952_500, 476_250));
    assert_eq!(ps[1].list.as_ref().unwrap().label, "1)");
    assert_eq!(ps[2].list.as_ref().unwrap().label, "1)");
}

#[test]
fn invalid_edits_are_refused() {
    let fld = |t: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{t}"/></w:r>"#);
    let body = format!(
        concat!(
            r#"<w:p><w:r><w:t>livre</w:t></w:r></w:p>"#,
            r#"<w:p><w:ins w:author="Ana"><w:r><w:t>revisado</w:t></w:r></w:ins></w:p>"#,
            r#"<w:p>{}<w:r><w:instrText>TOC</w:instrText></w:r>{}<w:r><w:t>1</w:t></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>2</w:t></w:r>{}</w:p>"#,
        ),
        fld("begin"),
        fld("separate"),
        fld("end")
    );
    let doc = Pkg::new(&body).open();
    let ids: Vec<u32> = doc.body().iter().map(|b| b.id()).collect();
    let refused = |e: &Edit| matches!(doc.save(e), Err(Error::BadEdit(_)));
    // Parágrafo travado não se reescreve (mas pode sair inteiro).
    assert!(refused(&replace(
        &doc,
        1,
        EditBlock::Paragraph(para_edit(&doc, 1))
    )));
    let mut e = Edit::unchanged(doc.body());
    e.body.remove(1);
    assert!(doc.save(&e).is_ok());
    // Sumário que atravessa parágrafos: inteiro ou nada.
    let mut e = Edit::unchanged(doc.body());
    e.body.remove(3);
    assert!(refused(&e));
    e.body.remove(2);
    assert!(doc.save(&e).is_ok());
    // Fora de ordem, repetido, id que não existe.
    assert!(refused(&Edit {
        body: vec![EditBlock::Keep(ids[1]), EditBlock::Keep(ids[0])],
        images: vec![]
    }));
    assert!(refused(&Edit {
        body: vec![EditBlock::Keep(ids[0]), EditBlock::Keep(ids[0])],
        images: vec![]
    }));
    assert!(refused(&Edit {
        body: vec![EditBlock::Keep(999)],
        images: vec![]
    }));
    // Trecho de outro lugar, imagem que não é imagem, link inexistente.
    let mut p = para_edit(&doc, 0);
    p.items.push(EditInline::Keep(0..5));
    assert!(refused(&replace(&doc, 0, EditBlock::Paragraph(p))));
    let mut p = para_edit(&doc, 0);
    p.items.push(EditInline::Image {
        src: None,
        part: "new:0".into(),
        width_emu: 1,
        height_emu: 1,
        alt: String::new(),
        link: None,
    });
    let mut e = replace(&doc, 0, EditBlock::Paragraph(p));
    e.images.push(b"<svg onload=x/>".to_vec());
    assert!(refused(&e));
    let mut p = para_edit(&doc, 0);
    if let EditInline::Text { link, .. } = &mut p.items[0] {
        *link = Some(3);
    }
    assert!(refused(&replace(&doc, 0, EditBlock::Paragraph(p))));
}

/// Grava amostras para conferir em outros programas (R14):
/// `PAPEO_DOCX_SAMPLES=<pasta> cargo test -p papeo-office --test docx -- --ignored samples`.
#[test]
#[ignore]
fn samples_for_manual_check() {
    let Ok(dir) = std::env::var("PAPEO_DOCX_SAMPLES") else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    let doc = Document::blank("pt-BR").unwrap();
    let item = |t: &str| EditInline::Text {
        text: t.into(),
        fmt: None,
        link: None,
        from: None,
    };
    let para = |style: Option<&str>, list: Option<ListRef>, t: &str| {
        EditBlock::Paragraph(EditPara {
            style: style.map(str::to_string),
            list,
            items: vec![item(t)],
            ..EditPara::default()
        })
    };
    // PNG 1×1 completo (IHDR, IDAT, IEND).
    let png = vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, 0x49, 0x48, 0x44, 0x52, 0,
        0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 0x0D, 0x49, 0x44,
        0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0, 0x05, 0x00, 0x01, 0xFF,
        0x89, 0x99, 0x3D, 0x1D, 0, 0, 0, 0, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let cell = |t: &str| EditCell::New {
        like: None,
        width: Some(3000),
        grid_span: 1,
        v_merge: VMerge::None,
        blocks: vec![para(None, None, t)],
    };
    let list = |level| {
        Some(ListRef::New {
            key: 1,
            bullet: true,
            level,
            restart_of: None,
        })
    };
    let body = vec![
        para(Some("Title"), None, "Documento de teste"),
        para(Some("Heading1"), None, "Primeira parte"),
        para(None, None, "Texto comum com acentuação: ção, ã, é."),
        para(None, list(0), "item um"),
        para(None, list(1), "item um.a"),
        EditBlock::Table(EditTable {
            from: None,
            grid: vec![3000, 3000],
            rows: vec![
                EditRow::New {
                    like: None,
                    grid_before: 0,
                    cells: vec![cell("A1"), cell("B1")],
                },
                EditRow::New {
                    like: None,
                    grid_before: 0,
                    cells: vec![cell("A2"), cell("B2")],
                },
            ],
        }),
        EditBlock::Paragraph(EditPara {
            style: Some("Quote".into()),
            items: vec![
                item("Imagem: "),
                EditInline::Image {
                    src: None,
                    part: "new:0".into(),
                    width_emu: 914_400,
                    height_emu: 914_400,
                    alt: "ponto".into(),
                    link: None,
                },
            ],
            ..EditPara::default()
        }),
    ];
    let bytes = doc
        .save(&Edit {
            body,
            images: vec![png],
        })
        .unwrap();
    std::fs::write(dir.join("papeo-novo.docx"), bytes).unwrap();
}

/// Achados da revisão da etapa 2: o que a interface manda não gera arquivo
/// inválido nem perde o que não foi editado.
#[test]
fn review_of_saving() {
    let fld = |t: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{t}"/></w:r>"#);
    let body = format!(
        concat!(
            // 0: linha de sumário: link com texto, tabulação e campo.
            r#"<w:p><w:hyperlink w:anchor="_Toc1"><w:r><w:t>Intro</w:t></w:r><w:r><w:tab/></w:r>{b}<w:r><w:instrText>PAGEREF _Toc1</w:instrText></w:r>{s}<w:r><w:t>3</w:t></w:r>{e}</w:hyperlink></w:p>"#,
            // 1: imagem e chamada de comentário com formatação no trecho.
            r#"<w:p>{img}<w:r><w:rPr><w:rStyle w:val="Ref"/><w:noProof/></w:rPr><w:commentReference w:id="0"/></w:r><w:r><w:t>fim</w:t></w:r></w:p>"#,
            // 2–3 e 4–5: dois campos que atravessam parágrafos, lado a lado.
            r#"<w:p>{b}<w:r><w:instrText>TOC</w:instrText></w:r>{s}<w:r><w:t>a</w:t></w:r></w:p><w:p><w:r><w:t>b</w:t></w:r>{e}</w:p>"#,
            r#"<w:p>{b}<w:r><w:instrText>INDEX</w:instrText></w:r>{s}<w:r><w:t>c</w:t></w:r></w:p><w:p><w:r><w:t>d</w:t></w:r>{e}</w:p>"#,
            // 6: tabela.
            r#"<w:tbl><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/>"#,
        ),
        b = fld("begin"),
        s = fld("separate"),
        e = fld("end"),
        img = drawing(r#"r:embed="rImg""#, false, PIC),
    );
    let mut pkg = Pkg::new(&body);
    pkg.rels = vec![("rImg", "image", "media/image1.png", false)];
    pkg.parts = vec![(
        "word/media/image1.png".into(),
        b"\x89PNG\r\n\x1a\nfalso".to_vec(),
    )];
    let doc = pkg.open();
    let refused = |e: &Edit| matches!(doc.save(e), Err(Error::BadEdit(_)));

    // Linha de sumário reescrita: tabulação e campo continuam no link.
    let mut toc = para_edit(&doc, 0);
    set_text(&mut toc, 0, "Introdução");
    let xml = doc_xml(
        &doc.save(&replace(&doc, 0, EditBlock::Paragraph(toc)))
            .unwrap(),
    );
    let link = &xml[xml.find("<w:hyperlink").unwrap()..xml.find("</w:hyperlink>").unwrap()];
    assert!(
        link.contains("Introdução") && link.contains("<w:tab/>") && link.contains("PAGEREF"),
        "{link}"
    );
    assert_eq!(xml.matches("<w:hyperlink").count(), 1);

    // Itens dentro do trecho saem com o rPr original.
    let mut p1 = para_edit(&doc, 1);
    set_text(&mut p1, 2, "final");
    let saved = doc
        .save(&replace(&doc, 1, EditBlock::Paragraph(p1.clone())))
        .unwrap();
    let xml = doc_xml(&saved);
    assert!(xml.contains(r#"<w:r><w:rPr><w:rStyle w:val="Ref"/><w:noProof/></w:rPr><w:commentReference w:id="0"/></w:r>"#), "{xml}");
    assert_eq!(xml.matches("<wp:docPr").count(), 1);

    // Nada do original sai duas vezes.
    let mut twice = p1.clone();
    twice.items.push(p1.items[0].clone()); // a mesma imagem
    assert!(refused(&replace(&doc, 1, EditBlock::Paragraph(twice))));
    let mut both = Edit::unchanged(doc.body());
    both.body.insert(2, EditBlock::Paragraph(p1.clone())); // parágrafo mantido e reescrito
    assert!(refused(&both));
    let Block::Table(t) = &doc.body()[6] else {
        panic!()
    };
    let inner = t.rows[0].cells[0].blocks[0].id();
    let mut nested = Edit::unchanged(doc.body());
    nested.body.push(EditBlock::Keep(inner)); // de dentro da tabela mantida
    assert!(refused(&nested));

    // Grupos de campo são por campo: tirar um inteiro pode.
    let ids: Vec<u32> = doc.body().iter().map(|b| b.id()).collect();
    let mut one = Edit::unchanged(doc.body());
    one.body
        .retain(|b| !matches!(b, EditBlock::Keep(id) if *id == ids[4] || *id == ids[5]));
    assert!(doc.save(&one).is_ok());
    one.body
        .retain(|b| !matches!(b, EditBlock::Keep(id) if *id == ids[2]));
    assert!(refused(&one));

    // Nomes com caracteres de controle e link de outra parte: recusados.
    let mut bad_style = para_edit(&doc, 1);
    bad_style.style = Some("a\u{1}b".into());
    assert!(refused(&replace(&doc, 1, EditBlock::Paragraph(bad_style))));
    let mut bad_font = para_edit(&doc, 1);
    if let EditInline::Text { fmt: Some(f), .. } = &mut bad_font.items[2] {
        f.font = Some("Arial\u{0}".into());
    }
    assert!(refused(&replace(&doc, 1, EditBlock::Paragraph(bad_font))));
}

#[test]
fn document_without_namespace_prefix() {
    let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let doc_xml_src = format!(
        r#"<?xml version="1.0"?><document xmlns="{ns}"><body><p><r><t>um</t></r></p><sectPr/></body></document>"#
    );
    let num = format!(
        r#"<numbering xmlns="{ns}"><abstractNum abstractNumId="0"><lvl ilvl="0"><start val="1"/><numFmt val="decimal"/><lvlText val="%1."/></lvl></abstractNum><num numId="1"><abstractNumId val="0"/></num></numbering>"#
    );
    let parts = vec![
        (
            "[Content_Types].xml".to_string(),
            format!(r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="{MAIN_CT}"/></Types>"#).into_bytes(),
        ),
        (
            "_rels/.rels".to_string(),
            format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/></Relationships>"#).into_bytes(),
        ),
        (
            "word/_rels/document.xml.rels".to_string(),
            format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/numbering" Target="numbering.xml"/></Relationships>"#).into_bytes(),
        ),
        ("word/document.xml".to_string(), doc_xml_src.into_bytes()),
        ("word/numbering.xml".to_string(), num.into_bytes()),
    ];
    let doc = Document::open(zip_of(&parts)).unwrap();
    let mut p = para_edit(&doc, 0);
    p.fmt.as_mut().unwrap().align = Align::Center;
    p.list = Some(ListRef::New {
        key: 1,
        bullet: true,
        level: 0,
        restart_of: None,
    });
    let saved = doc
        .save(&replace(&doc, 0, EditBlock::Paragraph(p)))
        .unwrap();
    let xml = doc_xml(&saved);
    assert!(
        xml.starts_with(&format!(
            r#"<?xml version="1.0"?><document xmlns:w="{ns}" xmlns="{ns}">"#
        )),
        "{xml}"
    );
    assert!(xml.contains(r#"<w:jc w:val="center"/>"#));
    let again = Document::open(saved).unwrap();
    let q = paragraphs(again.body())[0];
    assert_eq!(q.fmt.align, Align::Center);
    assert_eq!(q.list.as_ref().unwrap().label, "•");
}

/// Etapa 4 (R4, R6): formatação de um estilo para a tela e o estilo
/// seguinte do Enter; estilo embutido que o arquivo não tem vem da
/// definição do Papeo sobre o padrão do documento.
#[test]
fn style_format_for_the_editor() {
    let mut pkg = Pkg::new(r#"<w:p><w:r><w:t>x</w:t></w:r></w:p>"#);
    pkg.styles = Some(styles_xml(""));
    pkg.theme = Some(THEME.into());
    let doc = pkg.open();
    let (p, r) = doc.style_format(Some("Ttulo1"));
    assert_eq!(
        (p.space_before, p.space_after, p.keep_next, p.outline),
        (240, 0, true, Some(0))
    );
    assert_eq!(
        (r.font.as_deref(), r.size, r.bold, r.color.as_deref()),
        (Some("Aptos Display"), Some(32), true, Some("2F5496"))
    );
    let heading = doc.styles().iter().find(|s| s.id == "Ttulo1").unwrap();
    assert_eq!(heading.next.as_deref(), Some("Normal"));
    let (p, r) = doc.style_format(None);
    assert_eq!(
        (p.space_after, p.line, r.size, r.font.as_deref()),
        (160, Some((259, LineRule::Auto)), Some(22), Some("Aptos"))
    );
    // Embutido ausente: Quote sobre o Normal do arquivo.
    let (p, r) = doc.style_format(Some("Quote"));
    assert_eq!(
        (p.align, p.ind_left, p.space_after, r.italic, r.size),
        (Align::Center, 864, 160, true, Some(22))
    );
    // Desconhecido e não embutido: o padrão.
    assert_eq!(doc.style_format(Some("Nada")), doc.style_format(None));
}
