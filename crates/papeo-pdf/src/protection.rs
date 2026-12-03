//! PDF protegido por senha (spec 46): a senha, a proteção lida do
//! `/Encrypt` e a decisão de como o `hayro` recebe o documento.
//!
//! O papel e a validade da senha são decididos pelo `lopdf`, que segue o
//! padrão inteiro (Latin-1 nas revisões 2 a 4, SASLprep nas 5 e 6, senha de
//! dono pelo algoritmo 7). O `hayro` 0.9 só autentica a senha de usuário nas
//! revisões 2 a 4 e usa os bytes UTF-8 do que recebe: ele ganha a senha que
//! entende (a saneada, ou a de usuário recuperada do `/O`) ou, quando ela não
//! é UTF-8, uma cópia decifrada na memória só para desenhar.

use crate::error::Error;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use zeroize::Zeroizing;

/// Senha de um PDF. Fica só na memória, é zerada ao soltar e nunca aparece
/// em `Debug` (R22, R23).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Password(Zeroizing<String>);

impl Password {
    pub fn new(text: String) -> Password {
        Password(Zeroizing::new(text))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<String> for Password {
    fn from(text: String) -> Password {
        Password::new(text)
    }
}

impl From<&str> for Password {
    fn from(text: &str) -> Password {
        Password::new(text.to_string())
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(***)")
    }
}

impl Serialize for Password {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Password {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Password, D::Error> {
        String::deserialize(d).map(Password::new)
    }
}

/// Permissões do `/P` (ISO 32000-1, tabela 22) que o Papeo respeita.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Permissions {
    pub print: bool,
    /// Imprimir em alta qualidade (bit 12; nas revisões 2, igual a `print`).
    pub print_high: bool,
    pub copy: bool,
    /// Anotar e preencher (bit 6).
    pub annotate: bool,
    /// Preencher campos existentes (bit 9; nas revisões 2, igual a
    /// `annotate`).
    pub fill: bool,
    /// Modificar o conteúdo (bit 4).
    pub modify: bool,
    /// Montar páginas (bit 11; nas revisões 2, igual a `modify`).
    pub assemble: bool,
}

impl Permissions {
    pub const ALL: Permissions = Permissions {
        print: true,
        print_high: true,
        copy: true,
        annotate: true,
        fill: true,
        modify: true,
        assemble: true,
    };
    pub const NONE: Permissions = Permissions {
        print: false,
        print_high: false,
        copy: false,
        annotate: false,
        fill: false,
        modify: false,
        assemble: false,
    };

    /// Lê o `/P` (inteiro de 32 bits com sinal) da revisão `revision`.
    pub fn from_p(p: i64, revision: u8) -> Permissions {
        let p = p as u32;
        let bit = |n: u32| p & (1 << (n - 1)) != 0;
        let (print, modify, copy, annotate) = (bit(3), bit(4), bit(5), bit(6));
        if revision <= 2 {
            return Permissions {
                print,
                print_high: print,
                copy,
                annotate,
                fill: annotate,
                modify,
                assemble: modify,
            };
        }
        Permissions {
            print,
            print_high: print && bit(12),
            copy,
            annotate,
            fill: bit(9),
            modify,
            assemble: bit(11),
        }
    }

    pub fn is_all(&self) -> bool {
        *self == Permissions::ALL
    }

    /// Bits do `lopdf` para uma proteção nova (a acessibilidade fica sempre
    /// liberada, como pede o PDF 2.0).
    pub(crate) fn to_lopdf(self) -> lopdf::Permissions {
        use lopdf::Permissions as P;
        let mut out = P::COPYABLE_FOR_ACCESSIBILITY;
        for (on, flag) in [
            (self.print, P::PRINTABLE),
            (self.print && self.print_high, P::PRINTABLE_IN_HIGH_QUALITY),
            (self.copy, P::COPYABLE),
            (self.annotate, P::ANNOTABLE),
            (self.fill || self.annotate, P::FILLABLE),
            (self.modify, P::MODIFIABLE),
            (self.assemble, P::ASSEMBLABLE),
        ] {
            if on {
                out |= flag;
            }
        }
        out
    }
}

/// O que uma ação precisa do `/P` (R8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Perm {
    Print,
    Copy,
    Annotate,
    Fill,
    Modify,
    Assemble,
}

impl Perm {
    /// Código para o app.
    pub fn code(self) -> &'static str {
        match self {
            Perm::Print => "print",
            Perm::Copy => "copy",
            Perm::Annotate => "annotate",
            Perm::Fill => "fill",
            Perm::Modify => "modify",
            Perm::Assemble => "assemble",
        }
    }
}

