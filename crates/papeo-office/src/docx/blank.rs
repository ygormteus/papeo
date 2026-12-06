//! Documento novo (spec 50, R1): A4, margens de 2,5 cm, estilo Normal e os
//! estilos de título do Word. Os mesmos estilos entram num documento que
//! não os tenha quando a pessoa os escolhe.

use std::io::{Cursor, Write as _};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::Document;
use crate::error::{corrupt, Error};
use crate::xml::escape;

const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

/// Estilos de parágrafo que o Papeo cria (ids do Word).
pub(crate) const BUILTIN: &[&str] = &[
    "Normal",
    "Title",
    "Subtitle",
    "Heading1",
    "Heading2",
    "Heading3",
    "Quote",
    "ListParagraph",
];

/// Definição de um estilo de [`BUILTIN`] com o prefixo da parte (`w:`).
pub(crate) fn style_xml(id: &str, p: &str) -> String {
    let heading = |n: u8, before: u32, size: u32, color: &str| {
        format!(
            concat!(
                r#"<w:style w:type="paragraph" w:styleId="Heading{n}"><w:name w:val="heading {n}"/>"#,
                r#"<w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="9"/>{un}<w:qFormat/>"#,
                r#"<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="{before}" w:after="0"/><w:outlineLvl w:val="{lvl}"/></w:pPr>"#,
                r#"<w:rPr><w:rFonts w:ascii="Calibri Light" w:hAnsi="Calibri Light" w:eastAsia="Calibri Light" w:cs="Calibri Light"/><w:color w:val="{color}"/><w:sz w:val="{size}"/><w:szCs w:val="{size}"/></w:rPr></w:style>"#
            ),
            n = n,
            un = if n > 1 { "<w:unhideWhenUsed/>" } else { "" },
            before = before,
            lvl = n - 1,
            color = color,
            size = size
        )
    };
    let x = match id {
        "Normal" => r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>"#.to_string(),
        "Title" => concat!(
            r#"<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="10"/><w:qFormat/>"#,
            r#"<w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/><w:contextualSpacing/></w:pPr>"#,
            r#"<w:rPr><w:rFonts w:ascii="Calibri Light" w:hAnsi="Calibri Light" w:eastAsia="Calibri Light" w:cs="Calibri Light"/><w:spacing w:val="-10"/><w:kern w:val="28"/><w:sz w:val="56"/><w:szCs w:val="56"/></w:rPr></w:style>"#
        )
        .to_string(),
        "Subtitle" => concat!(
            r#"<w:style w:type="paragraph" w:styleId="Subtitle"><w:name w:val="Subtitle"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="11"/><w:qFormat/>"#,
            r#"<w:rPr><w:color w:val="5A5A5A"/><w:spacing w:val="15"/></w:rPr></w:style>"#
        )
        .to_string(),
        "Heading1" => heading(1, 240, 32, "2F5496"),
        "Heading2" => heading(2, 40, 26, "2F5496"),
        "Heading3" => heading(3, 40, 24, "1F3763"),
        "Quote" => concat!(
            r#"<w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="29"/><w:qFormat/>"#,
            r#"<w:pPr><w:spacing w:before="200" w:after="160"/><w:ind w:left="864" w:right="864"/><w:jc w:val="center"/></w:pPr>"#,
            r#"<w:rPr><w:i/><w:iCs/><w:color w:val="404040"/></w:rPr></w:style>"#
        )
        .to_string(),
        "ListParagraph" => concat!(
            r#"<w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:uiPriority w:val="34"/><w:qFormat/>"#,
            r#"<w:pPr><w:ind w:left="720"/><w:contextualSpacing/></w:pPr></w:style>"#
        )
        .to_string(),
        _ => return String::new(),
    };
    if p == "w:" {
        x
    } else {
        x.replace("<w:", &format!("<{p}"))
            .replace("</w:", &format!("</{p}"))
            .replace(" w:", &format!(" {p}"))
    }
}

/// Pacote do documento vazio; `lang` é o idioma do texto (`pt-BR`).
pub fn blank_bytes(lang: &str) -> Result<Vec<u8>, Error> {
    let lang = escape(lang);
    let mut styles = format!(
        concat!(
            r#"{head}<w:styles {ns}><w:docDefaults><w:rPrDefault><w:rPr>"#,
            r#"<w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="Calibri" w:cs="Calibri"/>"#,
            r#"<w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="{lang}" w:eastAsia="en-US" w:bidi="ar-SA"/></w:rPr></w:rPrDefault>"#,
            r#"<w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>"#
        ),
        head = HEAD,
        ns = NS,
        lang = lang
    );
    for id in BUILTIN {
        styles.push_str(&style_xml(id, "w:"));
    }
    styles.push_str(concat!(
        r#"<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/><w:unhideWhenUsed/></w:style>"#,
        r#"<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:uiPriority w:val="99"/><w:semiHidden/><w:unhideWhenUsed/>"#,
        r#"<w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>"#,
        r#"<w:style w:type="numbering" w:default="1" w:styleId="NoList"><w:name w:val="No List"/><w:uiPriority w:val="99"/><w:semiHidden/><w:unhideWhenUsed/></w:style>"#,
        "</w:styles>"
    ));
    let document = format!(
        concat!(
            r#"{head}<w:document {ns}><w:body><w:p/>"#,
            r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>"#,
            r#"<w:pgMar w:top="1417" w:right="1417" w:bottom="1417" w:left="1417" w:header="708" w:footer="708" w:gutter="0"/>"#,
            r#"<w:cols w:space="708"/><w:docGrid w:linePitch="360"/></w:sectPr></w:body></w:document>"#
        ),
        head = HEAD,
        ns = NS
    );
    let settings = format!(
        concat!(
            r#"{head}<w:settings {ns}><w:defaultTabStop w:val="708"/><w:characterSpacingControl w:val="doNotCompress"/>"#,
            r#"<w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#
        ),
        head = HEAD,
        ns = NS
    );
    let parts: [(&str, String); 6] = [
        (
            "[Content_Types].xml",
            format!(
                concat!(
                    r#"{head}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
                    r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
                    r#"<Default Extension="xml" ContentType="application/xml"/>"#,
                    r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#,
                    r#"<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#,
                    r#"<Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/>"#,
                    "</Types>"
                ),
                head = HEAD
            ),
        ),
        (
            "_rels/.rels",
            format!(
                concat!(
                    r#"{head}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
                    r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>"#,
                    "</Relationships>"
                ),
                head = HEAD
            ),
        ),
        ("word/document.xml", document),
        (
            "word/_rels/document.xml.rels",
            format!(
                concat!(
                    r#"{head}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
                    r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
                    r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/>"#,
                    "</Relationships>"
                ),
                head = HEAD
            ),
        ),
        ("word/styles.xml", styles),
        ("word/settings.xml", settings),
    ];
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, data) in parts {
        z.start_file(name, opts).map_err(corrupt)?;
        z.write_all(data.as_bytes()).map_err(corrupt)?;
    }
    Ok(z.finish().map_err(corrupt)?.into_inner())
}

impl Document {
    /// Documento novo vazio (R1).
    pub fn blank(lang: &str) -> Result<Document, Error> {
        Document::open(blank_bytes(lang)?)
    }
}
