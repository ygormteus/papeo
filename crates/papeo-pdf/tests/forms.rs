//! Formulários (spec 37, tarefa 5): leitura dos campos, preenchimento com
//! aparência nova e achatar, sobre um arquivo montado em código.

mod common;

use common::{build, obj, stream, Obj};
use papeo_pdf::edit::{self, EditError, FieldValue, Op};
use papeo_pdf::{Document, FieldKind, FormField};

/// Stream de aparência (XObject de formulário) com a caixa `bbox`.
fn form_xobject(n: u32, bbox: &str, content: &str) -> Obj {
    let mut b = format!(
        "<< /Type /XObject /Subtype /Form /BBox [{bbox}] /Length {} >>\nstream\n",
        content.len()
    )
    .into_bytes();
    b.extend_from_slice(content.as_bytes());
    b.extend_from_slice(b"\nendstream");
    (n, b)
}

/// Página 300x400 com um campo de cada tipo.
fn form_pdf(rotate: u32) -> Vec<u8> {
    let w = |n: u32, body: &str| {
        obj(
            n,
            &format!("<< /Type /Annot /Subtype /Widget /P 3 0 R {body} >>"),
        )
    };
    build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R /AcroForm 10 0 R >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                &format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Rotate {rotate} \
                     /Contents 4 0 R /Annots [20 0 R 21 0 R 24 0 R 25 0 R 30 0 R 42 0 R 43 0 R \
                     50 0 R 51 0 R 60 0 R 61 0 R 62 0 R 70 0 R] >>"
                ),
            ),
            stream(4, "0.9 g 0 0 300 400 re f"),
            obj(
                10,
                "<< /Fields [20 0 R 22 0 R 25 0 R 30 0 R 40 0 R 50 0 R 51 0 R 60 0 R 61 0 R 62 0 R] \
                 /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv 11 0 R >> >> /XFA (x) >>",
            ),
            obj(
                11,
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
            ),
            w(
                20,
                "/FT /Tx /T (nome) /Rect [20 340 200 360] /DA (/Helv 12 Tf 0 0 1 rg) /MaxLen 10 \
                 /V (Ana) /MK << /BG [1 1 0.8] /BC [0 0 0] >>",
            ),
            obj(22, "<< /T (pessoa) /Kids [23 0 R] >>"),
            obj(
                23,
                "<< /T (email) /FT /Tx /Ff 4096 /Parent 22 0 R /Kids [21 0 R 24 0 R] >>",
            ),
            w(21, "/Parent 23 0 R /Rect [20 280 200 330]"),
            w(24, "/Parent 23 0 R /Rect [20 230 200 275]"),
            // Outro campo com o mesmo nome completo.
            w(25, "/FT /Tx /T (nome) /Rect [210 340 290 360] /V (Ana)"),
            w(
                30,
                "/FT /Btn /T (aceito) /Rect [20 200 40 220] /V /Off /AS /Off \
                 /AP << /N << /Sim 31 0 R /Off 32 0 R >> >>",
            ),
            form_xobject(31, "0 0 20 20", "0 0 0 rg 2 2 16 16 re f"),
            form_xobject(32, "0 0 20 20", ""),
            obj(
                40,
                "<< /FT /Btn /Ff 49152 /T (cor) /Kids [42 0 R 43 0 R] /V /azul >>",
            ),
            w(
                42,
                "/Parent 40 0 R /Rect [20 160 40 180] /AS /azul /AP << /N << /azul 31 0 R /Off 32 0 R >> >>",
            ),
            w(
                43,
                "/Parent 40 0 R /Rect [60 160 80 180] /AS /Off /AP << /N << /verde 31 0 R /Off 32 0 R >> >>",
            ),
            w(
                50,
                "/FT /Ch /Ff 131072 /T (uf) /Opt [[(SP) (S\\343o Paulo)] [(RJ) (Rio)]] /V (SP) \
                 /Rect [20 120 120 140]",
            ),
            w(
                51,
                "/FT /Ch /Ff 2097152 /T (frutas) /Opt [(maca) (pera) (uva)] /Rect [150 60 250 140]",
            ),
            w(60, "/FT /Tx /T (fixo) /Ff 1 /Rect [20 20 120 40] /V (x)"),
            w(61, "/FT /Btn /Ff 65536 /T (enviar) /Rect [200 20 280 40]"),
            // Escondido: não vira controle.
            w(62, "/FT /Tx /T (oculto) /F 2 /Rect [200 200 280 220]"),
            obj(
                70,
                "<< /Type /Annot /Subtype /Text /Rect [250 250 270 270] /Contents (nota) >>",
            ),
        ],
        "",
    )
}

