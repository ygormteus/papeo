//! Análise, impressão e avaliação básica (R12, R14).

use super::functions::testing::{assert_num, ctx, eval, n, t, try_eval};
use super::*;

fn round_trip(file: &str) {
    let e = parse(file, Locale::En).unwrap_or_else(|e| panic!("{file}: {e:?}"));
    assert_eq!(to_file(&e), file);
}

#[test]
fn parses_and_prints_back() {
    for f in [
        "1+2*3",
        "-2^2",
        "SUM(A1:B2,$C$3,Sheet2!A:A,'My Sheet'!1:3)",
        r#"IF(A1>=1,"a""b",FALSE)"#,
        "{1,2;3,4}",
        r#"{-1,"x";TRUE,#N/A}"#,
        "A1%",
        "(A1+B1)/2",
        "#DIV/0!",
        "MyName*2",
        "_xlfn.XLOOKUP(A1,B:B,C:C)",
        "IF(A1,,1)",
        "SUM()",
        "LOG10(100)",
        "'It''s'!A1",
        "'A1'!B2",
        "1E+300",
        "0.5",
        "$A$1:$B$2",
    ] {
        round_trip(f);
    }
}

#[test]
fn precedence() {
    let c = ctx(&[]);
    assert_num(&eval(&c, "-2^2"), 4.0);
    assert_num(&eval(&c, "2^3^2"), 64.0);
    assert_num(&eval(&c, "1+2*3"), 7.0);
    assert_num(&eval(&c, "2*50%"), 1.0);
    assert_num(&eval(&c, "10-2-3"), 5.0);
    assert_eq!(eval(&c, "1&2=12"), Value::Bool(false));
    assert_eq!(eval(&c, r#"1&2="12""#), Value::Bool(true));
}

#[test]
fn portuguese_form() {
    let pt = Locale::PtBr;
    assert_eq!(display_to_file("SOMA(A1;1,5)", pt).unwrap(), "SUM(A1,1.5)");
    assert_eq!(
        display_to_file("procx(A1;B:B;C:C)", pt).unwrap(),
        "_xlfn.XLOOKUP(A1,B:B,C:C)"
    );
    assert_eq!(
        display_to_file("SE(A1>0;VERDADEIRO;#N/D)", pt).unwrap(),
        "IF(A1>0,TRUE,#N/A)"
    );
    assert_eq!(file_to_display("SUM(A1,1.5)", pt).unwrap(), "SOMA(A1;1,5)");
    assert_eq!(
        file_to_display("_xlfn.XLOOKUP(A1,B:B,C:C)", pt).unwrap(),
        "PROCX(A1;B:B;C:C)"
    );
    assert_eq!(file_to_display("{1,2;3,4}", pt).unwrap(), "{1\\2;3\\4}");
    assert_eq!(file_to_display("FOO(1)", pt).unwrap(), "FOO(1)");
}

#[test]
fn rejects_what_it_does_not_understand() {
    for f in [
        "",
        "1+",
        "SUM(1",
        "A1:",
        "[1]Sheet1!A1",
        "Sheet1:Sheet3!A1",
        "Table1[Col]",
        "\"abc",
        "{1,2;3}",
        "1 2",
        "$A1B",
    ] {
        assert!(parse(f, Locale::En).is_err(), "{f}");
    }
    let deep = format!("{}1{}", "(".repeat(500), ")".repeat(500));
    assert!(parse(&deep, Locale::En).is_err());
}

#[test]
fn offset_moves_relative_refs() {
    let e = parse("A1+$B1+B$1+$C$3+SUM(A:A)", Locale::En).unwrap();
    assert_eq!(to_file(&e.offset(2, 1)), "B3+$B3+C$1+$C$3+SUM(B:B)");
    let up = parse("A1", Locale::En).unwrap().offset(-1, 0);
    assert_eq!(to_file(&up), "#REF!");
}

#[test]
fn evaluation_basics() {
    let c = ctx(&[
        ("A1", n(2.0)),
        ("A2", t("3")),
        ("A3", t("x")),
        ("B1", n(0.0)),
    ]);
    assert_num(&eval(&c, "A1*A2"), 6.0);
    assert_eq!(eval(&c, "A1*A3"), Value::Error(ErrorKind::Value));
    assert_eq!(eval(&c, "A1/B1"), Value::Error(ErrorKind::Div0));
    assert_eq!(eval(&c, "A1&A3"), Value::text("2x"));
    assert_eq!(eval(&c, r#"A3="X""#), Value::Bool(true));
    assert_eq!(eval(&c, "C9=0"), Value::Bool(true));
    assert_eq!(eval(&c, r#"C9="""#), Value::Bool(true));
    assert_eq!(eval(&c, r#"1/3&"""#), Value::text("0.333333333333333"));
    assert_eq!(eval(&c, "(-8)^(1/3)"), Value::Number(-2.0));
    assert_num(&eval(&c, "SUM(A1:A2*2)"), 10.0);
    // Resultado com várias células: não calculada (R14).
    assert_eq!(try_eval(&c, "A1:A2"), None);
    assert_eq!(try_eval(&c, "FOOBAR(1)"), None);
    assert_eq!(try_eval(&c, "NoSuchName"), None);
    assert_eq!(eval(&c, "Sheet9!A1"), Value::Error(ErrorKind::Ref));
}

#[test]
fn general_number_text() {
    use super::eval::general;
    assert_eq!(general(0.1 + 0.2, Locale::En), "0.3");
    assert_eq!(general(1e15, Locale::En), "1E+15");
    assert_eq!(general(123456789012345.0, Locale::En), "123456789012345");
    assert_eq!(general(-1.5, Locale::PtBr), "-1,5");
    assert_eq!(general(1e-10, Locale::En), "1E-10");
    assert_eq!(general(0.0001, Locale::En), "0.0001");
}

#[test]
fn review_cases() {
    let c = ctx(&[("A1", t("abc")), ("A2", t("1,000"))]);
    assert_eq!(eval(&c, "+A1"), Value::text("abc"));
    assert_eq!(eval(&c, "0.1+0.2=0.3"), Value::Bool(true));
    assert_num(&eval(&c, "A2+1"), 1001.0);
    assert_num(&eval(&c, r#""$5"*2"#), 10.0);
    assert_num(&eval(&c, r#""50%"*2"#), 1.0);
    assert_eq!(eval(&c, r#""1,00"+1"#), Value::Error(ErrorKind::Value));
    // Data, hora e parênteses: o Excel converte, o motor ainda não.
    assert_eq!(try_eval(&c, r#""2024-01-31"+1"#), None);
    assert_eq!(try_eval(&c, r#""12:30"*24"#), None);
    assert_eq!(try_eval(&c, r#"ABS("(5)")"#), None);
    assert_eq!(try_eval(&c, "SUM(ROW(A1:A1048576)*COLUMN(A1:XFD1))"), None);
    let pt = crate::formula::functions::testing::Ctx {
        loc: Locale::PtBr,
        ..ctx(&[("A1", t("1.234,5"))])
    };
    assert_num(&eval(&pt, "A1*2"), 2469.0);
}

#[test]
fn nested_chains_count_their_real_height() {
    // Parênteses aninhados com cadeias dentro: a altura soma.
    let mut f = String::from("1");
    for _ in 0..60 {
        f = format!("({}+{})", f, ["1"; 10].join("+"));
    }
    assert!(parse(&f, Locale::En).is_err());
    // Cadeia longa plana também.
    assert!(parse(&vec!["1"; 300].join("+"), Locale::En).is_err());
    assert!(parse(&vec!["1"; 200].join("+"), Locale::En).is_ok());
    let c = ctx(&[]);
    // Moeda de outro idioma: não chuta (R14).
    assert_eq!(try_eval(&c, r#""R$5"+1"#), None);
    assert_eq!(eval(&c, r#""ABC-123"&"""#), Value::text("ABC-123"));
    assert_eq!(eval(&c, r#"IFERROR(--"ABC-123",0)"#), Value::Number(0.0));
}

#[test]
fn month_names_are_not_guessed() {
    let c = ctx(&[]);
    assert_eq!(try_eval(&c, r#""15-Jan-2024"+0"#), None);
    assert_eq!(try_eval(&c, r#""Jan 15, 2024"+0"#), None);
    assert_eq!(try_eval(&c, r#""15 de março"+0"#), None);
    // Palavras que só começam como mês não são datas.
    assert_eq!(eval(&c, r#""Setor 12"*1"#), Value::Error(ErrorKind::Value));
    assert_eq!(eval(&c, r#"IFERROR("Outros 3"+0,0)"#), Value::Number(0.0));
}

#[test]
fn spill_reference_round_trips() {
    // `A2#` (exibição) ↔ `_xlfn.ANCHORARRAY(A2)` (arquivo), spec 45 R14.
    round_trip("SUM(_xlfn.ANCHORARRAY(A2))");
    round_trip("_xlfn._xlws.SORT(_xlfn.ANCHORARRAY(Sheet2!$B$1))");
    let pt = Locale::PtBr;
    assert_eq!(
        display_to_file("SOMA(A2#)", pt).unwrap(),
        "SUM(_xlfn.ANCHORARRAY(A2))"
    );
    assert_eq!(
        display_to_file("CLASSIFICAR('Plan 1'!A2#)", pt).unwrap(),
        "_xlfn._xlws.SORT(_xlfn.ANCHORARRAY('Plan 1'!A2))"
    );
    assert_eq!(
        file_to_display("SUM(_xlfn.ANCHORARRAY(A2))", pt).unwrap(),
        "SOMA(A2#)"
    );
    assert_eq!(
        file_to_display("_xlfn.SEQUENCE(3)", Locale::En).unwrap(),
        "SEQUENCE(3)"
    );
    // Só referência de célula aceita `#`.
    assert!(parse("A1:B2#", Locale::En).is_err());
}
