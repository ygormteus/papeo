//! Etapa 1 da spec 35: leitura e gravação sem perdas. Pacotes montados à mão,
//! com dados sintéticos.

use std::collections::HashMap;
use std::io::{Cursor, Read, Write};

use papeo_office::{CellValue, Error, FormulaKind, Input, Workbook};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const NS: &str = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn zip_of(parts: &[(String, String)]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, content) in parts {
        w.start_file(name.as_str(), opts).unwrap();
        w.write_all(content.as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// Pacote com uma ou mais abas, textos compartilhados e, se pedido, cadeia
/// de cálculo e partes extras.
struct Pkg {
    sheets: Vec<(String, String)>,
    shared: Vec<&'static str>,
    calc_chain: bool,
    extra: Vec<(String, String)>,
    sheet1_rels: Option<String>,
}

impl Pkg {
    fn new(sheet1: &str) -> Pkg {
        Pkg {
            sheets: vec![("Dados".into(), sheet1.into())],
            shared: vec![],
            calc_chain: false,
            extra: vec![],
            sheet1_rels: None,
        }
    }

    fn build(&self) -> Vec<u8> {
        let mut overrides = String::new();
        let mut wb_rels = String::new();
        let mut sheets_xml = String::new();
        let mut parts: Vec<(String, String)> = Vec::new();
        for (i, (name, xml)) in self.sheets.iter().enumerate() {
            let n = i + 1;
            overrides.push_str(&format!(r#"<Override PartName="/xl/worksheets/sheet{n}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#));
            wb_rels.push_str(&format!(r#"<Relationship Id="rId{n}" Type="{REL}/worksheet" Target="worksheets/sheet{n}.xml"/>"#));
            sheets_xml.push_str(&format!(
                r#"<sheet name="{name}" sheetId="{n}" r:id="rId{n}"/>"#
            ));
            parts.push((format!("xl/worksheets/sheet{n}.xml"), xml.clone()));
        }
        if !self.shared.is_empty() {
            overrides.push_str(r#"<Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>"#);
            wb_rels.push_str(&format!(
                r#"<Relationship Id="rIdS" Type="{REL}/sharedStrings" Target="sharedStrings.xml"/>"#
            ));
            let si: String = self
                .shared
                .iter()
                .map(|s| format!("<si>{s}</si>"))
                .collect();
            parts.push((
                "xl/sharedStrings.xml".into(),
                format!(
                    r#"<sst {NS} count="{0}" uniqueCount="{0}">{si}</sst>"#,
                    self.shared.len()
                ),
            ));
        }
        if self.calc_chain {
            overrides.push_str(r#"<Override PartName="/xl/calcChain.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml"/>"#);
            wb_rels.push_str(&format!(
                r#"<Relationship Id="rIdC" Type="{REL}/calcChain" Target="calcChain.xml"/>"#
            ));
            parts.push((
                "xl/calcChain.xml".into(),
                format!(r#"<calcChain {NS}><c r="C2" i="1"/></calcChain>"#),
            ));
        }
        if let Some(r) = &self.sheet1_rels {
            parts.push(("xl/worksheets/_rels/sheet1.xml.rels".into(), r.clone()));
        }
        let mut all = vec![
            (
                "[Content_Types].xml".to_string(),
                format!(
                    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>{overrides}</Types>"#
                ),
            ),
            (
                "_rels/.rels".to_string(),
                format!(
                    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
                ),
            ),
            (
                "xl/workbook.xml".to_string(),
                format!(
                    r#"<workbook {NS}><sheets>{sheets_xml}</sheets><calcPr calcId="191029"/></workbook>"#
                ),
            ),
            (
                "xl/_rels/workbook.xml.rels".to_string(),
                format!(
                    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{wb_rels}</Relationships>"#
                ),
            ),
        ];
        all.extend(parts);
        all.extend(self.extra.iter().cloned());
        zip_of(&all)
    }
}

fn sheet(body: &str, after: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet {NS}><dimension ref="A1:C3"/><sheetViews><sheetView workbookViewId="0"/></sheetViews><sheetData>{body}</sheetData>{after}</worksheet>"#
    )
}

/// nome → (conteúdo, bytes comprimidos crus)
fn entries(bytes: &[u8]) -> HashMap<String, (Vec<u8>, Vec<u8>)> {
    let mut z = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut m = HashMap::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut v = Vec::new();
        f.read_to_end(&mut v).unwrap();
        drop(f);
        let mut raw = Vec::new();
        z.by_index_raw(i).unwrap().read_to_end(&mut raw).unwrap();
        m.insert(name, (v, raw));
    }
    m
}

fn text(e: &HashMap<String, (Vec<u8>, Vec<u8>)>, name: &str) -> String {
    String::from_utf8(e[name].0.clone()).unwrap()
}

fn num(wb: &Workbook, s: usize, r: u32, c: u32) -> f64 {
    match wb.cell(s, r, c).map(|v| v.value) {
        Some(CellValue::Number(n)) => n,
        other => panic!("({r},{c}) não é número: {other:?}"),
    }
}

fn txt(wb: &Workbook, s: usize, r: u32, c: u32) -> String {
    match wb.cell(s, r, c).map(|v| v.value) {
        Some(CellValue::Text(t)) => t.to_string(),
        other => panic!("({r},{c}) não é texto: {other:?}"),
    }
}

#[test]
fn reads_every_value_type() {
    let mut p = Pkg::new(&sheet(
        concat!(
            r#"<row r="1" spans="1:6"><c r="A1"><v>1.5</v></c><c r="B1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c>"#,
            r#"<c r="D1" t="inlineStr"><is><t>em linha &amp; &lt;ok&gt;</t></is></c><c r="E1" t="b"><v>1</v></c><c r="F1" t="e"><v>#DIV/0!</v></c></row>"#,
            r#"<row r="2"><c r="A2" s="4"><f>SUM(A1,1)</f><v>2.5</v></c><c r="B2" t="str"><f>"a"&amp;"b"</f><v>ab</v></c><c r="C2" s="2"/></row>"#,
            r#"<row r="3"><c r="A3" t="s"><v>2</v></c><c r="B3" t="inlineStr"><is><r><t>ri</t></r><r><t xml:space="preserve">co </t></r></is></c></row>"#,
        ),
        "",
    ));
    p.shared = vec![
        "<t>simples</t>",
        r#"<r><rPr><b/></rPr><t>ne</t></r><r><t>grito</t></r><rPh sb="0" eb="1"><t>FONÉTICA</t></rPh>"#,
        "<t>linha_x000A_nova &#233;</t>",
    ];
    let wb = Workbook::open(p.build()).unwrap();
    assert_eq!(wb.sheet_count(), 1);
    assert_eq!(wb.sheet_name(0), Some("Dados"));
    assert_eq!(num(&wb, 0, 1, 1), 1.5);
    assert_eq!(txt(&wb, 0, 1, 2), "simples");
    assert_eq!(txt(&wb, 0, 1, 3), "negrito");
    assert_eq!(txt(&wb, 0, 1, 4), "em linha & <ok>");
    assert_eq!(wb.cell(0, 1, 5).unwrap().value, CellValue::Bool(true));
    assert_eq!(wb.cell(0, 1, 6).unwrap().value, CellValue::Error("#DIV/0!"));
    let a2 = wb.cell(0, 2, 1).unwrap();
    assert_eq!(
        (a2.value, a2.formula, a2.style),
        (CellValue::Number(2.5), Some("SUM(A1,1)"), 4)
    );
    assert_eq!(a2.formula_kind, Some(FormulaKind::Normal));
    let b2 = wb.cell(0, 2, 2).unwrap();
    assert_eq!(
        (b2.value, b2.formula),
        (CellValue::Text("ab"), Some("\"a\"&\"b\""))
    );
    let c2 = wb.cell(0, 2, 3).unwrap();
    assert_eq!((c2.value, c2.style), (CellValue::Empty, 2));
    assert_eq!(txt(&wb, 0, 3, 1), "linha\nnova é");
    assert_eq!(txt(&wb, 0, 3, 2), "rico ");
    assert!(wb.cell(0, 4, 1).is_none());
    assert_eq!(wb.cell_count(0), 11);
    let visible = wb.cells_in(0, 1..=2, 2..=3);
    assert_eq!(
        visible.iter().map(|(r, c, _)| (*r, *c)).collect::<Vec<_>>(),
        [(1, 2), (1, 3), (2, 2), (2, 3)]
    );
}

#[test]
fn save_without_edits_returns_the_same_bytes() {
    let bytes = Pkg::new(&sheet(r#"<row r="1"><c r="A1"><v>1</v></c></row>"#, "")).build();
    let mut wb = Workbook::open(bytes.clone()).unwrap();
    assert!(!wb.is_modified());
    assert_eq!(wb.save().unwrap(), bytes);
}

#[test]
fn edits_keep_everything_else_byte_for_byte() {
    let after = concat!(
        r#"<mergeCells count="1"><mergeCell ref="E1:F1"/></mergeCells>"#,
        r#"<conditionalFormatting sqref="B1:B3"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>40</formula></cfRule></conditionalFormatting>"#,
        r#"<dataValidations count="1"><dataValidation type="list" sqref="D1:D3"><formula1>"sim,não"</formula1></dataValidation></dataValidations>"#,
        r#"<drawing r:id="rId1"/><legacyDrawing r:id="rId2"/>"#,
    );
    let body = concat!(
        r#"<row r="1" spans="1:3"><c r="A1" t="s"><v>0</v></c><c r="B1" s="3"><v>7</v></c><c r="C1"><f>B1*2</f><v>14</v></c></row>"#,
        r#"<row r="2" spans="1:3" ht="20" customHeight="1"><c r="A2" t="s"><v>1</v></c><c r="B2" s="3"><v>14</v></c><c r="C2"><f>B2*2</f><v>28</v></c></row>"#,
        r#"<row r="5" spans="1:1"><c r="A5"><v>5</v></c></row>"#,
    );
    let mut p = Pkg::new(&sheet(body, &format!("<autoFilter ref=\"A1:C5\"/>{after}")));
    p.shared = vec!["<t>item 1</t>", "<t>item 2</t>"];
    p.calc_chain = true;
    p.sheet1_rels = Some(format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/drawing" Target="../drawings/drawing1.xml"/><Relationship Id="rId2" Type="{REL}/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/><Relationship Id="rId3" Type="{REL}/comments" Target="../comments1.xml"/></Relationships>"#
    ));
    p.extra = vec![
        (
            "xl/drawings/drawing1.xml".into(),
            "<xdr:wsDr xmlns:xdr=\"x\"><chart r:id=\"rId1\"/></xdr:wsDr>".into(),
        ),
        (
            "xl/drawings/_rels/drawing1.xml.rels".into(),
            "<Relationships/>".into(),
        ),
        (
            "xl/charts/chart1.xml".into(),
            "<c:chartSpace xmlns:c=\"c\"><c:f>Dados!$B$1:$B$2</c:f></c:chartSpace>".into(),
        ),
        (
            "xl/comments1.xml".into(),
            "<comments><commentList><comment ref=\"A1\"/></commentList></comments>".into(),
        ),
        ("xl/drawings/vmlDrawing1.vml".into(), "<xml/>".into()),
        ("xl/media/image1.png".into(), "PNG-sintético".into()),
        ("xl/styles.xml".into(), "<styleSheet/>".into()),
        (
            "docProps/core.xml".into(),
            "<cp:coreProperties xmlns:cp=\"cp\"/>".into(),
        ),
    ];
    p.sheets.push((
        "Resumo".into(),
        sheet(
            r#"<row r="1"><c r="A1"><f>Dados!B1</f><v>7</v></c></row>"#,
            "",
        ),
    ));
    let orig = p.build();

    let mut wb = Workbook::open(orig.clone()).unwrap();
    wb.set(0, 2, 2, Input::Number(999.0)).unwrap(); // B2, tinha formato 3
    wb.set(0, 2, 4, Input::Text("nova & <dentro>".into()))
        .unwrap(); // D2, nova no fim da linha
    wb.set(0, 1, 3, Input::Formula("=B1*3".into())).unwrap(); // C1, troca a fórmula
    wb.set(0, 3, 2, Input::Text("linha nova".into())).unwrap(); // B3, linha que não existia (entre 2 e 5)
    wb.set(0, 9, 7, Input::Number(-0.25)).unwrap(); // G9, depois da última linha
    assert!(wb.is_modified());
    let saved = wb.save().unwrap();
    assert!(!wb.is_modified());

    let a = entries(&orig);
    let b = entries(&saved);
    // Partes: só a aba editada, o workbook (fullCalcOnLoad), as rels e os
    // content types (sem calcChain) mudam; calcChain sai; o resto é igual.
    let mut changed = Vec::new();
    for (name, (va, ra)) in &a {
        match b.get(name) {
            None => assert_eq!(name, "xl/calcChain.xml", "parte perdida: {name}"),
            Some((vb, rb)) if rb != ra => {
                assert_ne!(va, vb, "{name} recomprimida sem mudar");
                changed.push(name.clone());
            }
            Some(_) => {}
        }
    }
    changed.sort();
    assert_eq!(
        changed,
        [
            "[Content_Types].xml",
            "xl/_rels/workbook.xml.rels",
            "xl/workbook.xml",
            "xl/worksheets/sheet1.xml"
        ]
    );
    assert_eq!(b.len(), a.len() - 1);
    assert!(!text(&b, "[Content_Types].xml").contains("calcChain"));
    assert!(!text(&b, "xl/_rels/workbook.xml.rels").contains("calcChain"));
    assert!(text(&b, "xl/workbook.xml").contains(r#"<calcPr calcId="191029" fullCalcOnLoad="1"/>"#));

    // Dentro da aba: o que está fora de sheetData é igual (dimension ampliada).
    let (sa, sb) = (
        text(&a, "xl/worksheets/sheet1.xml"),
        text(&b, "xl/worksheets/sheet1.xml"),
    );
    let tail = |s: &str| s[s.find("</sheetData>").unwrap()..].to_string();
    assert_eq!(tail(&sa), tail(&sb));
    assert_eq!(
        sa[..sa.find("<dimension").unwrap()],
        sb[..sb.find("<dimension").unwrap()]
    );
    assert!(sb.contains(r#"<dimension ref="A1:G9"/>"#));
    let expected_data = concat!(
        // Linhas que recebem edição perdem o `spans` (dica opcional do Excel).
        r#"<sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" s="3"><v>7</v></c><c r="C1"><f>B1*3</f></c></row>"#,
        r#"<row r="2" ht="20" customHeight="1"><c r="A2" t="s"><v>1</v></c><c r="B2" s="3"><v>999</v></c><c r="C2"><f>B2*2</f><v>28</v></c>"#,
        r#"<c r="D2" t="inlineStr"><is><t xml:space="preserve">nova &amp; &lt;dentro&gt;</t></is></c></row>"#,
        r#"<row r="3"><c r="B3" t="inlineStr"><is><t xml:space="preserve">linha nova</t></is></c></row>"#,
        r#"<row r="5" spans="1:1"><c r="A5"><v>5</v></c></row>"#,
        r#"<row r="9"><c r="G9"><v>-0.25</v></c></row></sheetData>"#,
    );
    assert!(sb.contains(expected_data), "sheetData:\n{sb}");

    // Relido: as edições e o resto.
    let mut again = Workbook::open(saved).unwrap();
    assert_eq!(num(&again, 0, 2, 2), 999.0);
    assert_eq!(again.cell(0, 2, 2).unwrap().style, 3);
    assert_eq!(txt(&again, 0, 2, 4), "nova & <dentro>");
    assert_eq!(again.cell(0, 1, 3).unwrap().formula, Some("B1*3"));
    assert_eq!(txt(&again, 0, 3, 2), "linha nova");
    assert_eq!(num(&again, 0, 9, 7), -0.25);
    assert_eq!(txt(&again, 0, 1, 1), "item 1");
    assert_eq!(again.cell(1, 1, 1).unwrap().formula, Some("Dados!B1"));

    // Uma segunda gravação parte da primeira.
    again.set(1, 2, 1, Input::Number(1.0)).unwrap();
    let third = entries(&again.save().unwrap());
    assert_eq!(
        third["xl/worksheets/sheet1.xml"].1,
        b["xl/worksheets/sheet1.xml"].1
    );
    assert!(text(&third, "xl/worksheets/sheet2.xml")
        .contains(r#"<row r="2"><c r="A2"><v>1</v></c></row>"#));
}

#[test]
fn edit_model_reflects_changes_before_saving() {
    let mut wb = Workbook::open(
        Pkg::new(&sheet(
            r#"<row r="1"><c r="A1" s="5"><v>1</v></c><c r="B1"><v>2</v></c></row>"#,
            "",
        ))
        .build(),
    )
    .unwrap();
    wb.set(0, 1, 1, Input::Clear).unwrap();
    wb.set(0, 1, 2, Input::Clear).unwrap();
    wb.set(0, 4, 4, Input::Formula("A1+1".into())).unwrap();
    let a1 = wb.cell(0, 1, 1).unwrap();
    assert_eq!((a1.value, a1.style), (CellValue::Empty, 5));
    assert_eq!(wb.cell(0, 4, 4).unwrap().formula, Some("A1+1"));
    let saved = wb.save().unwrap();
    let s = text(&entries(&saved), "xl/worksheets/sheet1.xml");
    // Com formato fica a célula vazia; sem formato a célula some.
    assert!(s.contains(r#"<row r="1"><c r="A1" s="5"/></row>"#), "{s}");
    assert!(
        s.contains(r#"<row r="4"><c r="D4"><f>A1+1</f></c></row>"#),
        "{s}"
    );
}

#[test]
fn implicit_refs_and_namespace_prefix() {
    let xml = concat!(
        r#"<x:worksheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<x:sheetData><x:row><x:c><x:v>1</x:v></x:c><x:c><x:v>2</x:v></x:c></x:row>"#,
        r#"<x:row><x:c t="inlineStr"><x:is><x:t>b</x:t></x:is></x:c></x:row></x:sheetData></x:worksheet>"#,
    );
    let mut wb = Workbook::open(Pkg::new(xml).build()).unwrap();
    assert_eq!(num(&wb, 0, 1, 1), 1.0);
    assert_eq!(num(&wb, 0, 1, 2), 2.0);
    assert_eq!(txt(&wb, 0, 2, 1), "b");
    wb.set(0, 1, 2, Input::Number(20.0)).unwrap();
    wb.set(0, 1, 3, Input::Number(30.0)).unwrap();
    wb.set(0, 4, 1, Input::Text("x".into())).unwrap();
    let saved = wb.save().unwrap();
    let s = text(&entries(&saved), "xl/worksheets/sheet1.xml");
    assert!(
        !s.contains("<c ") && !s.contains("<row "),
        "elementos sem prefixo: {s}"
    );
    let again = Workbook::open(saved).unwrap();
    assert_eq!(num(&again, 0, 1, 1), 1.0);
    assert_eq!(num(&again, 0, 1, 2), 20.0);
    assert_eq!(num(&again, 0, 1, 3), 30.0);
    assert_eq!(txt(&again, 0, 2, 1), "b");
    assert_eq!(txt(&again, 0, 4, 1), "x");
}

#[test]
fn empty_sheet_data_receives_cells() {
    let xml = format!(r#"<worksheet {NS}><sheetData/></worksheet>"#);
    let mut wb = Workbook::open(Pkg::new(&xml).build()).unwrap();
    wb.set(0, 2, 2, Input::Number(3.0)).unwrap();
    let again = Workbook::open(wb.save().unwrap()).unwrap();
    assert_eq!(num(&again, 0, 2, 2), 3.0);
}

#[test]
fn shared_formula_master_is_protected() {
    let body = concat!(
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><f t="shared" ref="B1:B3" si="0">A1*2</f><v>2</v></c></row>"#,
        r#"<row r="2"><c r="A2"><v>2</v></c><c r="B2"><f t="shared" si="0"/><v>4</v></c></row>"#,
        r#"<row r="3"><c r="A3"><v>3</v></c><c r="B3"><f t="shared" si="0"/><v>6</v></c></row>"#,
    );
    let mut wb = Workbook::open(Pkg::new(&sheet(body, "")).build()).unwrap();
    let b1 = wb.cell(0, 1, 2).unwrap();
    assert_eq!(
        (b1.formula, b1.formula_kind),
        (
            Some("A1*2"),
            Some(FormulaKind::Shared {
                si: 0,
                master: true
            })
        )
    );
    let b2 = wb.cell(0, 2, 2).unwrap();
    assert_eq!(
        (b2.formula, b2.formula_kind, b2.value),
        (
            Some(""),
            Some(FormulaKind::Shared {
                si: 0,
                master: false
            }),
            CellValue::Number(4.0)
        )
    );
    assert_eq!(
        wb.set(0, 1, 2, Input::Number(0.0)),
        Err(Error::SharedFormulaMaster { row: 1, col: 2 })
    );
    assert!(!wb.is_modified());
    wb.set(0, 3, 2, Input::Number(60.0)).unwrap();
    let s = text(&entries(&wb.save().unwrap()), "xl/worksheets/sheet1.xml");
    assert!(s.contains(r#"<c r="B2"><f t="shared" si="0"/><v>4</v></c>"#));
    assert!(s.contains(r#"<c r="B3"><v>60</v></c>"#));
}

#[test]
fn text_with_control_chars_and_lookalike_codes_round_trips() {
    let mut wb = Workbook::open(Pkg::new(&sheet("", "")).build()).unwrap();
    let tricky = "  espaços \t tab\nlinha \u{1} controle _x0041_ \"aspas\" 'apóstrofo' 😀";
    wb.set(0, 1, 1, Input::Text(tricky.into())).unwrap();
    wb.set(0, 1, 2, Input::Formula("=IF(A1<>\"\",\"<&>\",0)".into()))
        .unwrap();
    let again = Workbook::open(wb.save().unwrap()).unwrap();
    assert_eq!(txt(&again, 0, 1, 1), tricky);
    assert_eq!(
        again.cell(0, 1, 2).unwrap().formula,
        Some("IF(A1<>\"\",\"<&>\",0)")
    );
}

#[test]
fn rejects_invalid_input() {
    let mut wb = Workbook::open(Pkg::new(&sheet("", "")).build()).unwrap();
    assert_eq!(wb.set(0, 0, 1, Input::Number(1.0)), Err(Error::OutOfRange));
    assert_eq!(
        wb.set(0, 1, 16_385, Input::Number(1.0)),
        Err(Error::OutOfRange)
    );
    assert_eq!(
        wb.set(0, 1_048_577, 1, Input::Number(1.0)),
        Err(Error::OutOfRange)
    );
    assert_eq!(
        wb.set(0, 1, 1, Input::Number(f64::NAN)),
        Err(Error::OutOfRange)
    );
    assert_eq!(wb.set(3, 1, 1, Input::Number(1.0)), Err(Error::NoSheet));
    assert!(!wb.is_modified());
}

#[test]
fn rejects_bad_files() {
    assert_eq!(
        Workbook::open(b"isto nao e zip".to_vec()).err(),
        Some(Error::NotXlsx)
    );
    let mut ole = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    ole.extend_from_slice(&[0; 512]);
    assert_eq!(Workbook::open(ole).err(), Some(Error::Encrypted));
    let ok = Pkg::new(&sheet(r#"<row r="1"><c r="A1"><v>1</v></c></row>"#, "")).build();
    assert_eq!(
        Workbook::open_with_limit(ok.clone(), 100).err(),
        Some(Error::TooLarge)
    );
    assert!(Workbook::open_with_limit(ok, 1 << 20).is_ok());
    let broken = Pkg::new(
        "<worksheet><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></row></sheetData></worksheet>",
    )
    .build();
    assert!(matches!(
        Workbook::open(broken).err(),
        Some(Error::Corrupt(_))
    ));
    let wrong_row = Pkg::new(&sheet(r#"<row r="2"><c r="A1"><v>1</v></c></row>"#, "")).build();
    assert!(matches!(
        Workbook::open(wrong_row).err(),
        Some(Error::Corrupt(_))
    ));
    let no_rels = zip_of(&[("xl/workbook.xml".into(), "<workbook/>".into())]);
    assert!(matches!(
        Workbook::open(no_rels).err(),
        Some(Error::Corrupt(_))
    ));
}

#[test]
fn memory_per_cell_stays_under_40_bytes() {
    // 5 mil linhas × 10 colunas: 8 números e 2 fórmulas por linha.
    let mut body = String::new();
    for r in 1..=5_000u32 {
        body.push_str(&format!("<row r=\"{r}\">"));
        for c in 0..8u32 {
            let col = papeo_office::col_name(c + 1);
            body.push_str(&format!(
                "<c r=\"{col}{r}\"><v>{}</v></c>",
                f64::from(r) * 1.5 + f64::from(c)
            ));
        }
        body.push_str(&format!("<c r=\"I{r}\"><f>A{r}*B{r}</f><v>1</v></c><c r=\"J{r}\"><f>SUM(A{r}:H{r})</f><v>2</v></c></row>"));
    }
    let wb = Workbook::open(Pkg::new(&sheet(&body, "")).build()).unwrap();
    assert_eq!(wb.cell_count(0), 50_000);
    let per_cell = wb.heap_bytes() as f64 / 50_000.0;
    assert!(per_cell <= 40.0, "{per_cell:.1} bytes por célula");
}

// ---- Casos apontados na revisão da etapa 1 ----

#[test]
fn unsorted_or_truncated_sheets_refuse_to_save_instead_of_losing_edits() {
    // Linhas fora de ordem: o modelo ordena, mas o recorte não pode.
    let unsorted = sheet(
        r#"<row r="5"><c r="A5"><v>5</v></c></row><row r="3"><c r="A3"><v>3</v></c></row>"#,
        "",
    );
    let mut wb = Workbook::open(Pkg::new(&unsorted).build()).unwrap();
    assert_eq!(num(&wb, 0, 3, 1), 3.0);
    wb.set(0, 3, 2, Input::Number(1.0)).unwrap();
    assert!(matches!(wb.save(), Err(Error::Corrupt(_))));
    assert!(wb.is_modified(), "a edição continua pendente");
    // Célula repetida na mesma linha.
    let dup = sheet(
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="A1"><v>2</v></c></row>"#,
        "",
    );
    let mut wb = Workbook::open(Pkg::new(&dup).build()).unwrap();
    wb.set(0, 1, 2, Input::Number(1.0)).unwrap();
    assert!(matches!(wb.save(), Err(Error::Corrupt(_))));
    // Aba truncada (sem </sheetData>): a edição não teria onde entrar.
    let truncated =
        format!(r#"<worksheet {NS}><sheetData><row r="1"><c r="A1"><v>1</v></c></row>"#);
    let mut wb = Workbook::open(Pkg::new(&truncated).build()).unwrap();
    wb.set(0, 9, 1, Input::Number(1.0)).unwrap();
    assert!(matches!(wb.save(), Err(Error::Corrupt(_))));
}

#[test]
fn clearing_without_style_leaves_no_phantom_cell() {
    let mut wb =
        Workbook::open(Pkg::new(&sheet(r#"<row r="1"><c r="A1"><v>1</v></c></row>"#, "")).build())
            .unwrap();
    wb.set(0, 1, 1, Input::Clear).unwrap();
    wb.set(0, 50, 50, Input::Clear).unwrap(); // célula que nem existia
    assert!(wb.cell(0, 1, 1).is_none());
    assert!(wb.cell(0, 50, 50).is_none());
    assert_eq!(wb.cell_count(0), 0);
    let saved = wb.save().unwrap();
    let s = text(&entries(&saved), "xl/worksheets/sheet1.xml");
    assert!(
        s.contains(r#"<dimension ref="A1:C3"/>"#),
        "dimension não deve crescer: {s}"
    );
    let again = Workbook::open(saved).unwrap();
    assert_eq!(again.cell_count(0), 0);
}

#[test]
fn empty_form_cell_and_empty_row_can_be_edited() {
    let body = r#"<row r="1"><c r="A1" s="2"/><c r="B1"><v>1</v></c></row><row r="2" ht="30" customHeight="1"/>"#;
    let mut wb = Workbook::open(Pkg::new(&sheet(body, "")).build()).unwrap();
    wb.set(0, 1, 1, Input::Number(7.0)).unwrap();
    wb.set(0, 2, 3, Input::Text("x".into())).unwrap();
    let saved = wb.save().unwrap();
    let s = text(&entries(&saved), "xl/worksheets/sheet1.xml");
    assert!(
        s.contains(r#"<row r="1"><c r="A1" s="2"><v>7</v></c><c r="B1"><v>1</v></c></row>"#),
        "{s}"
    );
    assert!(
        s.contains(r#"<row r="2" ht="30" customHeight="1"><c r="C2" t="inlineStr">"#),
        "{s}"
    );
    let again = Workbook::open(saved).unwrap();
    assert_eq!(
        (num(&again, 0, 1, 1), again.cell(0, 1, 1).unwrap().style),
        (7.0, 2)
    );
    assert_eq!(txt(&again, 0, 2, 3), "x");
}

#[test]
fn carriage_return_survives_save() {
    let mut wb = Workbook::open(Pkg::new(&sheet("", "")).build()).unwrap();
    wb.set(0, 1, 1, Input::Text("a\r\nb".into())).unwrap();
    let again = Workbook::open(wb.save().unwrap()).unwrap();
    assert_eq!(txt(&again, 0, 1, 1), "a\r\nb");
}

#[test]
fn content_limits_follow_excel() {
    let mut wb = Workbook::open(Pkg::new(&sheet("", "")).build()).unwrap();
    assert_eq!(
        wb.set(0, 1, 1, Input::Text("x".repeat(32_768))),
        Err(Error::TooLong)
    );
    assert!(wb.set(0, 1, 1, Input::Text("x".repeat(32_767))).is_ok());
    assert_eq!(
        wb.set(0, 1, 2, Input::Formula("=".into())),
        Err(Error::EmptyFormula)
    );
    assert_eq!(
        wb.set(0, 1, 2, Input::Formula(format!("={}", "1+".repeat(4_097)))),
        Err(Error::TooLong)
    );
    wb.set(0, 1, 3, Input::Number(1e300)).unwrap();
    let s = text(&entries(&wb.save().unwrap()), "xl/worksheets/sheet1.xml");
    assert!(s.contains("<v>1E+300</v>"));
}

#[test]
fn two_sheets_on_the_same_part_are_rejected() {
    let mut p = Pkg::new(&sheet("", ""));
    p.sheets.push(("Outra".into(), sheet("", "")));
    let bytes = p.build();
    // Reescreve a relação da segunda aba para a parte da primeira.
    let parts: Vec<(String, String)> = entries(&bytes)
        .into_iter()
        .map(|(k, (v, _))| {
            let s = String::from_utf8(v).unwrap();
            let s = if k == "xl/_rels/workbook.xml.rels" {
                s.replace("worksheets/sheet2.xml", "worksheets/sheet1.xml")
            } else {
                s
            };
            (k, s)
        })
        .collect();
    assert!(matches!(
        Workbook::open(zip_of(&parts)).err(),
        Some(Error::Corrupt(_))
    ));
}

/// Troca o tamanho descompactado declarado de uma entrada (cabeçalho local e
/// diretório central) para simular um zip que mente.
fn lie_about_size(zip: &mut [u8], name: &str, size: u32) {
    let n = name.as_bytes();
    let mut i = 0;
    while i + 4 <= zip.len() {
        let sig: [u8; 4] = zip[i..i + 4].try_into().unwrap();
        if sig == *b"PK\x03\x04" && zip.get(i + 30..i + 30 + n.len()) == Some(n) {
            zip[i + 22..i + 26].copy_from_slice(&size.to_le_bytes());
        }
        if sig == *b"PK\x01\x02" && zip.get(i + 46..i + 46 + n.len()) == Some(n) {
            zip[i + 24..i + 28].copy_from_slice(&size.to_le_bytes());
        }
        i += 1;
    }
}

#[test]
fn lying_zip_header_does_not_pass_the_real_limit() {
    let mut body = String::new();
    for r in 1..=3_000u32 {
        body.push_str(&format!(
            "<row r=\"{r}\"><c r=\"A{r}\"><v>{r}</v></c></row>"
        ));
    }
    let mut bytes = Pkg::new(&sheet(&body, "")).build();
    lie_about_size(&mut bytes, "xl/worksheets/sheet1.xml", 10);
    // Declarado cabe no limite; o real (cerca de 120 KB) não.
    match Workbook::open_with_limit(bytes, 20_000) {
        Err(Error::TooLarge) | Err(Error::Corrupt(_)) => {}
        other => panic!("aceitou zip mentiroso: {:?}", other.map(|_| ())),
    }
}

#[test]
fn memory_with_only_formulas_stays_bounded() {
    // Pior caso realista: toda célula é fórmula. Documenta o custo (R19 é
    // medida no uso típico; aqui o teto é 64 B por célula).
    let mut body = String::new();
    for r in 1..=5_000u32 {
        body.push_str(&format!("<row r=\"{r}\">"));
        for c in 1..=10u32 {
            let col = papeo_office::col_name(c);
            body.push_str(&format!("<c r=\"{col}{r}\"><f>A{r}+{c}</f><v>{c}</v></c>"));
        }
        body.push_str("</row>");
    }
    let wb = Workbook::open(Pkg::new(&sheet(&body, "")).build()).unwrap();
    let per_cell = wb.heap_bytes() as f64 / 50_000.0;
    assert!(per_cell <= 64.0, "{per_cell:.1} bytes por célula");
}