fn open(bytes: Vec<u8>) -> Document {
    Document::open(bytes).expect("abre")
}

fn field<'a>(fields: &'a [FormField], name: &str) -> &'a FormField {
    fields
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("campo {name}"))
}

fn set(name: &str, value: FieldValue) -> Op {
    Op::SetField {
        name: name.into(),
        value,
    }
}

fn text(t: &str) -> FieldValue {
    FieldValue::Text { text: t.into() }
}

fn lo(bytes: &[u8]) -> lopdf::Document {
    lopdf::Document::load_mem(bytes).unwrap()
}

fn dict(doc: &lopdf::Document, n: u32) -> lopdf::Dictionary {
    doc.get_dictionary((n, 0)).unwrap().clone()
}

/// Conteúdo (descomprimido) da aparência normal do widget `n`.
fn appearance(doc: &lopdf::Document, n: u32) -> String {
    let ap = dict(doc, n);
    let id = ap
        .get(b"AP")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"N")
        .unwrap()
        .as_reference()
        .unwrap();
    let s = doc.get_object(id).unwrap().as_stream().unwrap();
    String::from_utf8_lossy(
        &s.decompressed_content()
            .unwrap_or_else(|_| s.content.clone()),
    )
    .into_owned()
}

fn same_pixels(a: &Document, b: &Document) -> usize {
    let (ra, rb) = (a.render(0, 1.0).unwrap(), b.render(0, 1.0).unwrap());
    ra.rgba
        .chunks(4)
        .zip(rb.rgba.chunks(4))
        .filter(|(x, y)| x != y)
        .count()
}

#[test]
fn reads_each_kind_in_tab_order_with_inherited_attributes() {
    let doc = open(form_pdf(0));
    let fields = doc.fields(0).unwrap();
    let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    // Ordem da `/Annots`; o botão de ação e o escondido ficam fora.
    assert_eq!(
        names,
        [
            "nome",
            "pessoa.email",
            "aceito",
            "cor",
            "uf",
            "frutas",
            "fixo"
        ]
    );
    let nome = field(&fields, "nome");
    assert_eq!(nome.kind, FieldKind::Text);
    assert_eq!(nome.text, "Ana");
    assert_eq!(nome.max_len, Some(10));
    assert_eq!(nome.size, 12.0);
    // Dois campos com o mesmo nome: um controle com dois widgets.
    assert_eq!(nome.widgets.len(), 2);
    assert_eq!(nome.widgets[0].rect, [20.0, 40.0, 200.0, 60.0]);
    assert_eq!(nome.widgets[0].index, 0);
    assert_eq!(nome.widgets[1].index, 3);

    let email = field(&fields, "pessoa.email");
    assert!(email.multiline);
    assert_eq!(email.widgets.len(), 2);
    assert_eq!(email.size, 0.0, "corpo automático do /DA do formulário");

    let aceito = field(&fields, "aceito");
    assert_eq!(aceito.kind, FieldKind::Check);
    assert_eq!(aceito.state, None);
    assert_eq!(aceito.widgets[0].on.as_deref(), Some("Sim"));

    let cor = field(&fields, "cor");
    assert_eq!(cor.kind, FieldKind::Radio);
    assert!(cor.no_toggle_off);
    assert_eq!(cor.state.as_deref(), Some("azul"));
    let ons: Vec<_> = cor.widgets.iter().map(|w| w.on.as_deref()).collect();
    assert_eq!(ons, [Some("azul"), Some("verde")]);

    let uf = field(&fields, "uf");
    assert_eq!(uf.kind, FieldKind::Combo);
    assert_eq!(uf.text, "SP");
    assert_eq!(uf.options[0].value, "SP");
    assert_eq!(uf.options[0].label, "São Paulo");

    let frutas = field(&fields, "frutas");
    assert_eq!(frutas.kind, FieldKind::List);
    assert!(frutas.multi_select);
    assert!(frutas.values.is_empty());
    assert_eq!(frutas.options.len(), 3);

    assert!(field(&fields, "fixo").read_only);
}

