//! Editar e salvar PDF cifrado (spec 46, tarefas 5 e 6): a proteção
//! original se mantém (incremental e reescrita), a releitura usa a senha, e
//! a cópia pode manter, tirar ou ganhar proteção AES-256.

mod common;

use common::{build, encrypt, many_pages, obj, sample, stream, Alg, ALGS};
use lopdf::Permissions as P;
use papeo_pdf::edit::{self, AnnotKind, Annotation, EditError, Op, Point, Protect, Rect, Rgb};
use papeo_pdf::{Document, Error, Password, Permissions};

const RED: Rgb = Rgb {
    r: 0.9,
    g: 0.1,
    b: 0.1,
};

fn pw(s: &str) -> Password {
    Password::from(s)
}

fn note(page: usize) -> Op {
    Op::AddAnnotation {
        page,
        annotation: Annotation {
            kind: AnnotKind::Note {
                at: Point { x: 20.0, y: 20.0 },
                text: "nota cifrada".into(),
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
            w: 20.0,
            h: 20.0,
        },
        color: RED,
    }
}

/// `/P` do arquivo, lido pelo `lopdf` sem decifrar.
fn p_of(bytes: &[u8]) -> i64 {
    let d = lopdf::Document::load_mem(bytes).unwrap();
    let dict = match d.get_encrypted() {
        Ok(dict) => dict.clone(),
        Err(_) => d.encryption_state.as_ref().unwrap().encode().unwrap(),
    };
    dict.get(b"P").unwrap().as_i64().unwrap()
}

#[test]
fn incremental_keeps_the_prefix_and_reopens_with_the_password() {
    for alg in ALGS {
        let pdf = encrypt(&sample(), alg, "abrir", "dono", P::all());
        let doc = Document::open_with_password(pdf.clone(), &pw("abrir")).unwrap();
        let out = edit::build(&doc, &[note(0), cover()]).expect("monta");
        // R11: os bytes originais ficam iguais; o resto vai cifrado.
        assert!(out.starts_with(&pdf), "{alg:?}");
        assert!(!out[pdf.len()..].windows(12).any(|w| w == b"nota cifrada"));
        assert_eq!(Document::open(out.clone()).err(), Some(Error::Encrypted));
        for password in ["abrir", "dono"] {
            let again = Document::open_with_password(out.clone(), &pw(password)).unwrap();
            assert_eq!(again.protection().unwrap().algorithm, alg.name());
            let annots = again.annotations(0).unwrap();
            assert!(annots.iter().any(|a| a.text == "nota cifrada"), "{alg:?}");
        }
        assert_eq!(p_of(&out), p_of(&pdf));
    }
}

#[test]
fn page_rewrite_keeps_both_passwords_and_permissions() {
    // Aberto só com a senha de abertura: a reescrita reaproveita a chave e
    // o `/O` do arquivo (spike), então a senha de dono continua valendo.
    let perms = P::PRINTABLE | P::ASSEMBLABLE | P::MODIFIABLE | P::COPYABLE_FOR_ACCESSIBILITY;
    for alg in ALGS {
        let pdf = encrypt(&many_pages(3), alg, "abrir", "dono", perms);
        let doc = Document::open_with_password(pdf.clone(), &pw("abrir")).unwrap();
        let out = edit::build(
            &doc,
            &[
                Op::DeletePages { pages: vec![1] },
                Op::RotatePages {
                    pages: vec![0],
                    quarters: 1,
                },
            ],
        )
        .expect("reescreve");
        let user = Document::open_with_password(out.clone(), &pw("abrir")).unwrap();
        assert_eq!(user.page_count(), 2);
        assert!(user.text(1).unwrap().plain_text().contains("fimdapagina2"));
        assert!(!user.protection().unwrap().owner);
        let owner = Document::open_with_password(out.clone(), &pw("dono")).unwrap();
        assert!(owner.protection().unwrap().owner, "{alg:?}");
        assert_eq!(p_of(&out), p_of(&pdf), "{alg:?}");
        assert_eq!(Document::open(out).err(), Some(Error::Encrypted));
    }
}

#[test]
fn refuses_to_save_when_the_protection_cannot_be_kept() {
    // `/Encrypt` direto no trailer: o hayro decifra, o `lopdf` não. Gravar
    // sairia sem proteção, então a edição é recusada (R12) e nada sai.
    let pdf = encrypt(&sample(), Alg::Aes128, "abrir", "dono", P::all());
    let lop = lopdf::Document::load_mem(&pdf).unwrap();
    let id = lop.trailer.get(b"Encrypt").unwrap().as_reference().unwrap();
    let start = pdf
        .windows(7)
        .rposition(|w| w == b"trailer")
        .expect("trailer clássico");
    let reference = format!("/Encrypt {} {} R", id.0, id.1).into_bytes();
    let tail = &pdf[start..];
    let ref_at = tail
        .windows(reference.len())
        .position(|w| w == reference.as_slice())
        .expect("referência no trailer");
    // O dicionário do objeto, copiado byte a byte para dentro do trailer
    // (o trailer vem depois da tabela: os deslocamentos não mudam).
    let head = format!("{} {} obj", id.0, id.1).into_bytes();
    let at = pdf
        .windows(head.len())
        .position(|w| w == head.as_slice())
        .unwrap();
    let body_start = at + pdf[at..].windows(2).position(|w| w == b"<<").unwrap();
    let body_end = at + pdf[at..].windows(6).position(|w| w == b"endobj").unwrap();
    let mut changed = pdf[..start + ref_at].to_vec();
    changed.extend_from_slice(b"/Encrypt ");
    changed.extend_from_slice(&pdf[body_start..body_end]);
    changed.extend_from_slice(&tail[ref_at + reference.len()..]);
    let doc = Document::open_with_password(changed, &pw("abrir")).expect("o leitor abre");
    assert_eq!(
        edit::build(&doc, &[note(0)]).unwrap_err(),
        EditError::Unsupported
    );
}

#[test]
fn signed_and_encrypted_keeps_the_signed_revision() {
    // R21: a atualização incremental deixa a revisão assinada com os mesmos
    // bytes; o `/Contents` da assinatura nunca é cifrado nem refeito.
    let signed = build(
        &[
            obj(1, "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] /SigFlags 3 >> >>"),
            obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Annots [5 0 R] >>",
            ),
            stream(4, "0 0 1 rg 10 10 50 50 re f"),
            obj(
                5,
                "<< /Type /Annot /Subtype /Widget /FT /Sig /T (assinatura) /Rect [0 0 0 0] /P 3 0 R /V 6 0 R >>",
            ),
            obj(
                6,
                "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
                 /ByteRange [0 10 20 30] /Contents <ABABABABABABABABABABABABABABABAB> >>",
            ),
        ],
        "",
    );
    let pdf = encrypt(&signed, Alg::Aes256, "abrir", "dono", P::all());
    assert!(pdf
        .windows(32)
        .any(|w| w.eq_ignore_ascii_case(b"abababababababababababababababab")));
    let doc = Document::open_with_password(pdf.clone(), &pw("abrir")).unwrap();
    assert!(doc.is_signed());
    let out = edit::build(&doc, &[note(0)]).unwrap();
    assert!(out.starts_with(&pdf));
    let again = Document::open_with_password(out, &pw("abrir")).unwrap();
    assert!(again.is_signed());
}