/// Proteção de um PDF cifrado, como foi aberto. Nunca carrega a senha.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Protection {
    /// `rc4-40`, `rc4-128`, `aes-128`, `aes-256` ou `unknown`.
    pub algorithm: String,
    /// `/R` do `/Encrypt`.
    pub revision: u8,
    pub permissions: Permissions,
    /// Aberto com a senha de dono (ou o arquivo não tem uma): tudo liberado
    /// (R9).
    pub owner: bool,
    /// Abrir pede senha (senha de usuário não vazia).
    pub user_password: bool,
    /// Por que "Atualizar para AES-256" (as mesmas senhas) não dá neste
    /// arquivo liberado como dono: `password` (a senha de abertura guardada
    /// no `/O` não volta a um texto que abra o original) ou `samePassword`
    /// (a de dono é igual à de abertura e há restrições, o que a proteção
    /// nova não aceita). `None`: dá, ou não se aplica.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade_blocked: Option<String>,
}

impl Protection {
    /// Proteção que o Papeo não conseguiu ler (o `hayro` abriu, o `lopdf`
    /// não): tudo restrito, até a pessoa liberar como dono.
    fn unknown() -> Protection {
        Protection {
            algorithm: "unknown".into(),
            revision: 0,
            permissions: Permissions::NONE,
            owner: false,
            user_password: false,
            upgrade_blocked: None,
        }
    }

    /// A ação é permitida (dono libera tudo).
    pub fn allows(&self, perm: Perm) -> bool {
        let p = &self.permissions;
        self.owner
            || match perm {
                Perm::Print => p.print,
                Perm::Copy => p.copy,
                Perm::Annotate => p.annotate,
                Perm::Fill => p.fill || p.annotate,
                Perm::Modify => p.modify,
                Perm::Assemble => p.assemble || p.modify,
            }
    }
}

/// Como o `hayro` recebe o documento.
pub(crate) enum Key {
    /// A senha que ele entende (pode ser vazia).
    Password(Zeroizing<String>),
    /// Uma cópia decifrada, aberta sem senha (senha Latin-1 que não é
    /// UTF-8).
    Plain(Vec<u8>),
}

/// O que a leitura do `/Encrypt` decidiu.
pub(crate) struct Unlocked {
    pub(crate) protection: Protection,
    pub(crate) key: Key,
}

/// Preenchimento das senhas nas revisões 2 a 4 (ISO 32000-1, algoritmo 2).
const PAD: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

/// O arquivo declara `/Encrypt` no último trailer (ou no dicionário do
/// último fluxo de referências). Barato: lê só o fim do arquivo, a partir do
/// `startxref`. Sem `startxref` legível, procura no arquivo inteiro.
pub(crate) fn declares_encryption(bytes: &[u8]) -> bool {
    const TOKEN: &[u8] = b"/Encrypt";
    let has = |hay: &[u8]| hay.windows(TOKEN.len()).any(|w| w == TOKEN);
    let tail = &bytes[bytes.len().saturating_sub(1024)..];
    let Some(at) = tail
        .windows(9)
        .rposition(|w| w == b"startxref")
        .map(|i| i + 9)
    else {
        return has(bytes);
    };
    let digits: String = tail[at..]
        .iter()
        .skip_while(|b| b.is_ascii_whitespace())
        .take_while(|b| b.is_ascii_digit())
        .map(|&b| b as char)
        .collect();
    let Some(start) = digits.parse::<usize>().ok().filter(|&s| s < bytes.len()) else {
        return has(bytes);
    };
    let section = &bytes[start..];
    // Fluxo de referências: o dicionário vem antes de `stream`; tabela
    // clássica: o trailer vem depois dela (só números até lá).
    let end = if section.starts_with(b"xref") {
        section.len()
    } else {
        section
            .windows(6)
            .position(|w| w == b"stream")
            .unwrap_or(section.len())
    };
    has(&section[..end])
}