#[test]
fn widget_rect_follows_page_rotation() {
    let doc = open(form_pdf(90));
    let fields = doc.fields(0).unwrap();
    // Página 300x400 girada 90°: tela 400x300, (x, y) do PDF → (y, x).
    assert_eq!(
        field(&fields, "nome").widgets[0].rect,
        [340.0, 20.0, 360.0, 200.0]
    );
}

#[test]
fn filling_text_updates_every_field_with_the_name_and_draws_it() {
    let doc = open(form_pdf(0));
    let out = edit::build(&doc, &[set("nome", text("Bruno"))]).unwrap();
    // Incremental: o original fica intacto no começo.
    assert_eq!(&out[..doc.bytes().len()], doc.bytes());
    let lo = lo(&out);
    for n in [20, 25] {
        assert_eq!(dict(&lo, n).get(b"V").unwrap().as_str().unwrap(), b"Bruno");
        let ap = appearance(&lo, n);
        assert!(ap.contains("(Bruno) Tj"), "{ap}");
        assert!(ap.contains("/Tx BMC"));
    }
    // Corpo e cor do /DA, fundo e borda do /MK.
    let ap = appearance(&lo, 20);
    assert!(ap.contains("/PapeoHelv 12 Tf 0 0 1 rg"), "{ap}");
    assert!(ap.contains("1 1 0.8 rg"), "{ap}");
    assert!(ap.contains("0 0 0 RG"), "{ap}");
    // O XFA sai (formulário híbrido mostraria o valor antigo).
    assert!(!dict(&lo, 10).has(b"XFA"));

    let edited = open(out);
    assert_eq!(field(&edited.fields(0).unwrap(), "nome").text, "Bruno");
    // A aparência nova aparece no desenho da página.
    assert!(same_pixels(&doc, &edited) > 50);
}

#[test]
fn multiline_text_keeps_line_breaks_and_fills_every_widget() {
    let doc = open(form_pdf(0));
    let out = edit::build(&doc, &[set("pessoa.email", text("linha um\nlinha dois"))]).unwrap();
    let lo = lo(&out);
    assert!(dict(&lo, 23).has(b"V"));
    for n in [21, 24] {
        let ap = appearance(&lo, n);
        assert!(
            ap.contains("(linha um) Tj") && ap.contains("(linha dois) Tj"),
            "{ap}"
        );
    }
    let edited = open(out);
    assert_eq!(
        field(&edited.fields(0).unwrap(), "pessoa.email").text,
        "linha um\nlinha dois"
    );
}