#[test]
fn new_protection_is_aes256_revision_6_with_the_permissions() {
    let plain = Document::open(many_pages(2)).unwrap();
    let permissions = Permissions {
        print: true,
        print_high: false,
        copy: false,
        annotate: true,
        fill: true,
        modify: false,
        assemble: false,
    };
    let out = edit::protect(
        &plain,
        plain.bytes().to_vec(),
        &Protect::New {
            user: pw("abrir"),
            owner: pw("dono"),
            permissions,
        },
    )
    .expect("protege");
    assert_eq!(Document::open(out.clone()).err(), Some(Error::Encrypted));
    let lop = lopdf::Document::load_mem(&out).unwrap();
    let dict = lop.get_encrypted().unwrap();
    assert_eq!(dict.get(b"V").unwrap().as_i64().unwrap(), 5);
    assert_eq!(dict.get(b"R").unwrap().as_i64().unwrap(), 6);
    let user = Document::open_with_password(out.clone(), &pw("abrir")).unwrap();
    let p = user.protection().unwrap();
    assert_eq!(p.algorithm, "aes-256");
    assert_eq!(p.permissions, permissions);
    assert!(!p.owner);
    assert!(
        Document::open_with_password(out, &pw("dono"))
            .unwrap()
            .protection()
            .unwrap()
            .owner
    );
    // Só de dono (abre sem senha), sem restrição: a de dono vale para tudo.
    let out = edit::protect(
        &plain,
        plain.bytes().to_vec(),
        &Protect::New {
            user: Password::default(),
            owner: pw("dono"),
            permissions: Permissions::ALL,
        },
    )
    .unwrap();
    assert!(
        !Document::open(out)
            .unwrap()
            .protection()
            .unwrap()
            .user_password
    );
}

