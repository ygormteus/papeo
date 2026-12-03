//! PDFs mínimos montados em código (spec 36, tarefa 1).
#![allow(dead_code)]

pub type Obj = (u32, Vec<u8>);

pub fn obj(n: u32, body: &str) -> Obj {
    (n, body.as_bytes().to_vec())
}

pub fn stream(n: u32, content: &str) -> Obj {
    let mut b = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    b.extend_from_slice(content.as_bytes());
    b.extend_from_slice(b"\nendstream");
    (n, b)
}

/// Serializa objetos numerados (o 1 é o catálogo) com tabela xref correta.
pub fn build(objects: &[Obj], trailer_extra: &str) -> Vec<u8> {
    let size = objects.iter().map(|o| o.0).max().unwrap_or(0) + 1;
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = vec![None; size as usize];
    for (n, body) in objects {
        offsets[*n as usize] = Some(out.len());
        out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {size}\n").as_bytes());
    for off in &offsets {
        match off {
            Some(o) => out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes()),
            None => out.extend_from_slice(b"0000000000 65535 f \n"),
        }
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {size} /Root 1 0 R {trailer_extra} >>\nstartxref\n{xref}\n%%EOF\n"
        )
        .as_bytes(),
    );
    out
}

/// Documento de três páginas:
/// 0: 200x300, texto, texto invisível, texto fora da página e cinco anotações;
/// 1: 300x200 com `/Rotate 90` e um link;
/// 2: texto com acentos em duas linhas.
/// Sumário: "Capítulo 1" (página 1) > "Seção" (destino nomeado, página 2) e
/// "Cap 2" (ação `/GoTo`, página 2).
pub fn sample() -> Vec<u8> {
    let p1 = "BT /F1 24 Tf 20 250 Td (Hello World) Tj ET\n\
              BT /F1 12 Tf 20 200 Td [(Hel) -20 (lo) -300 (mundo)] TJ ET\n\
              BT /F1 12 Tf 20 150 Td 3 Tr (Texto invisivel) Tj ET\n\
              BT /F1 12 Tf 500 150 Td 0 Tr (Fora da pagina) Tj ET\n";
    let p2 = "BT /F1 12 Tf 20 100 Td (Pagina dois) Tj ET\n";
    let p3 = "BT /F1 14 Tf 20 100 Td (Caf\\351 A\\347\\372car doce) Tj ET\n\
              BT /F1 14 Tf 20 80 Td (linha seguinte) Tj ET\n";
    build(
        &[
            obj(
                1,
                "<< /Type /Catalog /Pages 2 0 R /Outlines 10 0 R /Names << /Dests 20 0 R >> >>",
            ),
            obj(2, "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>"),
            obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 6 0 R \
                 /Resources << /Font << /F1 9 0 R >> >> \
                 /Annots [30 0 R 31 0 R 32 0 R 33 0 R 34 0 R] >>",
            ),
            obj(
                4,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Rotate 90 /Contents 7 0 R \
                 /Resources << /Font << /F1 9 0 R >> >> /Annots [35 0 R] >>",
            ),
            obj(
                5,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 8 0 R \
                 /Resources << /Font << /F1 9 0 R >> >> >>",
            ),
            stream(6, p1),
            stream(7, p2),
            stream(8, p3),
            obj(
                9,
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
            ),
            obj(10, "<< /Type /Outlines /First 11 0 R /Last 13 0 R /Count 3 >>"),
            obj(
                11,
                r"<< /Title (Cap\355tulo 1) /Parent 10 0 R /Next 13 0 R /First 12 0 R /Last 12 0 R
                   /Dest [4 0 R /XYZ 0 200 0] >>",
            ),
            obj(
                12,
                "<< /Title <FEFF00530065 00E700E3006F> /Parent 11 0 R /Dest (nome1) >>",
            ),
            obj(
                13,
                "<< /Title (Cap 2) /Parent 10 0 R /Prev 11 0 R /A << /S /GoTo /D [5 0 R /Fit] >> >>",
            ),
            obj(20, "<< /Names [(nome1) [5 0 R /Fit]] >>"),
            obj(
                30,
                "<< /Type /Annot /Subtype /Link /Rect [20 240 120 270] \
                 /A << /S /URI /URI (https://exemplo.com/a) >> >>",
            ),
            obj(
                31,
                "<< /Type /Annot /Subtype /Link /Rect [20 190 120 210] /Dest [5 0 R /Fit] >>",
            ),
            obj(
                32,
                "<< /Type /Annot /Subtype /Link /Rect [20 100 60 120] \
                 /A << /S /GoTo /D (nome1) >> >>",
            ),
            obj(
                33,
                "<< /Type /Annot /Subtype /Text /Rect [0 0 10 10] /Contents (nota) >>",
            ),
            obj(
                34,
                "<< /Type /Annot /Subtype /Link /Rect [0 0 10 10] \
                 /A << /S /Launch /F (calc.exe) >> >>",
            ),
            obj(
                35,
                "<< /Type /Annot /Subtype /Link /Rect [10 20 50 60] /Dest [3 0 R /Fit] >>",
            ),
        ],
        "",
    )
}

