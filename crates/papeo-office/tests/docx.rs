//! Spec 50, etapa 1: leitura de `.docx`. Pacotes montados à mão, com dados
//! sintéticos.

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