#[test]
fn new_protection_needs_an_owner_password_to_restrict() {
    let plain = Document::open(sample()).unwrap();
    let restricted = Permissions {
        copy: false,
        ..Permissions::ALL
    };
    for (user, owner) in [("abrir", ""), ("abrir", "abrir"), ("", "")] {
        let err = edit::protect(
            &plain,
            plain.bytes().to_vec(),
            &Protect::New {
                user: pw(user),
                owner: pw(owner),
                permissions: restricted,
            },
        )
        .unwrap_err();
        assert!(matches!(err, EditError::Invalid(_)), "{user:?} {owner:?}");
    }
    let long = "x".repeat(edit::MAX_PASSWORD + 1);
    assert!(edit::protect(
        &plain,
        plain.bytes().to_vec(),
        &Protect::New {
            user: pw(&long),
            owner: pw("dono"),
            permissions: Permissions::ALL,
        },
    )
    .is_err());
}

#[test]
fn removing_or_changing_the_protection_needs_the_owner() {
    let pdf = encrypt(&sample(), Alg::Aes128, "abrir", "dono", P::all());
    let user = Document::open_with_password(pdf.clone(), &pw("abrir")).unwrap();
    for protect in [
        Protect::None,
        Protect::Upgrade,
        Protect::New {
            user: pw("x"),
            owner: pw("y"),
            permissions: Permissions::ALL,
        },
    ] {
        assert_eq!(
            edit::protect(&user, pdf.clone(), &protect).unwrap_err(),
            EditError::OwnerRequired
        );
    }
    assert_eq!(
        edit::protect(&user, pdf.clone(), &Protect::Keep).unwrap(),
        pdf
    );
    let owner = Document::open_with_password(pdf.clone(), &pw("dono")).unwrap();
    let out = edit::protect(&owner, pdf, &Protect::None).unwrap();
    let open = Document::open(out).expect("abre sem senha");
    assert!(open.protection().is_none());
    assert!(open.text(0).unwrap().plain_text().contains("Hello World"));
}

#[test]
fn upgrade_keeps_both_passwords_with_aes256() {
    let perms = P::PRINTABLE | P::COPYABLE_FOR_ACCESSIBILITY;
    for alg in [Alg::Rc4_40, Alg::Rc4_128, Alg::Aes128] {
        let pdf = encrypt(&sample(), alg, "abrir", "dono", perms);
        let owner = Document::open_with_password(pdf.clone(), &pw("dono")).unwrap();
        let out = edit::protect(&owner, pdf, &Protect::Upgrade).expect("atualiza");
        let user = Document::open_with_password(out.clone(), &pw("abrir")).unwrap();
        let p = user.protection().unwrap();
        assert_eq!(p.algorithm, "aes-256", "{alg:?}");
        assert!(!p.owner && !p.permissions.copy && p.permissions.print);
        assert!(
            Document::open_with_password(out, &pw("dono"))
                .unwrap()
                .protection()
                .unwrap()
                .owner
        );
    }
}