#[test]
fn check_box_and_radio_switch_appearance_states() {
    let doc = open(form_pdf(0));
    let on = |s: &str| FieldValue::State {
        state: Some(s.into()),
    };
    let out = edit::build(&doc, &[set("aceito", on("Sim")), set("cor", on("verde"))]).unwrap();
    let d = lo(&out);
    assert_eq!(dict(&d, 30).get(b"AS").unwrap().as_name().unwrap(), b"Sim");
    assert_eq!(dict(&d, 30).get(b"V").unwrap().as_name().unwrap(), b"Sim");
    assert_eq!(dict(&d, 40).get(b"V").unwrap().as_name().unwrap(), b"verde");
    assert_eq!(dict(&d, 42).get(b"AS").unwrap().as_name().unwrap(), b"Off");
    assert_eq!(
        dict(&d, 43).get(b"AS").unwrap().as_name().unwrap(),
        b"verde"
    );
    let edited = open(out);
    let fields = edited.fields(0).unwrap();
    assert_eq!(field(&fields, "aceito").state.as_deref(), Some("Sim"));
    assert_eq!(field(&fields, "cor").state.as_deref(), Some("verde"));
    assert!(same_pixels(&doc, &edited) > 50);

    // Desligar a caixa.
    let out = edit::build(
        &doc,
        &[
            set("aceito", on("Sim")),
            set("aceito", FieldValue::State { state: None }),
        ],
    )
    .unwrap();
    assert_eq!(
        dict(&lo(&out), 30).get(b"AS").unwrap().as_name().unwrap(),
        b"Off"
    );
}

#[test]
fn choices_write_value_indexes_and_shown_label() {
    let doc = open(form_pdf(0));
    let choice = |v: &[&str]| FieldValue::Choice {
        values: v.iter().map(|s| s.to_string()).collect(),
    };
    let out = edit::build(
        &doc,
        &[
            set("uf", choice(&["RJ"])),
            set("frutas", choice(&["pera", "uva"])),
        ],
    )
    .unwrap();
    let lo = lo(&out);
    assert_eq!(dict(&lo, 50).get(b"V").unwrap().as_str().unwrap(), b"RJ");
    assert!(appearance(&lo, 50).contains("(Rio) Tj"));
    let frutas = dict(&lo, 51);
    assert_eq!(frutas.get(b"V").unwrap().as_array().unwrap().len(), 2);
    let idx: Vec<i64> = frutas
        .get(b"I")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o.as_i64().unwrap())
        .collect();
    assert_eq!(idx, [1, 2]);
    let ap = appearance(&lo, 51);
    assert!(
        ap.contains("(maca) Tj") && ap.contains("0.6 0.75 0.85 rg"),
        "{ap}"
    );
    let edited = open(out);
    let fields = edited.fields(0).unwrap();
    assert_eq!(field(&fields, "uf").text, "RJ");
    assert_eq!(field(&fields, "frutas").values, ["pera", "uva"]);
}

#[test]
fn refuses_what_the_field_does_not_allow() {
    let doc = open(form_pdf(0));
    let state = |s: Option<&str>| FieldValue::State {
        state: s.map(str::to_string),
    };
    let choice = |v: &[&str]| FieldValue::Choice {
        values: v.iter().map(|s| s.to_string()).collect(),
    };
    let cases = [
        (set("nome", text("12345678901")), "maior que /MaxLen"),
        (set("nome", text("a\nb")), "quebra em campo de uma linha"),
        (set("fixo", text("y")), "somente leitura"),
        (set("nada", text("y")), "inexistente"),
        (set("nome", text("日本")), "fora do WinAnsi"),
        (set("aceito", state(Some("Talvez"))), "estado inexistente"),
        (set("cor", state(None)), "opção que não desliga"),
        (set("uf", choice(&["MG"])), "fora da lista"),
        (set("uf", choice(&["SP", "RJ"])), "duas na suspensa"),
        (set("nome", state(Some("Sim"))), "tipo trocado"),
        (set("enviar", state(Some("x"))), "botão de ação"),
        (set("", text("y")), "nome vazio"),
    ];
    for (op, why) in cases {
        let r = edit::build(&doc, std::slice::from_ref(&op));
        assert!(r.is_err(), "{why}: {op:?}");
    }
    assert_eq!(
        edit::build(&doc, &[set("fixo", text("y"))]),
        Err(EditError::ReadOnly)
    );
    assert_eq!(
        edit::build(&doc, &[set("nada", text("y"))]),
        Err(EditError::FieldNotFound)
    );
    assert_eq!(
        edit::build(&doc, &[set("nome", text("日"))]),
        Err(EditError::Charset('日'))
    );
}

