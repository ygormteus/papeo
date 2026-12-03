//! PDF protegido por senha (spec 46, tarefas 2 e 4): abrir com a senha de
//! abertura ou de dono, senha errada, proteção não suportada, senhas com
//! acento e as permissões do `/P`.

mod common;

use common::{build, encrypt, many_pages, obj, sample, Alg, ALGS};
use lopdf::Permissions as P;
use papeo_pdf::edit::{self, AnnotKind, Annotation, EditError, FieldValue, Op, Point, Rect, Rgb};
use papeo_pdf::{Document, Error, Password, Perm, Query};
use std::sync::atomic::AtomicBool;

fn pw(s: &str) -> Password {
    Password::from(s)
}

fn words(doc: &Document, page: usize) -> String {
    doc.text(page).unwrap().plain_text()
}

/// Só imprimir: sem copiar, anotar, preencher, modificar nem montar.
fn print_only() -> P {
    P::PRINTABLE | P::COPYABLE_FOR_ACCESSIBILITY
}

#[test]
fn opens_with_user_password_for_each_algorithm() {
    let plain = sample();
    for alg in ALGS {
        let pdf = encrypt(&plain, alg, "abrir", "dono", print_only());
        // Sem senha: pede (R1).
        assert_eq!(
            Document::open(pdf.clone()).err(),
            Some(Error::Encrypted),
            "{alg:?}"
        );
        // Senha de abertura: lê, como usuário (R2).
        let doc = Document::open_with_password(pdf.clone(), &pw("abrir")).expect("abre");
        assert_eq!(doc.page_count(), 3);
        assert!(words(&doc, 0).contains("Hello World"), "{alg:?}");
        let p = doc.protection().expect("protegido");
        assert_eq!(p.algorithm, alg.name());
        assert!(!p.owner && p.user_password);
        // A busca reabre o documento com a mesma senha.
        let mut hits = 0;
        doc.find_all("mundo", &AtomicBool::new(false), |_, h| hits += h.len());
        assert_eq!(hits, 1, "{alg:?}");
        // A gravação parte dos bytes cifrados.
        assert_eq!(doc.bytes(), pdf.as_slice());
        // Senha de dono também abre, com tudo liberado (R9), inclusive nas
        // revisões 2 a 4 (o hayro sozinho só aceita a de usuário).
        let owner = Document::open_with_password(pdf.clone(), &pw("dono")).expect("dono abre");
        assert!(owner.protection().unwrap().owner, "{alg:?}");
        assert!(words(&owner, 0).contains("Hello World"), "{alg:?}");
        // `reopen` mantém a senha.
        assert!(owner.reopen(pdf).unwrap().protection().unwrap().owner);
    }
}

#[test]
fn wrong_password_is_reported() {
    for alg in ALGS {
        let pdf = encrypt(&sample(), alg, "abrir", "dono", P::all());
        assert_eq!(
            Document::open_with_password(pdf.clone(), &pw("errada")).err(),
            Some(Error::WrongPassword),
            "{alg:?}"
        );
        // O erro nunca leva a senha.
        assert!(!Error::WrongPassword.to_string().contains("errada"));
    }
    // Senha num PDF sem proteção: abre como sempre.
    let doc = Document::open_with_password(sample(), &pw("qualquer")).unwrap();
    assert!(doc.protection().is_none());
}

#[test]
fn owner_only_pdf_opens_without_asking() {
    // R5: senha só de dono abre sem pedir, como usuário (permissões valem).
    for alg in ALGS {
        let pdf = encrypt(&sample(), alg, "", "dono", print_only());
        let doc = Document::open(pdf.clone()).expect("abre sem senha");
        let p = doc.protection().unwrap();
        assert!(!p.owner && !p.user_password, "{alg:?}");
        assert!(!doc.allows(Perm::Copy));
        let owner = Document::open_with_password(pdf, &pw("dono")).unwrap();
        assert!(owner.protection().unwrap().owner);
    }
    // O do qpdf (AES-128) da spec 37.
    let qpdf = include_bytes!("fixtures/owner-password.pdf").to_vec();
    let doc = Document::open(qpdf).expect("abre sem senha");
    assert_eq!(doc.protection().unwrap().algorithm, "aes-128");
}

