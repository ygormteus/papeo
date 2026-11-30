//! Etapa 1 da spec 35: leitura e gravação sem perdas. Pacotes montados à mão,
//! com dados sintéticos.

use std::collections::HashMap;
use std::io::{Cursor, Read, Write};

use papeo_office::{CellValue, Error, FormatChange, FormulaKind, HAlign, Input, Workbook};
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
    /// Conteúdo de `<definedNames>`.
    names: String,
    /// `xl/styles.xml` com relação.
    styles: Option<String>,
}

impl Pkg {
    fn new(sheet1: &str) -> Pkg {
        Pkg {
            sheets: vec![("Dados".into(), sheet1.into())],
            shared: vec![],
            calc_chain: false,
            extra: vec![],
            sheet1_rels: None,
            names: String::new(),
            styles: None,
        }
    }

    fn build(&self) -> Vec<u8> {
        let names = if self.names.is_empty() {
            String::new()
        } else {
            format!("<definedNames>{}</definedNames>", self.names)
        };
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
        if let Some(st) = &self.styles {
            overrides.push_str(r#"<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>"#);
            wb_rels.push_str(&format!(
                r#"<Relationship Id="rIdT" Type="{REL}/styles" Target="styles.xml"/>"#
            ));
            parts.push(("xl/styles.xml".into(), st.clone()));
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
                    r#"<workbook {NS}><sheets>{sheets_xml}</sheets>{names}<calcPr calcId="191029"/></workbook>"#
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
        // C1 (editada) sai com o valor calculado; C2 depende de B2 e tem só o
        // valor guardado trocado.
        r#"<sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" s="3"><v>7</v></c><c r="C1"><f>B1*3</f><v>21</v></c></row>"#,
        r#"<row r="2" ht="20" customHeight="1"><c r="A2" t="s"><v>1</v></c><c r="B2" s="3"><v>999</v></c><c r="C2"><f>B2*2</f><v>1998</v></c>"#,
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
        s.contains(r#"<row r="4"><c r="D4"><f>A1+1</f><v>1</v></c></row>"#),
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
fn shared_formula_master_can_be_edited() {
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
    // Filha editada: só ela muda.
    wb.set(0, 3, 2, Input::Number(60.0)).unwrap();
    let s = text(&entries(&wb.save().unwrap()), "xl/worksheets/sheet1.xml");
    assert!(s.contains(r#"<c r="B2"><f t="shared" si="0"/><v>4</v></c>"#));
    assert!(s.contains(r#"<c r="B3"><v>60</v></c>"#));
    // Mestre editada: as outras viram fórmulas comuns com o próprio texto.
    wb.set(0, 1, 2, Input::Number(0.0)).unwrap();
    wb.set(0, 2, 1, Input::Number(5.0)).unwrap();
    assert_eq!(num(&wb, 0, 2, 2), 10.0);
    assert_eq!(wb.cell(0, 2, 2).unwrap().formula, Some("A2*2"));
    let s = text(&entries(&wb.save().unwrap()), "xl/worksheets/sheet1.xml");
    assert!(s.contains(r#"<c r="B1"><v>0</v></c>"#), "{s}");
    assert!(s.contains(r#"<c r="B2"><f>A2*2</f><v>10</v></c>"#), "{s}");
    assert!(!s.contains("shared"), "{s}");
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

// ---- Etapa 2: recálculo (R3, R14, R17) ----

fn cv(wb: &Workbook, s: usize, r: u32, c: u32) -> CellValue<'_> {
    wb.cell(s, r, c).map_or(CellValue::Empty, |v| v.value)
}

#[test]
fn edits_recalculate_dependents_and_save_their_values() {
    let body = concat!(
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>A1*2</f><v>2</v></c>"#,
        r#"<c r="C1"><f>B1+1</f><v>3</v></c><c r="D1"><f>99</f><v>99</v></c></row>"#,
    );
    let mut wb = Workbook::open(Pkg::new(&sheet(body, "")).build()).unwrap();
    wb.set(0, 1, 1, Input::Number(5.0)).unwrap();
    assert_eq!(num(&wb, 0, 1, 2), 10.0);
    assert_eq!(num(&wb, 0, 1, 3), 11.0);
    let saved = wb.save().unwrap();
    let s = text(&entries(&saved), "xl/worksheets/sheet1.xml");
    assert!(
        s.contains(r#"<c r="B1"><f>A1*2</f><v>10</v></c><c r="C1"><f>B1+1</f><v>11</v></c>"#),
        "{s}"
    );
    // Fórmula que não depende da edição sai igual.
    assert!(s.contains(r#"<c r="D1"><f>99</f><v>99</v></c>"#), "{s}");
}

#[test]
fn shared_formula_children_recalculate_and_keep_their_xml() {
    let body = concat!(
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><f t="shared" ref="B1:B3" si="0">A1*2</f><v>2</v></c></row>"#,
        r#"<row r="2"><c r="A2"><v>2</v></c><c r="B2"><f t="shared" si="0"/><v>4</v></c></row>"#,
        r#"<row r="3"><c r="A3"><v>3</v></c><c r="B3"><f t="shared" si="0"/><v>6</v></c></row>"#,
    );
    let mut wb = Workbook::open(Pkg::new(&sheet(body, "")).build()).unwrap();
    wb.set(0, 2, 1, Input::Number(10.0)).unwrap();
    assert_eq!(num(&wb, 0, 2, 2), 20.0);
    assert_eq!(num(&wb, 0, 3, 2), 6.0);
    let s = text(&entries(&wb.save().unwrap()), "xl/worksheets/sheet1.xml");
    assert!(
        s.contains(r#"<c r="B2"><f t="shared" si="0"/><v>20</v></c>"#),
        "{s}"
    );
    assert!(s.contains(r#"<c r="B3"><f t="shared" si="0"/><v>6</v></c>"#));
}

#[test]
fn unknown_function_keeps_the_stored_value() {
    let body = concat!(
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>_xlfn.FUTUREFN(A1)</f><v>7</v></c>"#,
        r#"<c r="C1"><f>B1+1</f><v>8</v></c></row>"#,
    );
    let mut wb = Workbook::open(Pkg::new(&sheet(body, "")).build()).unwrap();
    wb.set(0, 1, 1, Input::Number(2.0)).unwrap();
    let b1 = wb.cell(0, 1, 2).unwrap();
    assert_eq!((b1.value, b1.uncalculated), (CellValue::Number(7.0), true));
    // A dependente leria um valor possivelmente velho: também fica não
    // calculada, com o valor guardado (R14).
    let c1 = wb.cell(0, 1, 3).unwrap();
    assert_eq!((c1.value, c1.uncalculated), (CellValue::Number(8.0), true));
    let s = text(&entries(&wb.save().unwrap()), "xl/worksheets/sheet1.xml");
    assert!(s.contains(r#"<c r="B1"><f>_xlfn.FUTUREFN(A1)</f><v>7</v></c>"#));
}

#[test]
fn formulas_are_validated_normalized_and_typed() {
    let mut wb = Workbook::open(Pkg::new(&sheet("", "")).build()).unwrap();
    assert!(matches!(
        wb.set(0, 1, 1, Input::Formula("=SUM(1".into())),
        Err(Error::BadFormula { .. })
    ));
    wb.set(0, 1, 1, Input::Formula("=sum( 1 , 2 )".into()))
        .unwrap();
    assert_eq!(wb.cell(0, 1, 1).unwrap().formula, Some("SUM(1,2)"));
    wb.set(0, 1, 2, Input::Formula(r#"="a"&"b""#.into()))
        .unwrap();
    wb.set(0, 1, 3, Input::Formula("=1/0".into())).unwrap();
    wb.set(0, 1, 4, Input::Formula("=1>0".into())).unwrap();
    wb.set(0, 1, 5, Input::Formula("=Z99".into())).unwrap();
    assert_eq!(cv(&wb, 0, 1, 2), CellValue::Text("ab"));
    assert_eq!(cv(&wb, 0, 1, 3), CellValue::Error("#DIV/0!"));
    assert_eq!(cv(&wb, 0, 1, 4), CellValue::Bool(true));
    assert_eq!(cv(&wb, 0, 1, 5), CellValue::Number(0.0));
    let s = text(&entries(&wb.save().unwrap()), "xl/worksheets/sheet1.xml");
    for part in [
        r#"<c r="A1"><f>SUM(1,2)</f><v>3</v></c>"#,
        r#"<c r="B1" t="str"><f>&quot;a&quot;&amp;&quot;b&quot;</f><v>ab</v></c>"#,
        r#"<c r="C1" t="e"><f>1/0</f><v>#DIV/0!</v></c>"#,
        r#"<c r="D1" t="b"><f>1&gt;0</f><v>1</v></c>"#,
    ] {
        assert!(s.contains(part), "{part}\n{s}");
    }
}

#[test]
fn circular_references_show_zero() {
    let mut wb = Workbook::open(Pkg::new(&sheet("", "")).build()).unwrap();
    wb.set(0, 1, 1, Input::Formula("B1+1".into())).unwrap();
    wb.set(0, 1, 2, Input::Formula("A1+1".into())).unwrap();
    let a1 = wb.cell(0, 1, 1).unwrap();
    assert_eq!((a1.value, a1.circular), (CellValue::Number(0.0), true));
    // Quebrar o ciclo volta a calcular.
    wb.set(0, 1, 2, Input::Number(4.0)).unwrap();
    let a1 = wb.cell(0, 1, 1).unwrap();
    assert_eq!((a1.value, a1.circular), (CellValue::Number(5.0), false));
}

#[test]
fn names_other_sheets_and_whole_columns() {
    let mut p = Pkg::new(&sheet(r#"<row r="1"><c r="A1"><v>0.1</v></c></row>"#, ""));
    p.sheets.push((
        "Vendas Mês".into(),
        sheet(
            r#"<row r="1"><c r="A1"><v>100</v></c></row><row r="2"><c r="A2"><v>50</v></c></row>"#,
            "",
        ),
    ));
    p.names = r#"<definedName name="Taxa">Dados!$A$1</definedName><definedName name="Total" localSheetId="1">SUM('Vendas Mês'!$A:$A)</definedName>"#.into();
    let mut wb = Workbook::open(p.build()).unwrap();
    wb.set(0, 2, 1, Input::Formula("SUM('Vendas Mês'!A:A)*Taxa".into()))
        .unwrap();
    assert!((num(&wb, 0, 2, 1) - 15.0).abs() < 1e-9);
    // Nome local da outra aba não vale aqui.
    wb.set(0, 3, 1, Input::Formula("Total".into())).unwrap();
    assert!(wb.cell(0, 3, 1).unwrap().uncalculated);
    wb.set(1, 5, 2, Input::Formula("Total".into())).unwrap();
    assert_eq!(num(&wb, 1, 5, 2), 150.0);
    // Mudar a coluna inteira recalcula.
    wb.set(1, 900, 1, Input::Number(850.0)).unwrap();
    assert!((num(&wb, 0, 2, 1) - 100.0).abs() < 1e-9);
    wb.set(0, 1, 1, Input::Number(1.0)).unwrap();
    assert!((num(&wb, 0, 2, 1) - 1000.0).abs() < 1e-9);
}

#[test]
fn recalc_fills_formulas_without_stored_values() {
    let body = r#"<row r="1"><c r="A1"><v>3</v></c><c r="B1"><f>A1^2</f></c></row>"#;
    let mut wb = Workbook::open(Pkg::new(&sheet(body, "")).build()).unwrap();
    assert_eq!(cv(&wb, 0, 1, 2), CellValue::Empty);
    wb.prepare_calc();
    assert_eq!(num(&wb, 0, 1, 2), 9.0);
}

#[test]
fn indirect_and_offset_run_after_their_targets() {
    let body = concat!(
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>A1*2</f><v>2</v></c>"#,
        r#"<c r="C1"><f>INDIRECT("B1")</f><v>2</v></c><c r="D1"><f>OFFSET(A1,1,0)</f><v>2</v></c></row>"#,
        r#"<row r="2"><c r="A2"><f>A1+1</f><v>2</v></c></row>"#,
    );
    let mut wb = Workbook::open(Pkg::new(&sheet(body, "")).build()).unwrap();
    wb.set(0, 1, 1, Input::Number(5.0)).unwrap();
    assert_eq!(num(&wb, 0, 1, 3), 10.0);
    assert_eq!(num(&wb, 0, 1, 4), 6.0);
}

#[test]
fn only_cycle_members_show_zero() {
    let mut wb = Workbook::open(Pkg::new(&sheet("", "")).build()).unwrap();
    wb.set(0, 1, 3, Input::Formula("A1+100".into())).unwrap();
    wb.set(0, 1, 1, Input::Formula("B1+1".into())).unwrap();
    wb.set(0, 1, 2, Input::Formula("A1+1".into())).unwrap();
    assert!(wb.cell(0, 1, 1).unwrap().circular);
    let c1 = wb.cell(0, 1, 3).unwrap();
    assert_eq!((c1.value, c1.circular), (CellValue::Number(100.0), false));
}

#[test]
fn hostile_formulas_do_not_crash() {
    let long = vec!["1"; 200_000].join("+");
    let body = format!(
        r#"<row r="1"><c r="A1"><f>{long}</f><v>7</v></c><c r="B1"><f>SUM(ROW(C1:C1048576)*COLUMN(C5:XFD5))</f></c></row>"#
    );
    let mut wb = Workbook::open(Pkg::new(&sheet(&body, "")).build()).unwrap();
    wb.set(0, 2, 1, Input::Number(1.0)).unwrap();
    let a1 = wb.cell(0, 1, 1).unwrap();
    assert_eq!((a1.value, a1.uncalculated), (CellValue::Number(7.0), true));
    let b1 = wb.cell(0, 1, 2).unwrap();
    assert!(b1.uncalculated, "{b1:?}");
    let typed = format!("={}", vec!["A1"; 2_000].join("+"));
    assert!(matches!(
        wb.set(0, 3, 1, Input::Formula(typed)),
        Err(Error::BadFormula { .. }) | Err(Error::TooLong)
    ));
}

#[test]
fn revalue_respects_child_order_and_value_metadata() {
    let body = concat!(
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>A1*2</f><v>2</v><extLst/></c>"#,
        r#"<c r="C1" vm="1"><f>A1*3</f><v>3</v></c></row>"#,
    );
    let mut wb = Workbook::open(Pkg::new(&sheet(body, "")).build()).unwrap();
    wb.set(0, 1, 1, Input::Number(5.0)).unwrap();
    let s = text(&entries(&wb.save().unwrap()), "xl/worksheets/sheet1.xml");
    assert!(
        s.contains(r#"<c r="B1"><f>A1*2</f><v>10</v><extLst/></c>"#),
        "{s}"
    );
    // Com metadados de valor, a célula sai como estava.
    assert!(
        s.contains(r#"<c r="C1" vm="1"><f>A1*3</f><v>3</v></c>"#),
        "{s}"
    );
}

#[test]
fn dynamic_cells_wait_for_each_other() {
    let body = concat!(
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>A1*2</f><v>2</v></c>"#,
        r#"<c r="D1"><f>INDIRECT("X1")</f><v>3</v></c><c r="X1"><f>D2+1</f><v>3</v></c></row>"#,
        r#"<row r="2"><c r="D2"><f>INDIRECT("B1")</f><v>2</v></c></row>"#,
    );
    for _ in 0..8 {
        let mut wb = Workbook::open(Pkg::new(&sheet(body, "")).build()).unwrap();
        wb.set(0, 1, 1, Input::Number(5.0)).unwrap();
        assert_eq!(num(&wb, 0, 2, 4), 10.0);
        assert_eq!(num(&wb, 0, 1, 24), 11.0);
        assert_eq!(num(&wb, 0, 1, 4), 11.0);
    }
}

#[test]
fn chained_names_do_not_overflow_the_stack() {
    let mut p = Pkg::new(&sheet("", ""));
    let ones = ["1"; 200].join("+");
    p.names = (1..=32)
        .map(|i| {
            let next = if i < 32 {
                format!("Cadeia_{}", i + 1)
            } else {
                "1".into()
            };
            // O nome seguinte no fundo da árvore (à esquerda da cadeia).
            format!(r#"<definedName name="Cadeia_{i}">{next}+{ones}</definedName>"#)
        })
        .collect();
    let mut wb = Workbook::open(p.build()).unwrap();
    wb.set(0, 1, 1, Input::Formula("Cadeia_1".into())).unwrap();
    let a1 = wb.cell(0, 1, 1).unwrap();
    assert!(a1.uncalculated, "{a1:?}");
    // Um nome só calcula.
    wb.set(0, 2, 1, Input::Formula("Cadeia_32".into())).unwrap();
    assert_eq!(num(&wb, 0, 2, 1), 201.0);
}

const STYLES: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
    r#"<fonts count="2"><font><sz val="11"/><color theme="1"/><name val="Calibri"/></font>"#,
    r#"<font><b/><sz val="11"/><color theme="1"/><name val="Calibri"/></font></fonts>"#,
    r#"<fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>"#,
    r#"<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>"#,
    r#"<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>"#,
    r#"<cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>"#,
    r#"<xf numFmtId="4" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1" applyNumberFormat="1"/></cellXfs>"#,
    r#"<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>"#,
    r#"<dxfs count="0"/><tableStyles count="0"/></styleSheet>"#
);

fn styled_book() -> Vec<u8> {
    let mut p = Pkg::new(&sheet(
        r#"<row r="1"><c r="A1" s="1"><v>1234.5</v></c><c r="B1"><f>A1*2</f><v>2469</v></c></row><row r="3"><c r="A3"><v>7</v></c></row>"#,
        "",
    ));
    p.styles = Some(STYLES.into());
    p.build()
}

#[test]
fn format_changes_append_styles_and_keep_the_rest() {
    let bytes = styled_book();
    let mut wb = Workbook::open(bytes.clone()).unwrap();
    let a1 = wb.style(wb.cell(0, 1, 1).unwrap().style);
    assert!(a1.bold && !a1.italic);
    assert_eq!(a1.num_fmt.as_deref(), Some("#,##0.00"));
    let italic = FormatChange {
        italic: Some(true),
        ..Default::default()
    };
    wb.set_format(0, 1..=2, 1..=3, &italic).unwrap();
    let st = wb.style(wb.cell(0, 1, 1).unwrap().style);
    assert!(st.bold && st.italic, "mantém o negrito");
    assert_eq!(num(&wb, 0, 1, 1), 1234.5, "conteúdo intacto");
    assert!(
        wb.style(wb.cell(0, 2, 3).unwrap().style).italic,
        "célula vazia formatada"
    );
    assert!(
        !wb.style(wb.cell(0, 3, 1).unwrap().style).italic,
        "fora do retângulo"
    );
    // Fórmula do arquivo formatada e recalculada: muda `s` e `<v>`.
    wb.set(0, 1, 1, Input::Number(10.0)).unwrap();
    assert!(
        wb.style(wb.cell(0, 1, 1).unwrap().style).italic,
        "edição mantém o formato"
    );
    let right = FormatChange {
        horizontal: Some(Some(HAlign::Right)),
        fill: Some(Some(0xFFFF00)),
        num_fmt: Some("0.000".into()),
        ..Default::default()
    };
    wb.set_format(0, 3..=3, 1..=1, &right).unwrap();
    let out = wb.save().unwrap();

    let (b, a) = (entries(&bytes), entries(&out));
    for part in [
        "_rels/.rels",
        "xl/_rels/workbook.xml.rels",
        "[Content_Types].xml",
    ] {
        assert_eq!(b[part].1, a[part].1, "{part} copiado cru");
    }
    let styles = text(&a, "xl/styles.xml");
    let original_tail = &STYLES[STYLES.find("<cellStyles").unwrap()..];
    assert!(styles.ends_with(original_tail), "{styles}");
    assert!(styles.contains(
        r#"<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>"#
    ));
    assert!(
        styles.contains(
            r#"<numFmts count="1"><numFmt numFmtId="164" formatCode="0.000"/></numFmts><fonts"#
        ),
        "{styles}"
    );
    assert!(styles.contains(r#"<xf numFmtId="4" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1" applyNumberFormat="1"/>"#));
    let sheet1 = text(&a, "xl/worksheets/sheet1.xml");
    assert!(sheet1.contains(r#"<v>10</v>"#), "{sheet1}");
    assert!(sheet1.contains(r#"<f>A1*2</f><v>20</v>"#), "{sheet1}");
    assert!(sheet1.contains(r#"<c r="C2" s=""#), "{sheet1}");

    let again = Workbook::open(out).unwrap();
    let st = again.style(again.cell(0, 1, 2).unwrap().style);
    assert!(st.italic && !st.bold);
    assert_eq!(num(&again, 0, 1, 2), 20.0);
    let a3 = again.style(again.cell(0, 3, 1).unwrap().style);
    assert_eq!(
        (a3.horizontal, a3.fill, a3.num_fmt.as_deref()),
        (Some(HAlign::Right), Some(0xFFFF00), Some("0.000"))
    );
    assert_eq!(num(&again, 0, 3, 1), 7.0);
}

#[test]
fn format_limits_and_files_without_styles() {
    let mut wb = Workbook::open(styled_book()).unwrap();
    let bold = FormatChange {
        bold: Some(true),
        ..Default::default()
    };
    assert!(matches!(
        wb.set_format(0, 1..=1_048_576, 1..=1, &bold),
        Err(Error::TooLarge)
    ));
    assert!(matches!(
        wb.set_format(0, 0..=1, 1..=1, &bold),
        Err(Error::OutOfRange)
    ));
    assert!(matches!(
        wb.set_format(9, 1..=1, 1..=1, &bold),
        Err(Error::NoSheet)
    ));
    // Mudança que não muda nada não suja a pasta.
    wb.set_format(0, 1..=1, 1..=1, &bold).unwrap();
    assert!(!wb.is_modified());
    // Sem `styles.xml` não há onde acrescentar: erro, nada muda.
    let mut plain =
        Workbook::open(Pkg::new(&sheet(r#"<row r="1"><c r="A1"><v>1</v></c></row>"#, "")).build())
            .unwrap();
    assert!(plain.set_format(0, 1..=1, 1..=1, &bold).is_err());
    assert!(!plain.is_modified());
    assert!(!plain.style(0).bold);
}

#[test]
fn unreadable_styles_still_open_and_save_untouched() {
    let mut p = Pkg::new(&sheet(
        r#"<row r="1"><c r="A1" s="1"><v>1</v></c></row>"#,
        "",
    ));
    p.styles = Some("<styleSheet><fonts></fills></styleSheet>".into());
    let bytes = p.build();
    let mut wb = Workbook::open(bytes.clone()).unwrap();
    assert!(!wb.style(1).bold);
    let bold = FormatChange {
        bold: Some(true),
        ..Default::default()
    };
    assert!(wb.set_format(0, 1..=1, 1..=1, &bold).is_err());
    wb.set(0, 1, 1, Input::Number(2.0)).unwrap();
    let out = wb.save().unwrap();
    assert_eq!(
        entries(&bytes)["xl/styles.xml"].1,
        entries(&out)["xl/styles.xml"].1
    );
}

#[test]
fn second_save_keeps_style_counts_right() {
    let mut wb = Workbook::open(styled_book()).unwrap();
    for (i, code) in ["0.000", "0.0000"].iter().enumerate() {
        let change = FormatChange {
            num_fmt: Some((*code).into()),
            ..Default::default()
        };
        wb.set_format(0, 3..=3, 1..=1, &change).unwrap();
        let out = wb.save().unwrap();
        let styles = text(&entries(&out), "xl/styles.xml");
        let n = i + 1;
        assert!(
            styles.contains(&format!(r#"<numFmts count="{n}">"#)),
            "{styles}"
        );
        assert_eq!(styles.matches("<numFmt ").count(), n);
    }
}

fn structure_book() -> Vec<u8> {
    let body = concat!(
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>SUM(A1:A5)</f><v>15</v></c><c r="C1"><f t="shared" ref="C1:C3" si="0">A1*10</f><v>10</v></c></row>"#,
        r#"<row r="2" ht="30" customHeight="1"><c r="A2"><v>2</v></c><c r="C2"><f t="shared" si="0"/><v>20</v></c></row>"#,
        r#"<row r="3"><c r="A3"><v>3</v></c><c r="C3"><f t="shared" si="0"/><v>30</v></c></row>"#,
        r#"<row r="4"><c r="A4"><v>4</v></c></row>"#,
        r#"<row r="5"><c r="A5"><v>5</v></c><c r="D5"><f t="array" ref="D5:D6">A1:A2</f><v>1</v></c></row>"#,
        r#"<row r="6"><c r="D6"><v>2</v></c></row>"#,
    );
    let after = concat!(
        r#"<mergeCells count="1"><mergeCell ref="A7:B8"/></mergeCells>"#,
        r#"<conditionalFormatting sqref="A1:A5"><cfRule type="expression" priority="1"><formula>A1&gt;A$4</formula></cfRule></conditionalFormatting>"#,
        r#"<dataValidations count="1"><dataValidation type="whole" sqref="A1:A5 A9"><formula1>0</formula1><formula2>A$4</formula2></dataValidation></dataValidations>"#,
        r#"<hyperlinks><hyperlink ref="A3" location="Dados!A1"/></hyperlinks>"#,
    );
    let mut p = Pkg::new(&sheet(body, after));
    p.sheets.push((
        "Outra".into(),
        sheet(r#"<row r="1"><c r="A1"><f>Dados!A4*2</f><v>8</v></c><c r="B1"><f>A1+1</f><v>9</v></c></row>"#, ""),
    ));
    p.names = r#"<definedName name="Total">Dados!$A$1:$A$5</definedName>"#.into();
    p.sheet1_rels = Some(format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/comments" Target="../comments1.xml"/></Relationships>"#
    ));
    p.extra.push((
        "xl/comments1.xml".into(),
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors><author>x</author></authors><commentList><comment ref="A4" authorId="0"><text><t>nota</t></text></comment><comment ref="A2" authorId="0"><text><t>some</t></text></comment></commentList></comments>"#.into(),
    ));
    p.extra.push((
        "xl/charts/chart1.xml".into(),
        r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:val><c:numRef><c:f>Dados!$A$1:$A$5</c:f></c:numRef></c:val><c:cat><c:f>Outra!$A$1</c:f></c:cat></c:chartSpace>"#.into(),
    ));
    p.build()
}

#[test]
fn deleting_a_row_adjusts_everything_that_points_to_it() {
    let bytes = structure_book();
    let mut wb = Workbook::open(bytes.clone()).unwrap();
    assert!(wb.structure_warnings(0).unwrap().is_empty());
    wb.delete_rows(0, 2, 1).unwrap();
    assert_eq!(num(&wb, 0, 1, 2), 13.0, "SUM(A1:A4) sem o 2");
    assert_eq!(wb.cell(0, 1, 2).unwrap().formula, Some("SUM(A1:A4)"));
    assert_eq!(num(&wb, 0, 2, 1), 3.0);
    assert_eq!(num(&wb, 1, 1, 1), 8.0, "Dados!A3 é o antigo A4");
    assert_eq!(wb.cell(1, 1, 1).unwrap().formula, Some("Dados!A3*2"));
    // Compartilhada cortada: vira fórmulas comuns certas.
    assert_eq!(wb.cell(0, 2, 3).unwrap().formula, Some("A2*10"));
    assert_eq!(num(&wb, 0, 2, 3), 30.0);
    let out = wb.save().unwrap();
    let (b, a) = (entries(&bytes), entries(&out));
    assert_eq!(b["[Content_Types].xml"].1, a["[Content_Types].xml"].1);
    let s1 = text(&a, "xl/worksheets/sheet1.xml");
    for want in [
        r#"<mergeCell ref="A6:B7"/>"#,
        r#"<conditionalFormatting sqref="A1:A4">"#,
        "<formula>A1&gt;A$3</formula>",
        r#"sqref="A1:A4 A8""#,
        "<formula2>A$3</formula2>",
        r#"<hyperlink ref="A2" location="Dados!A1"/>"#,
        r#"<f t="array" ref="D4:D5">A1:A1</f>"#,
        r#"<row r="4">"#,
    ] {
        assert!(s1.contains(want), "falta {want}: {s1}");
    }
    assert!(!s1.contains(r#"ht="30""#), "linha 2 excluída: {s1}");
    assert!(!s1.contains("shared"), "{s1}");
    let s2 = text(&a, "xl/worksheets/sheet2.xml");
    assert!(s2.contains("<f>Dados!A3*2</f><v>8</v>"), "{s2}");
    assert!(s2.contains("<f>A1+1</f><v>9</v>"), "{s2}");
    let wbx = text(&a, "xl/workbook.xml");
    assert!(wbx.contains("Dados!$A$1:$A$4"), "{wbx}");
    let com = text(&a, "xl/comments1.xml");
    assert!(
        com.contains(r#"<comment ref="A3""#) && !com.contains("some"),
        "{com}"
    );
    let ch = text(&a, "xl/charts/chart1.xml");
    assert!(
        ch.contains("<c:f>Dados!$A$1:$A$4</c:f><") && ch.contains("Outra!$A$1"),
        "{ch}"
    );

    let again = Workbook::open(out).unwrap();
    assert_eq!(num(&again, 0, 1, 2), 13.0);
    assert_eq!(num(&again, 1, 1, 1), 8.0);
}

#[test]
fn inserting_columns_shifts_and_grows_ranges() {
    let mut wb = Workbook::open(structure_book()).unwrap();
    wb.insert_cols(0, 2, 2).unwrap();
    assert_eq!(wb.cell(0, 1, 4).unwrap().formula, Some("SUM(A1:A5)"));
    assert_eq!(
        wb.cell(0, 1, 5).unwrap().formula_kind,
        Some(FormulaKind::Shared {
            si: 0,
            master: true
        })
    );
    assert_eq!(num(&wb, 0, 3, 5), 30.0, "compartilhada andou inteira");
    let out = wb.save().unwrap();
    let s1 = text(&entries(&out), "xl/worksheets/sheet1.xml");
    assert!(
        s1.contains(r#"<c r="E1"><f t="shared" ref="E1:E3" si="0">A1*10</f>"#),
        "{s1}"
    );
    assert!(s1.contains(r#"<mergeCell ref="A7:D8"/>"#), "{s1}");
    assert!(s1.contains(r#"<f t="array" ref="F5:F6">"#), "{s1}");
    let again = Workbook::open(out).unwrap();
    assert_eq!(num(&again, 0, 2, 5), 20.0);
}

#[test]
fn structure_refusals() {
    let mut wb = Workbook::open(structure_book()).unwrap();
    assert_eq!(
        wb.delete_rows(0, 6, 1),
        Err(Error::Blocked(papeo_office::Blocked::ArrayFormula))
    );
    assert_eq!(
        wb.insert_rows(0, 6, 1),
        Err(Error::Blocked(papeo_office::Blocked::ArrayFormula))
    );
    assert_eq!(
        wb.insert_rows(0, 1, 1_048_576),
        Err(Error::Blocked(papeo_office::Blocked::DataAtEdge))
    );
    assert_eq!(wb.delete_rows(0, 0, 1), Err(Error::OutOfRange));
    assert!(!wb.is_modified());
    // Exclusão da linha inteira da matriz é permitida.
    wb.delete_rows(0, 5, 2).unwrap();
    assert!(wb.cell(0, 5, 4).is_none());
}

#[test]
fn widths_heights_freeze_and_merges_round_trip() {
    let bytes = structure_book();
    let mut wb = Workbook::open(bytes).unwrap();
    let l = wb.sheet_layout(0).unwrap();
    assert_eq!(l.merges, vec![(7, 1, 8, 2)]);
    assert_eq!(l.rows.get(&2).and_then(|r| r.height), Some(30.0));
    wb.set_col_width(0, 2, 4, Some(20.5)).unwrap();
    wb.set_col_width(0, 3, 3, None).unwrap();
    wb.set_row_height(0, 4, Some(40.0)).unwrap();
    wb.set_row_height(0, 10, Some(12.0)).unwrap();
    wb.set_freeze(0, Some((1, 2))).unwrap();
    assert_eq!(
        wb.merge(0, (8, 2, 9, 3)),
        Err(Error::Blocked(papeo_office::Blocked::Merge))
    );
    wb.merge(0, (1, 1, 2, 1)).unwrap();
    assert_eq!(wb.cell(0, 2, 1).map(|c| c.value), None, "A2 limpa");
    // Estrutura depois da forma: tudo acompanha.
    wb.insert_rows(0, 1, 1).unwrap();
    let l = wb.sheet_layout(0).unwrap().clone();
    assert_eq!(l.merges, vec![(8, 1, 9, 2), (2, 1, 3, 1)]);
    assert_eq!(l.rows.get(&5).and_then(|r| r.height), Some(40.0));
    let out = wb.save().unwrap();
    let s1 = text(&entries(&out), "xl/worksheets/sheet1.xml");
    assert!(s1.contains(r#"<cols><col min="2" max="2" width="20.5" customWidth="1"/><col min="4" max="4" width="20.5" customWidth="1"/></cols><sheetData>"#), "{s1}");
    assert!(s1.contains(r#"<pane xSplit="2" ySplit="1" topLeftCell="C3" activePane="bottomRight" state="frozen"/>"#), "{s1}");
    assert!(
        s1.contains(r#"<row r="11" ht="12" customHeight="1"/>"#),
        "{s1}"
    );
    assert!(
        s1.contains(r#"<mergeCell ref="A8:B9"/><mergeCell ref="A2:A3"/></mergeCells>"#),
        "{s1}"
    );
    let again = Workbook::open(out).unwrap();
    let l2 = again.sheet_layout(0).unwrap();
    assert_eq!(l2.freeze, Some((1, 2)));
    assert_eq!(l2.col_width(4), Some(20.5));
    assert_eq!(l2.col_width(3), None);
    assert_eq!(l2.rows.get(&5).and_then(|r| r.height), Some(40.0));
    assert_eq!(l2.merges, l.merges);
}

#[test]
fn sheets_add_rename_move_delete() {
    let bytes = structure_book();
    let mut wb = Workbook::open(bytes).unwrap();
    assert_eq!(wb.add_sheet("dados"), Err(Error::SheetNameTaken));
    assert_eq!(wb.add_sheet("a/b"), Err(Error::BadSheetName));
    let n = wb.add_sheet("Nova aba").unwrap();
    assert_eq!(n, 2);
    wb.set(n, 1, 1, Input::Formula("Dados!A1+Outra!B1".into()))
        .unwrap();
    assert_eq!(num(&wb, n, 1, 1), 10.0);
    wb.rename_sheet(0, "Base 2024").unwrap();
    assert_eq!(wb.cell(1, 1, 1).unwrap().formula, Some("'Base 2024'!A4*2"));
    assert_eq!(
        wb.cell(n, 1, 1).unwrap().formula,
        Some("'Base 2024'!A1+Outra!B1")
    );
    wb.move_sheet(2, 0).unwrap();
    assert_eq!(wb.sheet_name(0), Some("Nova aba"));
    assert_eq!(num(&wb, 0, 1, 1), 10.0);
    wb.delete_sheet(2).unwrap(); // Outra
    assert_eq!(
        wb.cell(0, 1, 1).unwrap().formula,
        Some("'Base 2024'!A1+#REF!")
    );
    let out = wb.save().unwrap();
    let e = entries(&out);
    let wbx = text(&e, "xl/workbook.xml");
    assert!(wbx.contains(r#"<sheet name="Nova aba" sheetId="3" r:id="rIdPapeo1"/><sheet name="Base 2024" sheetId="1" r:id="rId1"/></sheets>"#), "{wbx}");
    assert!(wbx.contains("&apos;Base 2024&apos;!$A$1:$A$5"), "{wbx}");
    assert!(!e.contains_key("xl/worksheets/sheet2.xml"), "Outra saiu");
    assert!(text(&e, "[Content_Types].xml").contains("/xl/worksheets/sheet3.xml"));
    assert!(!text(&e, "[Content_Types].xml").contains("/xl/worksheets/sheet2.xml"));
    let rels = text(&e, "xl/_rels/workbook.xml.rels");
    assert!(
        rels.contains(r#"Target="worksheets/sheet3.xml""#) && !rels.contains("sheet2.xml"),
        "{rels}"
    );
    assert!(text(&e, "xl/charts/chart1.xml").contains("<c:f>&apos;Base 2024&apos;!$A$1:$A$5</c:f>"));
    let again = Workbook::open(out).unwrap();
    assert_eq!(again.sheet_count(), 2);
    assert_eq!(again.sheet_name(0), Some("Nova aba"));
    assert_eq!(
        again.cell(0, 1, 1).unwrap().formula,
        Some("'Base 2024'!A1+#REF!")
    );
    let mut last = Workbook::open(Pkg::new(&sheet("", "")).build()).unwrap();
    assert_eq!(
        last.delete_sheet(0),
        Err(Error::Blocked(papeo_office::Blocked::LastSheet))
    );
}

#[test]
fn drawings_tables_and_note_shapes_follow_rows() {
    let mut p = Pkg::new(&sheet(r#"<row r="1"><c r="A1"><v>1</v></c></row>"#, ""));
    p.sheet1_rels = Some(format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/drawing" Target="../drawings/drawing1.xml"/><Relationship Id="rId2" Type="{REL}/table" Target="../tables/table1.xml"/><Relationship Id="rId3" Type="{REL}/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/></Relationships>"#
    ));
    p.extra.push((
        "xl/drawings/drawing1.xml".into(),
        r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"><xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:row>4</xdr:row></xdr:from><xdr:to><xdr:col>3</xdr:col><xdr:row>9</xdr:row></xdr:to></xdr:twoCellAnchor></xdr:wsDr>"#.into(),
    ));
    p.extra.push((
        "xl/tables/table1.xml".into(),
        r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="T" ref="C3:D8"><autoFilter ref="C3:D8"/><tableColumns count="2"><tableColumn id="1" name="a"/><tableColumn id="2" name="b"/></tableColumns></table>"#.into(),
    ));
    p.extra.push((
        "xl/drawings/vmlDrawing1.vml".into(),
        r#"<xml><v:shape id="a"><x:ClientData ObjectType="Note"><x:Row>5</x:Row><x:Column>0</x:Column></x:ClientData></v:shape><v:shape id="b"><x:ClientData ObjectType="Note"><x:Row>1</x:Row><x:Column>0</x:Column></x:ClientData></v:shape></xml>"#.into(),
    ));
    let mut wb = Workbook::open(p.build()).unwrap();
    assert_eq!(
        wb.insert_cols(0, 4, 1),
        Err(Error::Blocked(papeo_office::Blocked::Table))
    );
    assert_eq!(
        wb.delete_rows(0, 3, 1),
        Err(Error::Blocked(papeo_office::Blocked::Table)),
        "cabeçalho"
    );
    wb.insert_rows(0, 2, 2).unwrap(); // linha 2 → 4
    wb.delete_rows(0, 4, 1).unwrap(); // a antiga linha 2 (nota "b")
    let e = entries(&wb.save().unwrap());
    let d = text(&e, "xl/drawings/drawing1.xml");
    assert!(
        d.contains("<xdr:row>5</xdr:row>") && d.contains("<xdr:row>10</xdr:row>"),
        "{d}"
    );
    let t = text(&e, "xl/tables/table1.xml");
    assert!(
        t.contains(r#"ref="C4:D9"><autoFilter ref="C4:D9"/>"#),
        "{t}"
    );
    let v = text(&e, "xl/drawings/vmlDrawing1.vml");
    assert!(
        v.contains("<x:Row>6</x:Row>") && !v.contains(r#"id="b""#),
        "{v}"
    );
}

#[test]
fn review_regressions_stage4() {
    // Duas abas criadas em gravações separadas: ids de relação distintos.
    let mut wb = Workbook::open(structure_book()).unwrap();
    wb.add_sheet("A").unwrap();
    let mut wb = Workbook::open(wb.save().unwrap()).unwrap();
    wb.add_sheet("B").unwrap();
    let e = entries(&wb.save().unwrap());
    let rels = text(&e, "xl/_rels/workbook.xml.rels");
    assert_eq!(rels.matches(r#"Id="rIdPapeo1""#).count(), 1, "{rels}");
    assert!(rels.contains(r#"Id="rIdPapeo2""#), "{rels}");

    // Excluir a única mescla, o único link e a única validação: pais somem.
    let mut wb = Workbook::open(structure_book()).unwrap();
    wb.delete_rows(0, 3, 7).unwrap(); // 3..9
                                      // Matriz D5:D6 virou D… e o texto em memória acompanha a gravação.
    let out = wb.save().unwrap();
    let s1 = text(&entries(&out), "xl/worksheets/sheet1.xml");
    for gone in ["<mergeCells", "<hyperlinks"] {
        assert!(!s1.contains(gone), "{gone} ficou: {s1}");
    }

    // Matriz: texto em memória igual ao gravado.
    let mut wb = Workbook::open(structure_book()).unwrap();
    wb.insert_rows(0, 1, 1).unwrap();
    assert_eq!(wb.cell(0, 6, 4).unwrap().formula, Some("A2:A3"));
    let s1 = text(&entries(&wb.save().unwrap()), "xl/worksheets/sheet1.xml");
    assert!(s1.contains(r#"<f t="array" ref="D6:D7">A2:A3</f>"#), "{s1}");

    // Mescla que vira uma célula sai.
    let mut wb = Workbook::open(structure_book()).unwrap();
    wb.delete_rows(0, 8, 1).unwrap();
    wb.delete_cols(0, 2, 1).unwrap();
    assert!(wb.sheet_layout(0).unwrap().merges.is_empty());
    let s1 = text(&entries(&wb.save().unwrap()), "xl/worksheets/sheet1.xml");
    assert!(!s1.contains("mergeCell"), "{s1}");
}

#[test]
fn deleting_a_worksheet_keeps_the_chartsheet_with_the_same_file_name() {
    let mut p = Pkg::new(&sheet(r#"<row r="1"><c r="A1"><v>1</v></c></row>"#, ""));
    p.sheets.push(("Outra".into(), sheet("", "")));
    p.extra.push((
        "xl/chartsheets/sheet2.xml".into(),
        r#"<chartsheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"/>"#.into(),
    ));
    let bytes = p.build();
    // Acrescenta a aba de gráfico à lista e às relações.
    let mut parts: Vec<(String, String)> = Vec::new();
    {
        let mut z = ZipArchive::new(Cursor::new(&bytes[..])).unwrap();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let mut s = String::new();
            f.read_to_string(&mut s).unwrap();
            let name = f.name().unwrap().to_string();
            if name == "xl/workbook.xml" {
                s = s.replace(
                    "</sheets>",
                    r#"<sheet name="Graf" sheetId="9" r:id="rIdG"/></sheets>"#,
                );
            }
            if name == "xl/_rels/workbook.xml.rels" {
                s = s.replace("</Relationships>", &format!(r#"<Relationship Id="rIdG" Type="{REL}/chartsheet" Target="chartsheets/sheet2.xml"/></Relationships>"#));
            }
            parts.push((name, s));
        }
    }
    let mut wb = Workbook::open(zip_of(&parts)).unwrap();
    wb.delete_sheet(1).unwrap();
    let e = entries(&wb.save().unwrap());
    let rels = text(&e, "xl/_rels/workbook.xml.rels");
    assert!(
        rels.contains("chartsheets/sheet2.xml") && !rels.contains("worksheets/sheet2.xml"),
        "{rels}"
    );
    assert!(e.contains_key("xl/chartsheets/sheet2.xml"));
}

#[test]
fn renaming_or_deleting_a_sheet_keeps_array_formulas() {
    let mut p = Pkg::new(&sheet(
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c></row>"#,
        "",
    ));
    p.sheets.push((
        "Outra".into(),
        sheet(r#"<row r="1"><c r="C1"><f t="array" ref="C1">SUM(Dados!A1:A1*Dados!B1:B1)</f><v>2</v></c></row>"#, ""),
    ));
    p.sheets.push(("Terceira".into(), sheet("", "")));
    let mut wb = Workbook::open(p.build()).unwrap();
    wb.rename_sheet(0, "Base").unwrap();
    assert_eq!(
        wb.cell(1, 1, 3).unwrap().formula_kind,
        Some(FormulaKind::Array)
    );
    let s2 = text(&entries(&wb.save().unwrap()), "xl/worksheets/sheet2.xml");
    assert!(
        s2.contains(r#"<f t="array" ref="C1">SUM(Base!A1:A1*Base!B1:B1)</f>"#),
        "{s2}"
    );
    wb.delete_sheet(0).unwrap();
    assert_eq!(
        wb.cell(0, 1, 3).unwrap().formula_kind,
        Some(FormulaKind::Array)
    );
    let s2 = text(&entries(&wb.save().unwrap()), "xl/worksheets/sheet2.xml");
    assert!(
        s2.contains(r#"<f t="array" ref="C1">SUM(#REF!*#REF!)</f>"#),
        "{s2}"
    );
}