#[test]
fn flatten_draws_the_same_and_removes_the_form() {
    let doc = open(form_pdf(0));
    let filled = open(edit::build(&doc, &[set("nome", text("Bruno"))]).unwrap());
    let flat_bytes = edit::flatten(&filled).unwrap();
    let flat = open(flat_bytes.clone());
    assert!(flat.fields(0).unwrap().is_empty());
    let lo = lo(&flat_bytes);
    let catalog = lo.catalog().unwrap();
    assert!(!catalog.has(b"AcroForm"));
    // Só a nota sobra na página.
    let page = lo.get_dictionary(*lo.get_pages().get(&1).unwrap()).unwrap();
    assert_eq!(page.get(b"Annots").unwrap().as_array().unwrap().len(), 1);
    // O campo que já tinha aparência sai desenhado igual (os sem
    // aparência ganham uma, ver o teste abaixo).
    assert_eq!(diff_in(&filled, &flat, [20, 40, 200, 60]), 0);
    assert!(diff_in(&doc, &flat, [20, 40, 200, 60]) > 30);
}

/// Pixels diferentes dentro de `[x0, y0, x1, y1]` (tela, escala 1).
fn diff_in(a: &Document, b: &Document, r: [u32; 4]) -> usize {
    let (ra, rb) = (a.render(0, 1.0).unwrap(), b.render(0, 1.0).unwrap());
    let mut n = 0;
    for y in r[1]..r[3] {
        for x in r[0]..r[2] {
            let i = ((y * ra.width + x) * 4) as usize;
            if ra.rgba[i..i + 4] != rb.rgba[i..i + 4] {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn flatten_on_a_rotated_page_draws_the_same() {
    let doc = open(form_pdf(90));
    let filled = open(edit::build(&doc, &[set("nome", text("Bruno"))]).unwrap());
    let flat = open(edit::flatten(&filled).unwrap());
    // `nome` na tela da página girada: x 340..360, y 20..200.
    assert_eq!(diff_in(&filled, &flat, [340, 20, 360, 200]), 0);
    assert!(diff_in(&doc, &flat, [340, 20, 360, 200]) > 30);
}

#[test]
fn flatten_draws_values_of_fields_without_appearance() {
    // `nome` tem `/V (Ana)` e nenhuma `/AP`: a cópia achatada mostra o valor.
    let doc = open(form_pdf(0));
    let flat_bytes = edit::flatten(&doc).unwrap();
    let flat = open(flat_bytes.clone());
    let r = flat.render(0, 1.0).unwrap();
    let o = doc.render(0, 1.0).unwrap();
    // Área do widget de `nome` na tela: x 20..200, y 40..60.
    let mut diff = 0;
    for y in 40..60u32 {
        for x in 20..200u32 {
            let i = ((y * r.width + x) * 4) as usize;
            if r.rgba[i..i + 4] != o.rgba[i..i + 4] {
                diff += 1;
            }
        }
    }
    assert!(diff > 30, "valor sem aparência não foi desenhado ({diff})");
    let lo = lo(&flat_bytes);
    // A aparência gerada para o achatado usa recursos próprios.
    let page = lo.get_dictionary(*lo.get_pages().get(&1).unwrap()).unwrap();
    let xobjects = page
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"XObject")
        .unwrap()
        .as_dict()
        .unwrap();
    for (_, r) in xobjects.iter() {
        let s = lo
            .get_object(r.as_reference().unwrap())
            .unwrap()
            .as_stream()
            .unwrap();
        assert!(s.dict.has(b"Resources"));
    }
}

#[test]
fn flatten_moves_the_form_resources_into_appearances_without_their_own() {
    let ap = "BT /Helv 10 Tf 2 5 Td (Oi) Tj ET";
    let pdf = build(
        &[
            obj(
                1,
                "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] \
                 /DR << /Font << /Helv 6 0 R >> >> >> >>",
            ),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R] >>",
            ),
            obj(
                4,
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (a) /V (Oi) /Rect [10 10 110 30] \
                 /AP << /N 5 0 R >> >>",
            ),
            form_xobject(5, "0 0 100 20", ap),
            obj(
                6,
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
            ),
        ],
        "",
    );
    let flat = lo(&edit::flatten(&open(pdf)).unwrap());
    let s = flat.get_object((5, 0)).unwrap().as_stream().unwrap();
    // Um objeto só, referenciado por todas as aparências sem recursos.
    let id = s.dict.get(b"Resources").unwrap().as_reference().unwrap();
    let res = flat.get_dictionary(id).unwrap();
    assert!(res.get(b"Font").unwrap().as_dict().unwrap().has(b"Helv"));
}

/// Dois campos com o mesmo nome, o segundo com atributos mais estritos.
fn twin_pdf(second: &str) -> Vec<u8> {
    build(
        &[
            obj(
                1,
                "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 5 0 R] >> >>",
            ),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R 5 0 R] >>",
            ),
            obj(
                4,
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (x) /Rect [10 10 110 30] >>",
            ),
            obj(
                5,
                &format!(
                    "<< /Type /Annot /Subtype /Widget /FT /Tx /T (x) /Rect [10 50 110 70] {second} >>"
                ),
            ),
        ],
        "",
    )
}