#[test]
fn unsupported_filter_is_not_corrupt() {
    let zeros = "0".repeat(64);
    let objects = [
        obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
        obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        obj(3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>"),
    ];
    let id = "/ID [<00000000000000000000000000000000> <00000000000000000000000000000000>]";
    // Certificado (chave pública): outro filtro.
    let cert = build(
        &objects,
        &format!(
            "/Encrypt << /Filter /Adobe.PubSec /V 4 /R 4 /O <{zeros}> /U <{zeros}> /P -4 >> {id}"
        ),
    );
    assert_eq!(
        Document::open(cert.clone()).err(),
        Some(Error::EncryptedUnsupported)
    );
    assert_eq!(
        Document::open_with_password(cert, &pw("x")).err(),
        Some(Error::EncryptedUnsupported)
    );
    // Versão que não existe no padrão.
    let v3 = build(
        &objects,
        &format!("/Encrypt << /Filter /Standard /V 3 /R 3 /O <{zeros}> /U <{zeros}> /P -4 >> {id}"),
    );
    assert_eq!(Document::open(v3).err(), Some(Error::EncryptedUnsupported));
}

#[test]
fn latin1_and_utf8_passwords() {
    // Revisões 2 a 4: Latin-1 (R7). "sênha" não é UTF-8 em Latin-1: o
    // hayro recebe uma cópia decifrada, a gravação parte do cifrado.
    for alg in [Alg::Rc4_128, Alg::Aes128] {
        let pdf = encrypt(&sample(), alg, "sênha", "dôno", P::all());
        let doc = Document::open_with_password(pdf.clone(), &pw("sênha")).expect("abre");
        assert!(words(&doc, 0).contains("Hello World"), "{alg:?}");
        assert_eq!(doc.bytes(), pdf.as_slice());
        let mut hits = 0;
        doc.find_all("mundo", &AtomicBool::new(false), |_, h| hits += h.len());
        assert_eq!(hits, 1);
        let owner = Document::open_with_password(pdf.clone(), &pw("dôno")).expect("dono");
        assert!(owner.protection().unwrap().owner);
        assert_eq!(
            Document::open_with_password(pdf, &pw("senha")).err(),
            Some(Error::WrongPassword)
        );
    }
    // Revisão 6: UTF-8 com a normalização do PDF 2.0 (forma composta e
    // decomposta são a mesma senha).
    let pdf = encrypt(&sample(), Alg::Aes256, "Ångström", "dôno", P::all());
    for typed in ["Ångström", "A\u{30a}ngstro\u{308}m"] {
        let doc = Document::open_with_password(pdf.clone(), &pw(typed)).expect("abre");
        assert!(words(&doc, 0).contains("Hello World"));
    }
}

const RED: Rgb = Rgb {
    r: 0.9,
    g: 0.1,
    b: 0.1,
};

fn note() -> Op {
    Op::AddAnnotation {
        page: 0,
        annotation: Annotation {
            kind: AnnotKind::Note {
                at: Point { x: 10.0, y: 10.0 },
                text: "oi".into(),
            },
            color: RED,
            author: None,
        },
    }
}

fn cover() -> Op {
    Op::Cover {
        page: 0,
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
        },
        color: RED,
    }
}

