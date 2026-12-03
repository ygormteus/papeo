//! Spec 45: matrizes dinâmicas. Pacotes montados no teste, no formato que o
//! Excel 365 grava (`metadata.xml`, `cm`, `<f t="array" ref>`, `_xlfn.`).

use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::time::Instant;

use papeo_office::{Blocked, CellValue, Error, FormulaKind, Input, Locale, SpillWhy, Workbook};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const NS: &str = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// `metadata.xml` como o Excel 365 grava (um tipo `XLDAPR`).
const METADATA: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><metadata xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:xda="http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray"><metadataTypes count="1"><metadataType name="XLDAPR" minSupportedVersion="120000" copy="1" pasteAll="1" pasteValues="1" merge="1" splitFirst="1" rowColShift="1" clearFormats="1" clearComments="1" assign="1" coerce="1" cellMeta="1"/></metadataTypes><futureMetadata name="XLDAPR" count="1"><bk><extLst><ext uri="{bdbb8cdc-fa1e-496e-a857-3c3f30c029c3}"><xda:dynamicArrayProperties fDynamic="1" fCollapsed="0"/></ext></extLst></bk></futureMetadata><cellMetadata count="1"><bk><rc t="1" v="0"/></bk></cellMetadata></metadata>"#;

/// Pasta de uma aba (`Dados`), com `metadata.xml` opcional.
fn book(sheet_data: &str, metadata: Option<&str>, after: &str) -> Vec<u8> {
    let mut overrides = String::new();
    let mut rels = format!(
        r#"<Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/>"#
    );
    let mut parts = vec![(
        "xl/worksheets/sheet1.xml".to_string(),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet {NS}><dimension ref="A1:D10"/><sheetData>{sheet_data}</sheetData>{after}</worksheet>"#
        ),
    )];
    if let Some(m) = metadata {
        overrides.push_str(r#"<Override PartName="/xl/metadata.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheetMetadata+xml"/>"#);
        rels.push_str(&format!(
            r#"<Relationship Id="rId9" Type="{REL}/sheetMetadata" Target="metadata.xml"/>"#
        ));
        parts.push(("xl/metadata.xml".into(), m.to_string()));
    }
    let mut all = vec![
        (
            "[Content_Types].xml".to_string(),
            format!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>{overrides}</Types>"#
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
                r#"<workbook {NS}><sheets><sheet name="Dados" sheetId="1" r:id="rId1"/></sheets><calcPr calcId="191029"/></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels".to_string(),
            format!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#
            ),
        ),
    ];
    all.extend(parts.drain(..));
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, content) in &all {
        w.start_file(name.as_str(), opts).unwrap();
        w.write_all(content.as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn entries(bytes: &[u8]) -> HashMap<String, Vec<u8>> {
    let mut z = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut m = HashMap::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut v = Vec::new();
        f.read_to_end(&mut v).unwrap();
        m.insert(name, v);
    }
    m
}

fn part(bytes: &[u8], name: &str) -> String {
    String::from_utf8(entries(bytes)[name].clone()).unwrap()
}

fn cv(wb: &Workbook, r: u32, c: u32) -> CellValue<'_> {
    wb.cell(0, r, c).map_or(CellValue::Empty, |v| v.value)
}

fn num(wb: &Workbook, r: u32, c: u32) -> f64 {
    match cv(wb, r, c) {
        CellValue::Number(n) => n,
        other => panic!("({r},{c}) não é número: {other:?}"),
    }
}

