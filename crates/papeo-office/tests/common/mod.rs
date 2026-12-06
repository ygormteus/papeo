//! Pacotes `.docx` montados à mão para os testes (dados sintéticos).
#![allow(dead_code)]

use std::io::{Cursor, Write};

use papeo_office::docx::Document;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub const NS: &str = concat!(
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
pub const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub const MAIN_CT: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";

pub fn zip_of(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, content) in parts {
        w.start_file(name.as_str(), opts).unwrap();
        w.write_all(content).unwrap();
    }
    w.finish().unwrap().into_inner()
}

#[derive(Default)]
pub struct Pkg {
    pub body: String,
    pub styles: Option<String>,
    pub numbering: Option<String>,
    pub settings: Option<String>,
    pub theme: Option<String>,
    pub footnotes: Option<String>,
    pub comments: Option<String>,
    /// (id, tipo, alvo, externo)
    pub rels: Vec<(&'static str, &'static str, &'static str, bool)>,
    pub parts: Vec<(String, Vec<u8>)>,
    pub main_ct: Option<&'static str>,
}

impl Pkg {
    pub fn new(body: &str) -> Pkg {
        Pkg {
            body: body.into(),
            ..Pkg::default()
        }
    }

    pub fn document(&self) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {NS}><w:body>{}</w:body></w:document>"#,
            self.body
        )
    }

    pub fn build(&self) -> Vec<u8> {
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

    pub fn open(&self) -> Document {
        Document::open(self.build()).unwrap()
    }
}