#[test]
fn permissions_map_to_tools() {
    // Anotar liberado; modificar, montar e copiar não (R8).
    let pdf = encrypt(
        &many_pages(2),
        Alg::Aes256,
        "abrir",
        "dono",
        P::PRINTABLE | P::ANNOTABLE | P::COPYABLE_FOR_ACCESSIBILITY,
    );
    let doc = Document::open_with_password(pdf, &pw("abrir")).unwrap();
    assert!(doc.allows(Perm::Print) && doc.allows(Perm::Annotate) && doc.allows(Perm::Fill));
    assert!(!doc.allows(Perm::Copy) && !doc.allows(Perm::Modify) && !doc.allows(Perm::Assemble));
    assert!(edit::build(&doc, &[note()]).is_ok());
    assert_eq!(
        edit::build(&doc, &[cover()]).unwrap_err(),
        EditError::Permission(Perm::Modify)
    );
    assert_eq!(
        edit::validate(&doc, &[Op::DeletePages { pages: vec![0] }]).unwrap_err(),
        EditError::Permission(Perm::Assemble)
    );
    assert_eq!(
        edit::extract(&doc, &[0]).unwrap_err(),
        EditError::Permission(Perm::Assemble)
    );
    assert_eq!(
        edit::flatten(&doc).unwrap_err(),
        EditError::Permission(Perm::Modify)
    );
    // Preencher sem anotar: só os campos.
    let fill = encrypt(&many_pages(1), Alg::Aes128, "abrir", "dono", P::FILLABLE);
    let doc = Document::open_with_password(fill, &pw("abrir")).unwrap();
    assert!(doc.allows(Perm::Fill) && !doc.allows(Perm::Annotate));
    assert_eq!(
        edit::validate(
            &doc,
            &[Op::SetField {
                name: "x".into(),
                value: FieldValue::Text { text: "y".into() }
            }]
        )
        .err(),
        None
    );
    assert_eq!(
        edit::validate(&doc, &[note()]).unwrap_err(),
        EditError::Permission(Perm::Annotate)
    );
}

#[test]
fn owner_password_unlocks_everything() {
    let pdf = encrypt(&many_pages(2), Alg::Rc4_128, "abrir", "dono", P::empty());
    let user = Document::open_with_password(pdf.clone(), &pw("abrir")).unwrap();
    for perm in [
        Perm::Print,
        Perm::Copy,
        Perm::Annotate,
        Perm::Fill,
        Perm::Modify,
        Perm::Assemble,
    ] {
        assert!(!user.allows(perm), "{perm:?}");
    }
    let owner = Document::open_with_password(pdf, &pw("dono")).unwrap();
    for perm in [
        Perm::Print,
        Perm::Copy,
        Perm::Annotate,
        Perm::Fill,
        Perm::Modify,
        Perm::Assemble,
    ] {
        assert!(owner.allows(perm), "{perm:?}");
    }
    assert!(edit::build(&owner, &[cover(), Op::DeletePages { pages: vec![1] }]).is_ok());
    let _ = Query::new("x");
}

/// `startxref` apontando para o lugar errado (B1 da revisão): a leitura
/// barata não acha o `/Encrypt`, mas o PDF continua pedindo a senha (o
/// `hayro` sozinho diria "corrompido"), abre com ela e não sai como "sem
/// proteção".
#[test]
fn wrong_startxref_still_finds_the_encryption() {
    fn break_startxref(pdf: &[u8]) -> Vec<u8> {
        let at = pdf
            .windows(9)
            .rposition(|w| w == b"startxref")
            .expect("startxref");
        let mut out = pdf[..at].to_vec();
        out.extend_from_slice(
            b"startxref
9
%%EOF
",
        );
        out
    }
    for alg in ALGS {
        let pdf = break_startxref(&encrypt(&sample(), alg, "abrir", "dono", print_only()));
        assert_eq!(
            Document::open(pdf.clone()).err(),
            Some(Error::Encrypted),
            "{alg:?}"
        );
        let doc = Document::open_with_password(pdf.clone(), &pw("abrir")).expect("abre");
        let p = doc.protection().expect("protegido");
        assert!(!p.owner && p.user_password, "{alg:?}");
        assert!(words(&doc, 0).contains("Hello World"), "{alg:?}");
        assert_eq!(
            Document::open_with_password(pdf, &pw("errada")).err(),
            Some(Error::WrongPassword)
        );
        // Só senha de dono: abre sem pedir, com as permissões do `/P`.
        let owner_only = break_startxref(&encrypt(&sample(), alg, "", "dono", print_only()));
        let doc = Document::open(owner_only).expect("abre sem senha");
        let p = doc.protection().expect("protegido");
        assert!(!p.owner && !p.permissions.copy, "{alg:?}");
    }
}