/// Coluna A com 1..=n nas linhas 1..=n.
fn numbers(n: u32) -> String {
    (1..=n)
        .map(|r| format!(r#"<row r="{r}"><c r="A{r}"><v>{r}</v></c></row>"#))
        .collect()
}

fn blank() -> Workbook {
    Workbook::open(book("", None, "")).unwrap()
}

fn formula(wb: &mut Workbook, r: u32, c: u32, f: &str) {
    wb.set(0, r, c, Input::Formula(f.into())).unwrap();
}

// ---- Tarefa 5: reserva e escrita da área (R1, R6–R9) ----

#[test]
fn free_area_receives_the_result() {
    let mut wb = blank();
    formula(&mut wb, 2, 2, "SEQUENCE(3,2)");
    // R1: origem e vizinhas à direita e abaixo.
    let got: Vec<f64> = (2..=4)
        .flat_map(|r| [num(&wb, r, 2), num(&wb, r, 3)])
        .collect();
    assert_eq!(got, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    assert_eq!(wb.spill_origin(0, 4, 3), Some((2, 2)));
    assert_eq!(wb.spill_origin(0, 2, 2), None);
    assert_eq!(wb.spills_in(0, 1..=10, 1..=10), vec![(2, 2, 4, 3)]);
    // A fórmula digitada não muda.
    assert_eq!(
        wb.cell(0, 2, 2).unwrap().formula,
        Some("_xlfn.SEQUENCE(3,2)")
    );
    // Matriz 1×1 não derrama.
    formula(&mut wb, 8, 1, "SEQUENCE(1)");
    assert_eq!(num(&wb, 8, 1), 1.0);
    assert!(wb.spills_in(0, 8..=8, 1..=1).is_empty());
}

#[test]
fn occupied_area_shows_spill_and_frees_later() {
    let mut wb = blank();
    wb.set(0, 3, 1, Input::Text("x".into())).unwrap();
    formula(&mut wb, 1, 1, "SEQUENCE(3)");
    // R6: #SPILL! na origem, nada nas vizinhas, motivo com a célula.
    assert_eq!(cv(&wb, 1, 1), CellValue::Error("#SPILL!"));
    assert_eq!(cv(&wb, 2, 1), CellValue::Empty);
    assert_eq!(wb.spill_blocked(0, 1, 1), Some(SpillWhy::Cell(3, 1)));
    // R7: esvaziar o que atrapalha derrama sem editar a fórmula.
    wb.set(0, 3, 1, Input::Clear).unwrap();
    assert_eq!(
        [num(&wb, 1, 1), num(&wb, 2, 1), num(&wb, 3, 1)],
        [1.0, 2.0, 3.0]
    );
    assert_eq!(wb.spill_blocked(0, 1, 1), None);
    // Formula no caminho também atrapalha.
    formula(&mut wb, 5, 3, "1+1");
    formula(&mut wb, 5, 2, "SEQUENCE(1,3)");
    assert_eq!(wb.spill_blocked(0, 5, 2), Some(SpillWhy::Cell(5, 3)));
}

#[test]
fn merged_cells_block_the_area() {
    let mut wb = blank();
    wb.merge(0, (2, 2, 3, 3)).unwrap();
    formula(&mut wb, 1, 2, "SEQUENCE(3)");
    assert_eq!(cv(&wb, 1, 2), CellValue::Error("#SPILL!"));
    assert_eq!(wb.spill_blocked(0, 1, 2), Some(SpillWhy::Merge(2, 2)));
}

#[test]
fn propagated_spill_error_has_no_reason_of_its_own() {
    let mut wb = blank();
    wb.set(0, 2, 1, Input::Number(9.0)).unwrap();
    formula(&mut wb, 1, 1, "SEQUENCE(3)");
    formula(&mut wb, 1, 2, "A1+1");
    assert_eq!(cv(&wb, 1, 2), CellValue::Error("#SPILL!"));
    assert_eq!(wb.spill_blocked(0, 1, 2), None);
}

#[test]
fn merge_over_a_spill_is_refused_without_clearing() {
    let mut wb = blank();
    formula(&mut wb, 1, 2, "SEQUENCE(3)");
    wb.set(0, 2, 1, Input::Number(7.0)).unwrap();
    assert!(matches!(
        wb.merge(0, (2, 1, 2, 3)),
        Err(Error::Blocked(Blocked::Spill))
    ));
    assert_eq!(cv(&wb, 2, 1), CellValue::Number(7.0));
    assert_eq!(cv(&wb, 2, 2), CellValue::Number(2.0));
}

#[test]
fn area_past_the_sheet_or_too_big_shows_spill() {
    let mut wb = blank();
    formula(&mut wb, 1_048_575, 1, "SEQUENCE(3)");
    assert_eq!(cv(&wb, 1_048_575, 1), CellValue::Error("#SPILL!"));
    assert_eq!(wb.spill_blocked(0, 1_048_575, 1), Some(SpillWhy::Edge));
    formula(&mut wb, 1, 16_383, "SEQUENCE(1,3)");
    assert_eq!(wb.spill_blocked(0, 1, 16_383), Some(SpillWhy::Edge));
    // R8: mais de 1 milhão de células, sem alocar.
    formula(&mut wb, 1, 1, "SEQUENCE(1000000,1000)");
    assert_eq!(cv(&wb, 1, 1), CellValue::Error("#SPILL!"));
    assert_eq!(wb.spill_blocked(0, 1, 1), Some(SpillWhy::Size));
    formula(&mut wb, 1, 1, "SEQUENCE(1001,1000)");
    assert_eq!(wb.spill_blocked(0, 1, 1), Some(SpillWhy::Size));
}

#[test]
fn two_origins_keep_the_older_one_stable() {
    let mut wb = Workbook::open(book(&numbers(4), None, "")).unwrap();
    formula(&mut wb, 1, 3, "A1:A3");
    formula(&mut wb, 2, 2, "SEQUENCE(1,3)");
    // R9: a mais antiga fica; a nova mostra #SPILL!.
    assert_eq!(num(&wb, 2, 3), 2.0);
    assert_eq!(wb.spill_blocked(0, 2, 2), Some(SpillWhy::Cell(2, 3)));
    // Recalcular de novo não troca de lugar.
    wb.set(0, 1, 1, Input::Number(10.0)).unwrap();
    wb.recalc_all();
    assert_eq!(num(&wb, 1, 3), 10.0);
    assert_eq!(num(&wb, 2, 3), 2.0);
    assert_eq!(cv(&wb, 2, 2), CellValue::Error("#SPILL!"));
    // A mais antiga encolhe: a outra derrama.
    formula(&mut wb, 1, 3, "A1");
    assert_eq!(
        [num(&wb, 2, 2), num(&wb, 2, 3), num(&wb, 2, 4)],
        [1.0, 2.0, 3.0]
    );
}

// ---- Tarefa 6: recálculo incremental (R10, R5) ----

#[test]
fn area_grows_shrinks_and_readers_follow() {
    let mut wb = Workbook::open(book(&numbers(5), None, "")).unwrap();
    formula(&mut wb, 1, 3, "FILTER(A1:A5,A1:A5>B1)");
    wb.set(0, 1, 2, Input::Number(3.0)).unwrap();
    // Quem lê a área e quem usa C1#.
    formula(&mut wb, 1, 5, "SUM(C1:C5)");
    formula(&mut wb, 2, 5, "SUM(C1#)");
    formula(&mut wb, 3, 5, "ROWS(C1#)");
    assert_eq!([num(&wb, 1, 3), num(&wb, 2, 3)], [4.0, 5.0]);
    assert_eq!(cv(&wb, 3, 3), CellValue::Empty);
    assert_eq!(
        [num(&wb, 1, 5), num(&wb, 2, 5), num(&wb, 3, 5)],
        [9.0, 9.0, 2.0]
    );
    // Cresce.
    wb.set(0, 1, 2, Input::Number(0.0)).unwrap();
    assert_eq!(num(&wb, 5, 3), 5.0);
    assert_eq!(
        [num(&wb, 1, 5), num(&wb, 2, 5), num(&wb, 3, 5)],
        [15.0, 15.0, 5.0]
    );
    // Encolhe: as células que saíram esvaziam.
    wb.set(0, 1, 2, Input::Number(4.0)).unwrap();
    assert_eq!(num(&wb, 1, 3), 5.0);
    assert_eq!(cv(&wb, 2, 3), CellValue::Empty);
    assert_eq!(cv(&wb, 5, 3), CellValue::Empty);
    assert_eq!(
        [num(&wb, 1, 5), num(&wb, 2, 5), num(&wb, 3, 5)],
        [5.0, 5.0, 1.0]
    );
    // Dado de origem muda: valores mudam.
    wb.set(0, 5, 1, Input::Number(50.0)).unwrap();
    assert_eq!(num(&wb, 1, 3), 50.0);
    assert_eq!(num(&wb, 1, 5), 50.0);
    // Nada encontrado: #CALC! (R3) e a área some.
    wb.set(0, 1, 2, Input::Number(100.0)).unwrap();
    assert_eq!(cv(&wb, 1, 3), CellValue::Error("#CALC!"));
    assert!(wb.spills_in(0, 1..=10, 1..=10).is_empty());
}

#[test]
fn anchor_without_area_is_ref_error() {
    let mut wb = blank();
    wb.set(0, 1, 1, Input::Number(1.0)).unwrap();
    formula(&mut wb, 1, 2, "SUM(A1#)");
    assert_eq!(cv(&wb, 1, 2), CellValue::Error("#REF!"));
    // A1 passa a derramar: quem usa A1# acompanha.
    formula(&mut wb, 1, 1, "SEQUENCE(4)");
    assert_eq!(num(&wb, 1, 2), 10.0);
}

#[test]
fn origin_reading_its_own_area_is_circular() {
    let mut wb = blank();
    formula(&mut wb, 1, 1, "SEQUENCE(COUNT(A2:A5)+3)");
    let v = wb.cell(0, 1, 1).unwrap();
    assert!(v.circular, "{v:?}");
}

// ---- Tarefa 7: edição com área (R11, R12) ----

#[test]
fn spilled_cells_are_read_only_and_origin_controls_the_area() {
    let mut wb = blank();
    formula(&mut wb, 1, 1, "SEQUENCE(3)");
    // R11: digitar, colar ou apagar numa derramada não muda nada.
    for input in [Input::Number(9.0), Input::Text("x".into()), Input::Clear] {
        assert_eq!(wb.set(0, 2, 1, input), Err(Error::Blocked(Blocked::Spill)));
    }
    assert_eq!(num(&wb, 2, 1), 2.0);
    // R13: a derramada mostra a fórmula da origem.
    assert_eq!(wb.editor_text(0, 3, 1, Locale::PtBr), "=SEQUÊNCIA(3)");
    // R12: apagar a origem esvazia a área; repor (desfazer) restaura.
    wb.set(0, 1, 1, Input::Clear).unwrap();
    assert_eq!(
        [cv(&wb, 1, 1), cv(&wb, 2, 1), cv(&wb, 3, 1)],
        [CellValue::Empty; 3]
    );
    assert!(wb.spills_in(0, 1..=5, 1..=5).is_empty());
    wb.set(0, 1, 1, Input::Formula("_xlfn.SEQUENCE(3)".into()))
        .unwrap();
    assert_eq!(num(&wb, 3, 1), 3.0);
    // Substituir por valor também esvazia.
    wb.set(0, 1, 1, Input::Number(7.0)).unwrap();
    assert_eq!(cv(&wb, 2, 1), CellValue::Empty);
    assert!(wb.set(0, 2, 1, Input::Number(1.0)).is_ok());
}

// ---- Tarefa 8: leitura (R14, R18, R19) ----

/// Origem em C1 (`FILTER(A1:A4,A1:A4>2)`) com área C1:C2 gravada pelo Excel.
fn excel_filter_book() -> Vec<u8> {
    let data = concat!(
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="C1" cm="1"><f t="array" ref="C1:C2">_xlfn._xlws.FILTER(A1:A4,A1:A4&gt;2)</f><v>3</v></c></row>"#,
        r#"<row r="2"><c r="A2"><v>2</v></c><c r="C2"><v>4</v></c></row>"#,
        r#"<row r="3"><c r="A3"><v>3</v></c></row>"#,
        r#"<row r="4"><c r="A4"><v>4</v></c><c r="D4" s="0"><v>99</v></c></row>"#,
    );
    book(data, Some(METADATA), "")
}

#[test]
fn excel_dynamic_formula_opens_read_only_and_recalculates() {
    let mut wb = Workbook::open(excel_filter_book()).unwrap();
    // R14: valores gravados, derramadas só de leitura antes de calcular.
    assert_eq!(num(&wb, 2, 3), 4.0);
    assert_eq!(wb.spill_origin(0, 2, 3), Some((1, 3)));
    assert_eq!(
        wb.cell(0, 1, 3).unwrap().formula_kind,
        Some(FormulaKind::Dynamic)
    );
    assert_eq!(
        wb.editor_text(0, 2, 3, Locale::PtBr),
        "=FILTRO(A1:A4;A1:A4>2)"
    );
    assert_eq!(
        wb.set(0, 2, 3, Input::Number(1.0)),
        Err(Error::Blocked(Blocked::Spill))
    );
    // Dado muda: a origem recalcula e a área cresce.
    wb.set(0, 2, 1, Input::Number(20.0)).unwrap();
    assert_eq!(
        [num(&wb, 1, 3), num(&wb, 2, 3), num(&wb, 3, 3)],
        [20.0, 3.0, 4.0]
    );
    // R15: `ref` novo, `cm` mantido, derramadas só com valor.
    let saved = wb.save().unwrap();
    let s = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(
        s.contains(r#"<c r="C1" cm="1"><f t="array" ref="C1:C3">_xlfn._xlws.FILTER(A1:A4,A1:A4&gt;2)</f><v>20</v></c>"#),
        "{s}"
    );
    assert!(s.contains(r#"<c r="C3"><v>4</v></c>"#), "{s}");
    assert!(!s.contains(r#"<c r="C2"><f"#), "{s}");
    // Partes não tocadas saem iguais byte a byte.
    let (before, after) = (entries(&excel_filter_book()), entries(&saved));
    assert_eq!(before["xl/metadata.xml"], after["xl/metadata.xml"]);
    assert_eq!(before["[Content_Types].xml"], after["[Content_Types].xml"]);
    // Reabrir com o próprio leitor: mesma área e valores.
    let wb2 = Workbook::open(saved).unwrap();
    assert_eq!(wb2.spills_in(0, 1..=10, 1..=10), vec![(1, 3, 3, 3)]);
    assert_eq!(
        [num(&wb2, 1, 3), num(&wb2, 2, 3), num(&wb2, 3, 3)],
        [20.0, 3.0, 4.0]
    );
}

#[test]
fn unsupported_dynamic_function_keeps_values_and_area() {
    // R18: LET não é calculada pelo Papeo.
    let data = concat!(
        r#"<row r="1"><c r="A1"><v>5</v></c><c r="B1" cm="1"><f t="array" ref="B1:B2">_xlfn.LET(_xlpm.x,A1,_xlfn.VSTACK(_xlpm.x,_xlpm.x))</f><v>5</v></c></row>"#,
        r#"<row r="2"><c r="B2"><v>5</v></c></row>"#,
    );
    let bytes = book(data, Some(METADATA), "");
    let mut wb = Workbook::open(bytes).unwrap();
    wb.set(0, 1, 1, Input::Number(7.0)).unwrap();
    assert_eq!([num(&wb, 1, 2), num(&wb, 2, 2)], [5.0, 5.0]);
    assert!(wb.cell(0, 1, 2).unwrap().uncalculated);
    assert_eq!(wb.spill_origin(0, 2, 2), Some((1, 2)));
    let s = part(&wb.save().unwrap(), "xl/worksheets/sheet1.xml");
    assert!(
        s.contains(r#"<c r="B1" cm="1"><f t="array" ref="B1:B2">_xlfn.LET(_xlpm.x,A1,_xlfn.VSTACK(_xlpm.x,_xlpm.x))</f><v>5</v></c>"#),
        "{s}"
    );
}

#[test]
fn inconsistent_metadata_keeps_the_original_cell() {
    let cell = r#"<c r="C1" cm="1"><f t="array" ref="C1:C2">_xlfn._xlws.FILTER(A1:A2,A1:A2&gt;0)</f><v>1</v></c>"#;
    let data = format!(
        r#"<row r="1"><c r="A1"><v>1</v></c>{cell}</row><row r="2"><c r="A2"><v>2</v></c><c r="C2"><v>2</v></c></row>"#
    );
    let cases: [(&str, Option<String>); 4] = [
        // `cm` sem metadata.xml.
        ("sem metadata", None),
        // Índice inexistente.
        (
            "cm fora",
            Some(METADATA.replace(
                r#"<cellMetadata count="1"><bk><rc t="1" v="0"/></bk></cellMetadata>"#,
                "",
            )),
        ),
        // Tipo que não é XLDAPR.
        (
            "outro tipo",
            Some(METADATA.replace(
                r#"name="XLDAPR" minSupportedVersion"#,
                r#"name="XLRICHVALUE" minSupportedVersion"#,
            )),
        ),
        // fDynamic="0".
        (
            "não dinâmica",
            Some(METADATA.replace(r#"fDynamic="1""#, r#"fDynamic="0""#)),
        ),
    ];
    for (why, meta) in cases {
        let bytes = book(&data, meta.as_deref(), "");
        let mut wb = Workbook::open(bytes).unwrap();
        assert_eq!(
            wb.cell(0, 1, 3).unwrap().formula_kind,
            Some(FormulaKind::Array),
            "{why}"
        );
        assert_eq!(wb.spill_origin(0, 2, 3), None, "{why}");
        wb.set(0, 1, 1, Input::Number(9.0)).unwrap();
        let s = part(&wb.save().unwrap(), "xl/worksheets/sheet1.xml");
        assert!(s.contains(cell), "{why}: {s}");
    }
    // `ref` fora da origem ou sobreposto.
    let away = r#"<c r="A1" cm="1"><f t="array" ref="B1:B2">_xlfn.SEQUENCE(2)</f><v>1</v></c>"#;
    let first = r#"<c r="A1" cm="1"><f t="array" ref="A1:A3">_xlfn.SEQUENCE(3)</f><v>1</v></c>"#;
    let second = r#"<c r="A2" cm="1"><f t="array" ref="A2:A3">_xlfn.SEQUENCE(2)</f><v>1</v></c>"#;
    for (data, keep) in [
        (format!(r#"<row r="1">{away}</row>"#), vec![away]),
        (
            format!(r#"<row r="1">{first}</row><row r="2">{second}</row>"#),
            vec![first, second],
        ),
    ] {
        let mut wb = Workbook::open(book(&data, Some(METADATA), "")).unwrap();
        assert_eq!(
            wb.cell(0, 1, 1).unwrap().formula_kind,
            Some(FormulaKind::Array),
            "{data}"
        );
        wb.set(0, 9, 9, Input::Number(1.0)).unwrap();
        let s = part(&wb.save().unwrap(), "xl/worksheets/sheet1.xml");
        for k in keep {
            assert!(s.contains(k), "{s}");
        }
    }
}

// ---- Tarefa 9: gravação (R15, R16) ----

#[test]
fn new_dynamic_formula_creates_metadata_and_round_trips() {
    let original = book(&numbers(3), None, "");
    let mut wb = Workbook::open(original.clone()).unwrap();
    formula(&mut wb, 1, 3, "SORT(A1:A3,1,-1)");
    formula(&mut wb, 1, 4, "C1#*2");
    let saved = wb.save().unwrap();
    let e = entries(&saved);
    let s = part(&saved, "xl/worksheets/sheet1.xml");
    // R15 e R16: `cm`, `t="array"`, `ref`, nomes com prefixos.
    assert!(
        s.contains(r#"<c r="C1" cm="1"><f t="array" ref="C1:C3">_xlfn._xlws.SORT(A1:A3,1,-1)</f><v>3</v></c>"#),
        "{s}"
    );
    assert!(
        s.contains(
            r#"<c r="D1" cm="1"><f t="array" ref="D1:D3">_xlfn.ANCHORARRAY(C1)*2</f><v>6</v></c>"#
        ),
        "{s}"
    );
    assert!(s.contains(r#"<c r="C2"><v>2</v></c>"#), "{s}");
    assert!(s.contains(r#"<c r="D3"><v>2</v></c>"#), "{s}");
    // metadata.xml, tipo e relação criados.
    let meta = String::from_utf8(e["xl/metadata.xml"].clone()).unwrap();
    assert!(meta.contains(r#"<metadataType name="XLDAPR""#), "{meta}");
    assert!(meta.contains(r#"fDynamic="1""#), "{meta}");
    let ct = String::from_utf8(e["[Content_Types].xml"].clone()).unwrap();
    assert!(
        ct.contains(r#"<Override PartName="/xl/metadata.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheetMetadata+xml"/>"#),
        "{ct}"
    );
    let rels = String::from_utf8(e["xl/_rels/workbook.xml.rels"].clone()).unwrap();
    assert!(rels.contains(r#"Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sheetMetadata" Target="metadata.xml""#), "{rels}");
    // Partes não tocadas iguais byte a byte.
    let before = entries(&original);
    assert_eq!(before["_rels/.rels"], e["_rels/.rels"]);
    // Reabrir: as duas origens são dinâmicas, com a mesma área e valores.
    let mut wb2 = Workbook::open(saved).unwrap();
    assert_eq!(
        wb2.spills_in(0, 1..=5, 1..=5),
        vec![(1, 3, 3, 3), (1, 4, 3, 4)]
    );
    for r in 1..=3 {
        assert_eq!(num(&wb2, r, 3), num(&wb, r, 3));
        assert_eq!(num(&wb2, r, 4), num(&wb, r, 4));
    }
    assert_eq!(wb2.editor_text(0, 1, 4, Locale::En), "=C1#*2");
    // Segunda gravação reaproveita o metadata.xml.
    wb2.set(0, 1, 1, Input::Number(10.0)).unwrap();
    let again = wb2.save().unwrap();
    let e2 = entries(&again);
    assert_eq!(e2["xl/metadata.xml"], e["xl/metadata.xml"]);
    assert!(!e2.contains_key("xl/metadata2.xml"));
}

#[test]
fn scalar_formulas_stay_plain_and_spill_errors_stay_dynamic() {
    let mut wb = Workbook::open(book(&numbers(2), None, "")).unwrap();
    formula(&mut wb, 1, 2, "A1+1");
    wb.set(0, 2, 3, Input::Number(5.0)).unwrap();
    formula(&mut wb, 1, 3, "A1:A2");
    assert_eq!(cv(&wb, 1, 3), CellValue::Error("#SPILL!"));
    let s = part(&wb.save().unwrap(), "xl/worksheets/sheet1.xml");
    assert!(s.contains(r#"<c r="B1"><f>A1+1</f><v>2</v></c>"#), "{s}");
    assert!(
        s.contains(r#"<c r="C1" t="e" cm="1"><f t="array" ref="C1">A1:A2</f><v>#SPILL!</v></c>"#),
        "{s}"
    );
}

#[test]
fn metadata_without_dynamic_type_falls_back_to_legacy_array() {
    let other = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><metadata xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><metadataTypes count="1"><metadataType name="XLRICHVALUE" minSupportedVersion="120000"/></metadataTypes><valueMetadata count="1"><bk><rc t="1" v="0"/></bk></valueMetadata></metadata>"#;
    let mut wb = Workbook::open(book(&numbers(2), Some(other), "")).unwrap();
    formula(&mut wb, 1, 2, "A1:A2*10");
    assert_eq!(num(&wb, 2, 2), 20.0);
    let saved = wb.save().unwrap();
    let s = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(
        s.contains(r#"<c r="B1"><f t="array" ref="B1:B2">A1:A2*10</f><v>10</v></c>"#),
        "{s}"
    );
    assert_eq!(part(&saved, "xl/metadata.xml"), other);
}

// ---- Tarefa 10: estrutura, colar e CSV (R20, R21, R24) ----

#[test]
fn inserting_and_deleting_rows_respills() {
    let mut wb = Workbook::open(excel_filter_book()).unwrap();
    // R20: inserir no meio da área não é recusado.
    wb.insert_rows(0, 2, 1).unwrap();
    assert_eq!(
        wb.cell(0, 1, 3).unwrap().formula,
        Some("_xlfn._xlws.FILTER(A1:A5,A1:A5>2)")
    );
    assert_eq!([num(&wb, 1, 3), num(&wb, 2, 3)], [3.0, 4.0]);
    assert_eq!(cv(&wb, 3, 3), CellValue::Empty);
    assert_eq!(wb.spills_in(0, 1..=10, 1..=10), vec![(1, 3, 2, 3)]);
    // Excluir a linha da origem leva a área junto.
    wb.delete_rows(0, 1, 1).unwrap();
    assert!(wb.spills_in(0, 1..=10, 1..=10).is_empty());
    assert_eq!(cv(&wb, 1, 3), CellValue::Empty);
    let s = part(&wb.save().unwrap(), "xl/worksheets/sheet1.xml");
    assert!(!s.contains("FILTER"), "{s}");
    assert!(!s.contains(r#"<c r="C1"><v>4</v>"#), "{s}");
    // Excluir uma linha dentro da área.
    let mut wb = Workbook::open(excel_filter_book()).unwrap();
    wb.set(0, 1, 1, Input::Number(9.0)).unwrap();
    wb.delete_rows(0, 2, 1).unwrap();
    assert_eq!(
        [num(&wb, 1, 3), num(&wb, 2, 3), num(&wb, 3, 3)],
        [9.0, 3.0, 4.0]
    );
    let saved = wb.save().unwrap();
    let s = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(
        s.contains(r#"<f t="array" ref="C1:C3">_xlfn._xlws.FILTER(A1:A3,A1:A3&gt;2)</f>"#),
        "{s}"
    );
    let wb2 = Workbook::open(saved).unwrap();
    assert_eq!(wb2.spills_in(0, 1..=10, 1..=10), vec![(1, 3, 3, 3)]);
}

#[test]
fn anchor_reference_shifts_with_rows() {
    let mut wb = blank();
    formula(&mut wb, 2, 1, "SEQUENCE(2)");
    formula(&mut wb, 2, 2, "SUM(A2#)");
    wb.insert_rows(0, 1, 2).unwrap();
    assert_eq!(
        wb.cell(0, 4, 2).unwrap().formula,
        Some("SUM(_xlfn.ANCHORARRAY(A4))")
    );
    assert_eq!(wb.editor_text(0, 4, 2, Locale::PtBr), "=SOMA(A4#)");
    assert_eq!(num(&wb, 4, 2), 3.0);
}

#[test]
fn copy_inputs_and_csv_use_shown_values() {
    let mut wb = blank();
    formula(&mut wb, 1, 1, "SEQUENCE(2,2)");
    // R21: a origem copia a fórmula; a derramada, o valor.
    assert_eq!(
        wb.input_of(0, 1, 1),
        Some(Input::Formula("_xlfn.SEQUENCE(2,2)".into()))
    );
    assert_eq!(wb.input_of(0, 2, 2), Some(Input::Number(4.0)));
    // Colar a fórmula deslocada derrama no destino.
    let moved = papeo_office::offset_formula("_xlfn.SEQUENCE(2,2)", 4, 0).unwrap();
    wb.set(0, 5, 1, Input::Formula(moved)).unwrap();
    assert_eq!(num(&wb, 6, 2), 4.0);
    // R24: CSV com os valores da área.
    let csv = String::from_utf8(wb.to_csv(0, Locale::En).unwrap()).unwrap();
    assert!(csv.contains("1,2\r\n3,4\r\n"), "{csv}");
}

// ---- R22: tempo em 100 mil linhas ----

/// Coluna A com 100 mil números e B com 100 mil textos (20 distintos).
fn big_book() -> Vec<u8> {
    let mut data = String::with_capacity(6_000_000);
    for r in 1..=100_000u32 {
        let n = (r * 7919) % 100_000;
        data.push_str(&format!(
            r#"<row r="{r}"><c r="A{r}"><v>{n}</v></c><c r="B{r}" t="inlineStr"><is><t>g{}</t></is></c></row>"#,
            r % 20
        ));
    }
    book(&data, None, "")
}

/// Mede FILTRO, CLASSIFICAR e ÚNICO sobre 100 mil linhas; em release o
/// recálculo depois de editar um dado de origem fica abaixo de 200 ms.
/// `cargo test -p papeo-office --release --test dynamic -- --ignored --nocapture`
#[test]
#[ignore]
fn hundred_thousand_rows_recalculate_fast() {
    let mut wb = Workbook::open(big_book()).unwrap();
    wb.prepare_calc();
    for (col, f) in [
        (4, "FILTER(A1:A100000,A1:A100000>50000)"),
        (5, "SORT(A1:A100000)"),
        (6, "UNIQUE(B1:B100000)"),
    ] {
        formula(&mut wb, 1, col, f);
        // Editar um dado de origem: recalcula a fórmula e a área.
        let t = Instant::now();
        wb.set(0, 2, 1, Input::Number(99_999.0)).unwrap();
        wb.set(0, 3, 2, Input::Text("novo".into())).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1000.0 / 2.0;
        println!("{f}: {ms:.1} ms por edição");
        assert!(
            cfg!(debug_assertions) || ms < 200.0,
            "{f}: {ms:.1} ms por edição"
        );
        wb.set(0, 1, col, Input::Clear).unwrap();
    }
}