#[test]
fn extract_and_flatten_keep_the_protection() {
    let pdf = encrypt(&many_pages(3), Alg::Aes256, "abrir", "dono", P::all());
    let doc = Document::open_with_password(pdf, &pw("abrir")).unwrap();
    let pages = edit::extract(&doc, &[2]).unwrap();
    assert_eq!(Document::open(pages.clone()).err(), Some(Error::Encrypted));
    let one = Document::open_with_password(pages, &pw("abrir")).unwrap();
    assert_eq!(one.page_count(), 1);
    assert!(one.text(0).unwrap().plain_text().contains("fimdapagina2"));
    let flat = edit::flatten(&doc).unwrap();
    assert_eq!(
        Document::open_with_password(flat, &pw("abrir"))
            .unwrap()
            .protection()
            .unwrap()
            .algorithm,
        "aes-256"
    );
}

#[test]
fn insert_and_merge_take_encrypted_sources() {
    // R20: a fonte cifrada entra aberta com a senha dela; o resultado segue a
    // proteção do documento de destino (aqui, nenhuma).
    let source = encrypt(&many_pages(1), Alg::Rc4_128, "fonte", "dono", P::all());
    assert_eq!(Document::open(source.clone()).err(), Some(Error::Encrypted));
    let source = Document::open_with_password(source, &pw("fonte")).unwrap();
    let base = Document::open(sample()).unwrap();
    let out = edit::build_with(
        &base,
        std::slice::from_ref(&source),
        &[Op::InsertPages { at: 3, source: 0 }],
    )
    .unwrap();
    let doc = Document::open(out).expect("sem proteção");
    assert_eq!(doc.page_count(), 4);
    assert!(doc.text(3).unwrap().plain_text().contains("fimdapagina0"));
    let merged = edit::merge(&[Document::open(sample()).unwrap(), source]).unwrap();
    assert_eq!(Document::open(merged).unwrap().page_count(), 4);
}

#[test]
fn merge_drops_the_protection_only_when_the_sources_allow_it() {
    // R20: juntar começa sem proteção; um PDF que não deixa copiar nem
    // montar páginas não entra (só liberado como dono).
    let open_pw = |pdf: Vec<u8>, p: &str| Document::open_with_password(pdf, &pw(p)).unwrap();
    let free = encrypt(&many_pages(1), Alg::Aes256, "a", "dono", P::all());
    let merged = edit::merge(&[open_pw(free, "a"), Document::open(sample()).unwrap()]).unwrap();
    let doc = Document::open(merged).expect("sem senha");
    assert!(doc.protection().is_none());
    assert_eq!(doc.page_count(), 4);
    let locked = encrypt(&many_pages(1), Alg::Aes128, "a", "dono", P::PRINTABLE);
    assert_eq!(
        edit::merge(&[
            Document::open(sample()).unwrap(),
            open_pw(locked.clone(), "a")
        ])
        .unwrap_err(),
        EditError::Permission(papeo_pdf::Perm::Copy)
    );
    assert!(edit::merge(&[Document::open(sample()).unwrap(), open_pw(locked, "dono")]).is_ok());
}

/// "Salvar como" sem mudar a proteção não refaz a janela (revisão do PR #18,
/// M3): "sem proteção" de um PDF sem proteção é o mesmo que manter.
#[test]
fn only_a_real_protection_change_counts_as_a_change() {
    let doc = Document::open(sample()).unwrap();
    assert!(doc.protection().is_none());
    for protect in [Protect::Keep, Protect::None, Protect::Upgrade] {
        assert!(!protect.changes(doc.protection()), "{protect:?}");
        // E a cópia sai igual ao arquivo montado.
        let bytes = edit::build(&doc, &[]).unwrap();
        assert_eq!(edit::protect(&doc, bytes.clone(), &protect).unwrap(), bytes);
    }
    let new = Protect::New {
        user: pw("abrir"),
        owner: Password::default(),
        permissions: Permissions::ALL,
    };
    assert!(new.changes(None));
    let rc4 = encrypt(&sample(), Alg::Rc4_128, "abrir", "dono", P::all());
    let rc4 = Document::open_with_password(rc4, &pw("dono")).unwrap();
    assert!(!Protect::Keep.changes(rc4.protection()));
    assert!(Protect::None.changes(rc4.protection()));
    assert!(Protect::Upgrade.changes(rc4.protection()));
    let aes = encrypt(&sample(), Alg::Aes256, "abrir", "dono", P::all());
    let aes = Document::open_with_password(aes, &pw("dono")).unwrap();
    assert!(!Protect::Upgrade.changes(aes.protection()));
}