#[test]
fn every_field_with_the_name_limits_the_value() {
    let ro = open(twin_pdf("/Ff 1"));
    assert_eq!(
        edit::build(&ro, &[set("x", text("a"))]),
        Err(EditError::ReadOnly)
    );
    let short = open(twin_pdf("/MaxLen 2"));
    assert!(edit::build(&short, &[set("x", text("abc"))]).is_err());
    assert!(edit::build(&short, &[set("x", text("ab"))]).is_ok());
}

#[test]
fn only_the_last_value_of_a_field_is_built() {
    let doc = open(form_pdf(0));
    let once = edit::build(&doc, &[set("nome", text("Bruno"))]).unwrap();
    let twice = edit::build(
        &doc,
        &[set("nome", text("Carla")), set("nome", text("Bruno"))],
    )
    .unwrap();
    assert_eq!(once.len(), twice.len());
    assert!(appearance(&lo(&twice), 20).contains("(Bruno) Tj"));
}

#[test]
fn need_appearances_keeps_an_existing_appearance_the_font_cannot_redraw() {
    let ap = "0 0 1 rg 0 0 100 20 re f";
    let pdf = build(
        &[
            obj(
                1,
                "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 6 0 R]                  /NeedAppearances true >> >>",
            ),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R 6 0 R] >>",
            ),
            // Valor fora do WinAnsi (grego) com aparência própria: fica.
            obj(
                4,
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (a) /V <FEFF03B103B2>                  /Rect [10 10 110 30] /AP << /N 5 0 R >> >>",
            ),
            form_xobject(5, "0 0 100 20", ap),
            // Valor latino com aparência: refeita (`/NeedAppearances`).
            obj(
                6,
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (b) /V (novo)                  /Rect [10 50 110 70] /AP << /N 5 0 R >> >>",
            ),
        ],
        "",
    );
    let doc = open(pdf);
    let flat_bytes = edit::flatten(&doc).unwrap();
    let flat = lo(&flat_bytes);
    let page = flat
        .get_dictionary(*flat.get_pages().get(&1).unwrap())
        .unwrap();
    let xobjects = page
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"XObject")
        .unwrap()
        .as_dict()
        .unwrap();
    let ids: Vec<_> = xobjects
        .iter()
        .map(|(_, r)| r.as_reference().unwrap())
        .collect();
    assert_eq!(ids.len(), 2);
    assert!(
        ids.contains(&(5, 0)),
        "a aparência grega original foi trocada"
    );
    let other = ids.iter().find(|id| **id != (5, 0)).unwrap();
    let s = flat.get_object(*other).unwrap().as_stream().unwrap();
    let text = String::from_utf8_lossy(
        &s.decompressed_content()
            .unwrap_or_else(|_| s.content.clone()),
    )
    .into_owned();
    assert!(text.contains("(novo) Tj"), "{text}");
}