/// O arquivo cita `/Encrypt` em algum lugar (barato, sem interpretar). O
/// dicionário de cifra nunca vai comprimido: todo PDF cifrado o cita.
pub(crate) fn mentions_encryption(bytes: &[u8]) -> bool {
    const TOKEN: &[u8] = b"/Encrypt";
    bytes.windows(TOKEN.len()).any(|w| w == TOKEN)
}

/// O que o `lopdf` (que refaz a tabela xref quando o `startxref` está
/// errado) vê da cifra: para quando `declares_encryption` não achou o
/// `/Encrypt` mas o arquivo o cita.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Seen {
    /// Sem cifra.
    Plain,
    /// Cifrado, abre sem senha (só senha de dono, ou proteção que ele não
    /// lê).
    Encrypted,
    /// Cifrado e a senha de abertura não é vazia.
    NeedsPassword,
}

pub(crate) fn lopdf_sees(bytes: &[u8]) -> Seen {
    use lopdf::encryption::DecryptionError as D;
    match lopdf::Document::load_mem(bytes) {
        // Ainda cifrado: a senha vazia não abriu.
        Ok(d) if d.trailer.has(b"Encrypt") => {
            if d.authenticate_user_password("").is_ok() {
                Seen::Encrypted
            } else {
                Seen::NeedsPassword
            }
        }
        Ok(d) if d.encryption_state.is_some() => Seen::Encrypted,
        Ok(_) => Seen::Plain,
        Err(lopdf::Error::Decryption(D::IncorrectPassword)) => Seen::NeedsPassword,
        Err(lopdf::Error::Decryption(_) | lopdf::Error::UnsupportedSecurityHandler(_)) => {
            Seen::Encrypted
        }
        Err(_) => Seen::Plain,
    }
}

fn lopdf_error(e: lopdf::Error) -> Error {
    match e {
        lopdf::Error::UnsupportedSecurityHandler(_) => Error::EncryptedUnsupported,
        lopdf::Error::Decryption(d) => decryption_error(d),
        other => Error::Corrupt(format!("encryption: {other}")),
    }
}

fn decryption_error(e: lopdf::encryption::DecryptionError) -> Error {
    use lopdf::encryption::DecryptionError as D;
    match e {
        D::UnsupportedEncryption | D::UnsupportedVersion | D::UnsupportedRevision => {
            Error::EncryptedUnsupported
        }
        D::IncorrectPassword => Error::WrongPassword,
        // Nunca o texto da senha: só o tipo da falha.
        other => Error::Corrupt(format!("encryption: {other}")),
    }
}

/// Documento mínimo do `lopdf` com o `/ID` e o `/Encrypt` do arquivo, para
/// autenticar senhas sem decifrar nada.
fn probe(bytes: &[u8]) -> Result<lopdf::Document, Error> {
    let doc = lopdf::Document::load_mem(bytes).map_err(lopdf_error)?;
    // `/Encrypt` direto no trailer (o `lopdf` só segue referência).
    let direct = doc
        .trailer
        .get(b"Encrypt")
        .and_then(|o| o.as_dict())
        .ok()
        .cloned();
    let encrypt = match (doc.get_encrypted(), doc.encryption_state.as_ref()) {
        _ if direct.is_some() => direct.unwrap_or_default(),
        (Ok(dict), _) => dict.clone(),
        // Senha de usuário vazia: o `lopdf` já decifrou e tirou o
        // `/Encrypt`; o estado lido o refaz (mesmos `/O`, `/U`, `/P`).
        (Err(_), Some(state)) => state.encode().map_err(decryption_error)?,
        (Err(_), None) => return Err(Error::Corrupt("encryption: no /Encrypt".into())),
    };
    let mut out = lopdf::Document::new();
    if let Ok(id) = doc.trailer.get(b"ID") {
        out.trailer.set("ID", id.clone());
    }
    let id = out.add_object(lopdf::Object::Dictionary(encrypt));
    out.trailer.set("Encrypt", id);
    Ok(out)
}