/// Senha com caractere de PDFDocEncoding acima de 0x7F (B2 da revisão): a
/// senha de abertura tirada do `/O` volta ao texto digitado, e a cópia em
/// AES-256 abre com ele.
#[test]
fn upgrade_keeps_a_pdfdoc_encoded_password() {
    for alg in [Alg::Rc4_40, Alg::Rc4_128, Alg::Aes128] {
        let pdf = encrypt(&sample(), alg, "a•b™", "dono", P::all());
        let owner = Document::open_with_password(pdf.clone(), &pw("dono")).unwrap();
        assert_eq!(owner.protection().unwrap().upgrade_blocked, None, "{alg:?}");
        let out = edit::protect(&owner, pdf, &Protect::Upgrade).expect("atualiza");
        let user = Document::open_with_password(out, &pw("a•b™")).expect("abre com a digitada");
        assert_eq!(user.protection().unwrap().algorithm, "aes-256");
    }
}

/// Dono igual à de abertura com restrições (B2 da revisão): a atualização é
/// recusada com o motivo, e manter continua valendo.
#[test]
fn upgrade_with_the_same_owner_and_user_password_is_refused_with_the_reason() {
    let perms = P::PRINTABLE | P::COPYABLE_FOR_ACCESSIBILITY;
    let pdf = encrypt(&sample(), Alg::Rc4_128, "mesma", "mesma", perms);
    let doc = Document::open_with_password(pdf.clone(), &pw("mesma")).unwrap();
    let p = doc.protection().unwrap();
    assert!(p.owner);
    assert_eq!(p.upgrade_blocked.as_deref(), Some("samePassword"));
    assert_eq!(
        edit::protect(&doc, pdf.clone(), &Protect::Upgrade).err(),
        Some(EditError::UpgradeBlocked("samePassword"))
    );
    assert_eq!(
        edit::protect(&doc, pdf.clone(), &Protect::Keep).unwrap(),
        pdf
    );
}

/// `qpdf --check` (spec 46, R15–R20): a proteção nova de um PDF sem `/ID`
/// grava um `/ID` válido, e o `/Size` do trailer é o maior número de objeto
/// + 1 também depois de juntar (objetos que sobraram saem).
#[test]
fn saved_files_have_a_valid_id_and_size() {
    let trailer_of = |bytes: &[u8]| {
        let d = lopdf::Document::load_mem(bytes).unwrap();
        let highest = d.objects.keys().map(|id| id.0).max().unwrap();
        (d.trailer.clone(), highest)
    };
    let plain = Document::open(many_pages(2)).unwrap();
    assert!(lopdf::Document::load_mem(plain.bytes())
        .unwrap()
        .trailer
        .get(b"ID")
        .is_err());
    let out = edit::protect(
        &plain,
        plain.bytes().to_vec(),
        &Protect::New {
            user: pw("abrir"),
            owner: pw("dono"),
            permissions: Permissions::ALL,
        },
    )
    .unwrap();
    let (trailer, _) = trailer_of(&out);
    let id = trailer.get(b"ID").unwrap().as_array().unwrap();
    assert_eq!(id.len(), 2);
    assert!(id.iter().all(|x| x.as_str().unwrap().len() == 16));
    assert!(Document::open_with_password(out, &pw("abrir")).is_ok());

    let free = encrypt(&many_pages(1), Alg::Aes256, "a", "dono", P::all());
    let merged = edit::merge(&[
        Document::open_with_password(free, &pw("a")).unwrap(),
        Document::open(sample()).unwrap(),
    ])
    .unwrap();
    let (trailer, highest) = trailer_of(&merged);
    assert_eq!(
        trailer.get(b"Size").unwrap().as_i64().unwrap(),
        i64::from(highest) + 1
    );
}