/// Documento de `n` páginas A4, cada uma com 40 linhas de texto (R15):
/// "Pagina {i} linha {j}" e, na última linha, a marca `fimdapagina{i}`.
pub fn many_pages(n: usize) -> Vec<u8> {
    let mut objects = vec![
        obj(1, "<< /Type /Catalog /Pages 2 0 R >>"),
        obj(
            3,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        ),
    ];
    let mut kids = String::new();
    for i in 0..n {
        let page = 10 + 2 * i as u32;
        kids.push_str(&format!("{page} 0 R "));
        let mut content = String::new();
        for j in 0..40 {
            let y = 800 - j * 19;
            content.push_str(&format!(
                "BT /F1 11 Tf 50 {y} Td (Pagina {i} linha {j}: texto de exemplo do leitor do Papeo) Tj ET\n"
            ));
        }
        content.push_str(&format!("BT /F1 11 Tf 50 30 Td (fimdapagina{i}) Tj ET\n"));
        objects.push(obj(
            page,
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {} 0 R \
                 /Resources << /Font << /F1 3 0 R >> >> >>",
                page + 1
            ),
        ));
        objects.push(stream(page + 1, &content));
    }
    objects.push(obj(
        2,
        &format!("<< /Type /Pages /Kids [{kids}] /Count {n} >>"),
    ));
    objects.sort_by_key(|o| o.0);
    build(&objects, "")
}

/// Algoritmos das fixtures cifradas (spec 46). As fixtures são geradas aqui,
/// pelo `lopdf` (o `qpdf` não está em todas as máquinas), e conferidas pelo
/// `hayro`, que é outra implementação da criptografia do PDF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alg {
    Rc4_40,
    Rc4_128,
    Aes128,
    Aes256,
}

pub const ALGS: [Alg; 4] = [Alg::Rc4_40, Alg::Rc4_128, Alg::Aes128, Alg::Aes256];

impl Alg {
    pub fn name(self) -> &'static str {
        match self {
            Alg::Rc4_40 => "rc4-40",
            Alg::Rc4_128 => "rc4-128",
            Alg::Aes128 => "aes-128",
            Alg::Aes256 => "aes-256",
        }
    }
}

/// `pdf` cifrado com `alg`, senha de abertura `user` (vazia: só de dono),
/// senha de dono `owner` e as permissões `perms`. Sem `/ID`, ganha um (as
/// revisões 2 a 4 dependem dele).
pub fn encrypt(
    pdf: &[u8],
    alg: Alg,
    user: &str,
    owner: &str,
    perms: lopdf::Permissions,
) -> Vec<u8> {
    use lopdf::encryption::crypt_filters::{Aes128CryptFilter, Aes256CryptFilter, CryptFilter};
    use lopdf::{EncryptionState, EncryptionVersion, Object, StringFormat};
    use std::collections::BTreeMap;
    use std::sync::Arc;
    let mut doc = lopdf::Document::load_mem(pdf).expect("lopdf lê");
    if !doc.trailer.has(b"ID") {
        let id = Object::String(b"papeo-fixture-46".to_vec(), StringFormat::Hexadecimal);
        doc.trailer.set("ID", vec![id.clone(), id]);
    }
    let filters = |f: Arc<dyn CryptFilter>| {
        let mut m: BTreeMap<Vec<u8>, Arc<dyn CryptFilter>> = BTreeMap::new();
        m.insert(b"StdCF".to_vec(), f);
        m
    };
    let key = [7u8; 32];
    let version = match alg {
        Alg::Rc4_40 => EncryptionVersion::V1 {
            document: &doc,
            owner_password: owner,
            user_password: user,
            permissions: perms,
        },
        Alg::Rc4_128 => EncryptionVersion::V2 {
            document: &doc,
            owner_password: owner,
            user_password: user,
            key_length: 128,
            permissions: perms,
        },
        Alg::Aes128 => EncryptionVersion::V4 {
            document: &doc,
            encrypt_metadata: true,
            crypt_filters: filters(Arc::new(Aes128CryptFilter)),
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: owner,
            user_password: user,
            permissions: perms,
        },
        Alg::Aes256 => EncryptionVersion::V5 {
            encrypt_metadata: true,
            crypt_filters: filters(Arc::new(Aes256CryptFilter)),
            file_encryption_key: &key,
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: owner,
            user_password: user,
            permissions: perms,
        },
    };
    let state = EncryptionState::try_from(version).expect("estado");
    doc.encrypt(&state).expect("cifra");
    let mut out = Vec::new();
    doc.save_to(&mut out).expect("grava");
    out
}