/// Algoritmo pelo `/V`, `/Length` e o filtro dos fluxos; `None` se o Papeo
/// não o abre (R6).
fn algorithm(dict: &lopdf::Dictionary) -> Option<String> {
    let name = |key: &[u8]| dict.get(key).and_then(|o| o.as_name()).ok();
    if name(b"Filter") != Some(b"Standard".as_slice()) {
        return None;
    }
    let v = dict.get(b"V").and_then(|o| o.as_i64()).ok()?;
    let length = dict.get(b"Length").and_then(|o| o.as_i64()).ok();
    match v {
        1 => Some("rc4-40".into()),
        2 => Some(format!("rc4-{}", length.unwrap_or(40))),
        4 | 5 => {
            let stm = name(b"StmF").unwrap_or(b"Identity");
            let cfm = dict
                .get(b"CF")
                .and_then(|o| o.as_dict())
                .and_then(|cf| cf.get(stm))
                .and_then(|o| o.as_dict())
                .and_then(|f| f.get(b"CFM"))
                .and_then(|o| o.as_name())
                .ok();
            match (v, cfm) {
                (4, Some(b"AESV2")) => Some("aes-128".into()),
                (4, Some(b"V2")) => Some("rc4-128".into()),
                (5, Some(b"AESV3")) => Some("aes-256".into()),
                // Fluxos sem cifra (só as strings cifradas).
                (4, None) => Some("aes-128".into()),
                (5, None) => Some("aes-256".into()),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Lê a proteção e decide como o `hayro` recebe o documento com `password`
/// (vazia: sem senha). Erros: `WrongPassword`, `EncryptedUnsupported`,
/// `Corrupt`.
pub(crate) fn unlock(bytes: &[u8], password: &str) -> Result<Unlocked, Error> {
    let probe = probe(bytes)?;
    let dict = probe.get_encrypted().map_err(lopdf_error)?;
    let algorithm = algorithm(dict).ok_or(Error::EncryptedUnsupported)?;
    let revision = dict
        .get(b"R")
        .and_then(|o| o.as_i64())
        .ok()
        .and_then(|r| u8::try_from(r).ok())
        .ok_or(Error::EncryptedUnsupported)?;
    let p = dict.get(b"P").and_then(|o| o.as_i64()).unwrap_or(0);
    let alg = lopdf::encryption::PasswordAlgorithm::try_from(&probe).map_err(lopdf_error)?;
    let owner = probe.authenticate_owner_password(password).is_ok();
    let user = owner || probe.authenticate_user_password(password).is_ok();
    if !user {
        return Err(if password.is_empty() {
            Error::Encrypted
        } else {
            Error::WrongPassword
        });
    }
    let permissions = Permissions::from_p(p, revision);
    // "Atualizar para AES-256" (RC4 e AES-128 liberados como dono) refaz a
    // proteção com a senha de abertura tirada do `/O`: ela precisa voltar a
    // ser o texto que abre o original.
    let upgrade_blocked = if owner && revision < 5 {
        match recovered_user(&probe, password) {
            None => Some("password".to_string()),
            Some(user) if !permissions.is_all() && user.as_str() == password => {
                Some("samePassword".to_string())
            }
            Some(_) => None,
        }
    } else {
        None
    };
    let protection = Protection {
        algorithm,
        revision,
        permissions,
        owner,
        user_password: probe.authenticate_user_password("").is_err(),
        upgrade_blocked,
    };
    let sanitized = Zeroizing::new(alg.sanitize_password(password).map_err(decryption_error)?);
    let user_bytes: Zeroizing<Vec<u8>> = if revision >= 5 {
        sanitized
    } else if owner && !password.is_empty() {
        // Algoritmo 7: a senha de usuário (com o preenchimento) sai do `/O`.
        let padded = Zeroizing::new(
            alg.resolve_password_for_key_derivation(&probe, sanitized.as_slice())
                .map_err(decryption_error)?,
        );
        Zeroizing::new(strip_pad(&padded).to_vec())
    } else {
        sanitized
    };
    let key = match std::str::from_utf8(&user_bytes) {
        Ok(text) => Key::Password(Zeroizing::new(text.to_string())),
        Err(_) => Key::Plain(decrypted_copy(bytes, password)?),
    };
    Ok(Unlocked { protection, key })
}

/// A senha de usuário de 32 bytes sem o preenchimento padrão.
fn strip_pad(padded: &[u8]) -> &[u8] {
    if padded.len() != 32 {
        return padded;
    }
    (0..=32)
        .find(|&n| padded[n..] == PAD[..32 - n])
        .map_or(padded, |n| &padded[..n])
}

/// Cópia decifrada pelo `lopdf` (só para o `hayro` desenhar).
fn decrypted_copy(bytes: &[u8], password: &str) -> Result<Vec<u8>, Error> {
    let mut doc =
        lopdf::Document::load_mem_with_options(bytes, lopdf::LoadOptions::with_password(password))
            .map_err(lopdf_error)?;
    let mut out = Vec::with_capacity(bytes.len());
    doc.save_to(&mut out)
        .map_err(|e| Error::Corrupt(format!("decrypt: {e}")))?;
    Ok(out)
}

/// Proteção de um documento que o `hayro` abriu sem senha: a leitura que
/// falhar deixa tudo restrito (`unknown`), nunca libera.
pub(crate) fn inspect_open(bytes: &[u8]) -> Protection {
    unlock(bytes, "")
        .map(|u| u.protection)
        .unwrap_or_else(|_| Protection::unknown())
}

/// Senha de usuário de um documento liberado como dono (para refazer a
/// proteção com AES-256, mantendo as duas senhas). `None` se a senha não é a
/// de dono ou se a de usuário não volta a um texto que abra o original.
pub(crate) fn user_password(bytes: &[u8], owner: &str) -> Option<Password> {
    recovered_user(&probe(bytes).ok()?, owner)
}

/// `user_password` sobre o documento mínimo já lido.
fn recovered_user(probe: &lopdf::Document, owner: &str) -> Option<Password> {
    probe.authenticate_owner_password(owner).ok()?;
    let alg = lopdf::encryption::PasswordAlgorithm::try_from(probe).ok()?;
    let revision = probe
        .get_encrypted()
        .ok()?
        .get(b"R")
        .and_then(|o| o.as_i64())
        .ok()?;
    if revision >= 5 {
        // Nas revisões 5 e 6 a senha de usuário não sai do `/O`: só a
        // vazia pode ser conferida.
        return probe
            .authenticate_user_password("")
            .is_ok()
            .then(Password::default);
    }
    let sanitized = Zeroizing::new(alg.sanitize_password(owner).ok()?);
    let padded = Zeroizing::new(
        alg.resolve_password_for_key_derivation(probe, sanitized.as_slice())
            .ok()?,
    );
    // Bytes em PDFDocEncoding (o que o `lopdf` usa nas revisões 2 a 4) →
    // texto; byte sem caractere definido: nenhum texto o reproduz.
    // Capacidade reservada antes: sem realocação, nenhuma cópia parcial da
    // senha fica na memória sem ser zerada.
    let bytes = strip_pad(&padded);
    let mut text: Zeroizing<String> = Zeroizing::new(String::with_capacity(bytes.len() * 3));
    for &b in bytes {
        text.push(pdf_doc_char(b)?);
    }
    // A senha que a proteção nova vai usar precisa abrir o ORIGINAL como a
    // digitada abriria; senão a cópia teria outra senha.
    probe.authenticate_user_password(text.as_str()).ok()?;
    Some(Password::new(text.as_str().to_string()))
}

/// Caractere de um byte em PDFDocEncoding (ISO 32000-1, anexo D.2); `None`
/// nos bytes sem caractere.
fn pdf_doc_char(b: u8) -> Option<char> {
    const LOW: [char; 8] = [
        '\u{02D8}', '\u{02C7}', '\u{02C6}', '\u{02D9}', '\u{02DD}', '\u{02DB}', '\u{02DA}',
        '\u{02DC}',
    ];
    // 0x80 a 0xA0 (0x9F não tem caractere).
    const HIGH: [char; 33] = [
        '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{0192}',
        '\u{2044}', '\u{2039}', '\u{203A}', '\u{2212}', '\u{2030}', '\u{201E}', '\u{201C}',
        '\u{201D}', '\u{2018}', '\u{2019}', '\u{201A}', '\u{2122}', '\u{FB01}', '\u{FB02}',
        '\u{0141}', '\u{0152}', '\u{0160}', '\u{0178}', '\u{017D}', '\u{0131}', '\u{0142}',
        '\u{0153}', '\u{0161}', '\u{017E}', '\0', '\u{20AC}',
    ];
    match b {
        0x18..=0x1F => Some(LOW[usize::from(b - 0x18)]),
        // Controles sem caractere (só tabulação e quebras de linha valem),
        // como a SASLprep do AES-256 recusaria.
        0x00..=0x08 | 0x0B | 0x0C | 0x0E..=0x17 | 0x7F | 0x9F | 0xAD => None,
        0x80..=0xA0 => Some(HIGH[usize::from(b - 0x80)]),
        _ => Some(char::from(b)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_the_password() {
        let p = Password::from("segredo-123");
        assert_eq!(format!("{p:?}"), "Password(***)");
        assert!(!format!("{:?}", Some(p.clone())).contains("segredo"));
    }

    #[test]
    fn permissions_follow_the_revision() {
        // Só imprimir (bit 3) e os bits reservados.
        let p = -3904 + 4;
        let r2 = Permissions::from_p(p, 2);
        assert!(r2.print && r2.print_high && !r2.copy && !r2.fill && !r2.assemble);
        let r3 = Permissions::from_p(p | (1 << 8) | (1 << 10), 3);
        assert!(r3.print && !r3.print_high && r3.fill && r3.assemble && !r3.modify);
        assert!(Permissions::from_p(-1, 6).is_all());
    }

    #[test]
    fn pdf_doc_encoding_differs_from_latin1_in_the_high_range() {
        assert_eq!(pdf_doc_char(b'a'), Some('a'));
        assert_eq!(pdf_doc_char(0xE7), Some('ç'));
        assert_eq!(pdf_doc_char(0x80), Some('•'));
        assert_eq!(pdf_doc_char(0x92), Some('™'));
        assert_eq!(pdf_doc_char(0xA0), Some('€'));
        assert_eq!(pdf_doc_char(0x18), Some('˘'));
        assert_eq!(pdf_doc_char(0x9F), None);
        assert_eq!(pdf_doc_char(0xAD), None);
        assert_eq!(pdf_doc_char(0x01), None);
        assert_eq!(pdf_doc_char(0x09), Some('\t'));
    }

    #[test]
    fn pad_is_stripped() {
        let mut padded = b"user".to_vec();
        padded.extend_from_slice(&PAD[..28]);
        assert_eq!(strip_pad(&padded), b"user");
        assert_eq!(strip_pad(&PAD), b"");
    }

    #[test]
    fn encryption_is_found_in_the_last_trailer_only() {
        let classic = b"%PDF-1.7\n1 0 obj\n<< /Encrypt (texto) >>\nendobj\nxref\n0 1\n0000000000 65535 f \ntrailer\n<< /Size 1 >>\nstartxref\n47\n%%EOF";
        assert!(!declares_encryption(classic));
        let enc = b"%PDF-1.7\nxref\n0 1\n0000000000 65535 f \ntrailer\n<< /Size 1 /Encrypt 5 0 R >>\nstartxref\n9\n%%EOF";
        assert!(declares_encryption(enc));
    }
}
