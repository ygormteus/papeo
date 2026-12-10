//! Etiquetas em mensagens do leitor do Talk (spec 60): a pessoa dá um nome
//! a uma mensagem (e, se quiser, uma anotação); a etiqueta guarda quando foi
//! posta e a própria cópia do texto, porque o Talk não guarda mensagens no
//! computador.
//!
//! `labels.json` fica em `sessions/<sessão>/papeo-talk`, com a conta dona
//! (`owner`). Isto não volta do servidor: arquivo de uma versão mais nova
//! não é regravado, e arquivo ilegível é posto de lado (`labels.json.bad`)
//! em vez de sumir. Arquivo de outra conta é apagado ao ser lido (o de
//! versão mais nova fica, de quem for: sai quando a conta sai ou troca).

use crate::talk;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

/// Pasta das etiquetas, dentro da pasta da sessão da conta.
pub const DIR: &str = "papeo-talk";
pub const FILE: &str = "labels.json";
const VERSION: u32 = 1;
/// Etiquetas por conta (no máximo).
pub const MAX: usize = 500;
pub const NAME_MAX: usize = 40;
pub const NOTE_MAX: usize = 500;
/// Cópia do texto da mensagem (caracteres).
pub const TEXT_MAX: usize = 4000;
const FILES_MAX: usize = 10;
const FILE_NAME_MAX: usize = 200;
const AUTHOR_MAX: usize = 100;
const ROOM_NAME_MAX: usize = 100;

/// A conta dona das etiquetas: o servidor e o id do usuário (o mesmo
/// quando a pessoa entra com outro nome de login, como o e-mail).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Owner {
    pub server: String,
    pub uid: String,
}

/// A cópia que a etiqueta guarda da mensagem.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    pub id: i64,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub own: bool,
    /// Quando a mensagem foi enviada (segundos Unix).
    #[serde(default)]
    pub time: i64,
    #[serde(default)]
    pub text: String,
    /// Nomes dos arquivos da mensagem (os arquivos ficam no Nextcloud).
    #[serde(default)]
    pub files: Vec<String>,
    /// Apagada no servidor: a cópia saiu junto (R6).
    #[serde(default)]
    pub deleted: bool,
}

/// Uma mensagem etiquetada.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Label {
    /// Token da conversa.
    pub room: String,
    /// Nome da conversa quando a etiqueta foi posta.
    #[serde(default)]
    pub room_name: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub note: String,
    /// Quando a etiqueta foi posta (segundos Unix); não muda ao editar.
    #[serde(default)]
    pub at: i64,
    pub msg: Kept,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelError {
    /// Conversa ou mensagem fora do formato do Talk.
    NotAllowed,
    /// 500 etiquetas na conta (R8).
    Full,
    /// Sem nome.
    NoName,
    /// O arquivo é de um Papeo mais novo: nada é gravado por cima.
    Newer,
    /// O arquivo está ilegível e não pôde ser posto de lado: nada é
    /// gravado por cima.
    Unreadable,
}

/// O que uma resposta do chat diz de uma mensagem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seen {
    /// Como ela está agora.
    Now(Kept),
    /// Foi apagada.
    Deleted(i64),
}

#[derive(Serialize)]
struct File<'a> {
    v: u32,
    owner: &'a Owner,
    labels: &'a [Label],
}

/// As etiquetas de uma conta.
#[derive(Debug)]
pub struct Book {
    owner: Owner,
    labels: Vec<Label>,
    /// O arquivo não pode ser regravado (e por quê): sem etiquetas na tela.
    blocked: Option<LabelError>,
}

/// Texto de uma linha, sem caracteres de controle, até `max` caracteres.
fn one_line(text: &str, max: usize) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.chars().take(max).collect::<String>().trim().to_owned()
}

/// Texto com quebras de linha; o resto dos controles sai.
fn lines(text: &str, max: usize) -> String {
    let clean: String = text
        .replace("\r\n", "\n")
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    clean.trim().chars().take(max).collect()
}

/// A cópia dentro dos limites (vale para o que vem da tela, do servidor e
/// do arquivo).
fn clean(k: &Kept) -> Kept {
    if k.deleted {
        return Kept {
            id: k.id,
            author: one_line(&k.author, AUTHOR_MAX),
            own: k.own,
            time: k.time.max(0),
            deleted: true,
            ..Kept::default()
        };
    }
    Kept {
        id: k.id,
        author: one_line(&k.author, AUTHOR_MAX),
        own: k.own,
        time: k.time.max(0),
        text: lines(&k.text, TEXT_MAX),
        files: k
            .files
            .iter()
            .map(|f| one_line(f, FILE_NAME_MAX))
            .filter(|f| !f.is_empty())
            .take(FILES_MAX)
            .collect(),
        deleted: false,
    }
}

/// Põe o arquivo ilegível de lado (`labels.json.bad`), para não sumir na
/// próxima gravação; se nem copiar der, as etiquetas ficam bloqueadas.
fn set_aside(path: &Path) -> Option<LabelError> {
    let bad = path.with_extension("json.bad");
    if std::fs::rename(path, &bad).is_ok() {
        return None;
    }
    // Preso por outro programa (antivírus no Windows): tenta a cópia.
    match std::fs::copy(path, &bad) {
        Ok(_) => None,
        Err(_) => Some(LabelError::Unreadable),
    }
}

impl Book {
    fn empty(owner: &Owner, blocked: Option<LabelError>) -> Book {
        Book {
            owner: owner.clone(),
            labels: Vec::new(),
            blocked,
        }
    }

    /// Lê as etiquetas de `owner` na pasta `dir`.
    pub fn load(dir: &Path, owner: &Owner) -> Book {
        let path = dir.join(FILE);
        // Preso por outro programa no instante da abertura (antivírus no
        // Windows): tenta mais duas vezes antes de desistir.
        let mut read = std::fs::read(&path);
        for _ in 0..2 {
            if !matches!(&read, Err(e) if e.kind() != std::io::ErrorKind::NotFound) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            read = std::fs::read(&path);
        }
        let bytes = match read {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Book::empty(owner, None),
            // Existe e não deu para ler agora: nada é gravado por cima.
            Err(_) => return Book::empty(owner, Some(LabelError::Unreadable)),
        };
        let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
            return Book::empty(owner, set_aside(&path));
        };
        if value.get("v").and_then(Value::as_u64) > Some(u64::from(VERSION)) {
            return Book::empty(owner, Some(LabelError::Newer));
        }
        let Some(list) = value.get("labels").and_then(Value::as_array) else {
            return Book::empty(owner, set_aside(&path));
        };
        // De outra conta (a conectada mudou): não aparece e sai do disco
        // (R7), com o que tinha sido posto de lado. Se nem apagar der,
        // nada é gravado por cima agora.
        let theirs = value
            .get("owner")
            .and_then(|o| serde_json::from_value::<Owner>(o.clone()).ok());
        if theirs.as_ref() != Some(owner) {
            let _ = std::fs::remove_file(path.with_extension("json.bad"));
            let gone = std::fs::remove_file(&path).is_ok();
            return Book::empty(owner, (!gone).then_some(LabelError::Unreadable));
        }
        // Entrada por entrada: uma malformada não derruba as outras, e o
        // arquivo como estava fica guardado ao lado.
        let parsed: Vec<Label> = list
            .iter()
            .filter_map(|v| serde_json::from_value::<Label>(v.clone()).ok())
            .collect();
        if parsed.len() != list.len() {
            let _ = std::fs::copy(&path, path.with_extension("json.bad"));
        }
        let mut seen = HashSet::new();
        let mut labels: Vec<Label> = parsed
            .into_iter()
            .filter(|l| talk::valid_token(&l.room) && l.msg.id > 0)
            .map(|l| Label {
                // Os mesmos limites de quem grava, para arquivo mexido à mão.
                name: one_line(&l.name, NAME_MAX),
                note: lines(&l.note, NOTE_MAX),
                room_name: one_line(&l.room_name, ROOM_NAME_MAX),
                msg: clean(&l.msg),
                ..l
            })
            .filter(|l| !l.name.is_empty())
            .filter(|l| seen.insert((l.room.clone(), l.msg.id)))
            .collect();
        labels.sort_by_key(|l| l.at);
        let extra = labels.len().saturating_sub(MAX);
        labels.drain(..extra);
        Book {
            owner: owner.clone(),
            labels,
            blocked: None,
        }
    }

    pub fn owner(&self) -> &Owner {
        &self.owner
    }

    /// O arquivo não pode ser regravado (mais novo ou ilegível).
    pub fn is_blocked(&self) -> bool {
        self.blocked.is_some()
    }

    /// A mesma pessoa passou a ter outro id (conta gravada antes de haver
    /// o id do usuário): as etiquetas seguem com ela na próxima gravação.
    pub fn set_owner(&mut self, owner: Owner) {
        self.owner = owner;
    }

    /// Todas as etiquetas, das postas por último para as primeiras (no
    /// mesmo segundo, a posta depois vem antes).
    pub fn labels(&self) -> Vec<Label> {
        let mut out = self.labels.clone();
        out.reverse();
        out.sort_by_key(|l| std::cmp::Reverse(l.at));
        out
    }

    /// A conversa tem mensagem etiquetada.
    pub fn has_room(&self, room: &str) -> bool {
        self.labels.iter().any(|l| l.room == room)
    }

    fn at(&self, room: &str, msg: i64) -> Option<usize> {
        self.labels
            .iter()
            .position(|l| l.room == room && l.msg.id == msg)
    }

    /// Põe ou muda a etiqueta de uma mensagem (R1, R2). Numa etiqueta que
    /// já existe mudam só o nome e a anotação: a data é a da primeira vez
    /// e a cópia acompanha o servidor (`sync`), não a tela.
    pub fn set(
        &mut self,
        room: &str,
        room_name: &str,
        name: &str,
        note: &str,
        msg: &Kept,
        now: i64,
    ) -> Result<(), LabelError> {
        if let Some(why) = self.blocked {
            return Err(why);
        }
        let name = one_line(name, NAME_MAX);
        if name.is_empty() {
            return Err(LabelError::NoName);
        }
        let note = lines(note, NOTE_MAX);
        if let Some(at) = self.at(room, msg.id) {
            let l = &mut self.labels[at];
            l.name = name;
            l.note = note;
            return Ok(());
        }
        if !talk::valid_token(room) || msg.id <= 0 {
            return Err(LabelError::NotAllowed);
        }
        if self.labels.len() >= MAX {
            return Err(LabelError::Full);
        }
        self.labels.push(Label {
            room: room.to_owned(),
            room_name: one_line(room_name, ROOM_NAME_MAX),
            name,
            note,
            at: now,
            msg: clean(&Kept {
                deleted: false,
                ..msg.clone()
            }),
        });
        Ok(())
    }

    /// Tira a etiqueta; `true` se havia.
    pub fn remove(&mut self, room: &str, msg: i64) -> Result<bool, LabelError> {
        if let Some(why) = self.blocked {
            return Err(why);
        }
        let Some(at) = self.at(room, msg) else {
            return Ok(false);
        };
        self.labels.remove(at);
        Ok(true)
    }

    /// O servidor mostrou mensagens da conversa (R6): a apagada perde a
    /// cópia e a editada a atualiza. `true` se alguma etiqueta mudou.
    pub fn sync(&mut self, room: &str, seen: &[Seen]) -> bool {
        if self.blocked.is_some() {
            return false;
        }
        let mut changed = false;
        for s in seen {
            let id = match s {
                Seen::Now(k) => k.id,
                Seen::Deleted(id) => *id,
            };
            let Some(at) = self.at(room, id) else {
                continue;
            };
            let old = &self.labels[at].msg;
            // Apagada não volta.
            if old.deleted {
                continue;
            }
            let fresh = match s {
                Seen::Deleted(_) => clean(&Kept {
                    deleted: true,
                    ..old.clone()
                }),
                Seen::Now(k) => {
                    let mut fresh = clean(k);
                    if fresh.author.is_empty() {
                        fresh.author = old.author.clone();
                    }
                    if fresh.time == 0 {
                        fresh.time = old.time;
                    }
                    fresh
                }
            };
            if *old != fresh {
                self.labels[at].msg = fresh;
                changed = true;
            }
        }
        changed
    }

    /// Grava as etiquetas (inteiro ou nada). Com o arquivo bloqueado, nada
    /// é gravado.
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        if self.blocked.is_some() {
            return Ok(());
        }
        let file = File {
            v: VERSION,
            owner: &self.owner,
            labels: &self.labels,
        };
        let data = serde_json::to_vec(&file).map_err(|e| e.to_string())?;
        crate::write_atomic(&dir.join(FILE), &data)
    }
}

/// O que a resposta do chat (`data` do OCS) diz de cada mensagem: como está
/// agora ou que foi apagada. Vale também para a mensagem respondida
/// (`parent`), que é por onde chegam as linhas escondidas "apagou" e
/// "editou".
pub fn observe(data: &Value, uid: &str) -> Vec<Seen> {
    let mut out = Vec::new();
    for m in data.as_array().into_iter().flatten() {
        if let Some(parent) = m.get("parent") {
            observe_one(parent, uid, &mut out);
        }
        observe_one(m, uid, &mut out);
    }
    out
}

fn observe_one(m: &Value, uid: &str, out: &mut Vec<Seen>) {
    let id = m.get("id").and_then(Value::as_i64).unwrap_or(0);
    if id <= 0 {
        return;
    }
    let text_of = |key: &str| m.get(key).and_then(Value::as_str).unwrap_or_default();
    let deleted = text_of("messageType") == "comment_deleted"
        || m.get("deleted").and_then(Value::as_bool).unwrap_or(false);
    if deleted {
        out.push(Seen::Deleted(id));
        return;
    }
    // Linha do sistema não recebe etiqueta; sem o texto (resposta
    // resumida) não há o que comparar.
    if !text_of("systemMessage").is_empty() || !m.get("message").is_some_and(Value::is_string) {
        return;
    }
    out.push(Seen::Now(Kept {
        id,
        author: text_of("actorDisplayName").trim().to_owned(),
        own: talk::is_own(m, uid),
        time: m.get("timestamp").and_then(Value::as_i64).unwrap_or(0),
        text: talk::render(m),
        files: talk::files(m).into_iter().map(|f| f.name).collect(),
        deleted: false,
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    const ROOM: &str = "abc12345";

    fn tmp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "papeo-talk-labels-{}",
            crate::service::random_hex()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn ana() -> Owner {
        Owner {
            server: "https://nuvem.example".into(),
            uid: "ana".into(),
        }
    }

    fn msg(id: i64, text: &str) -> Kept {
        Kept {
            id,
            author: "Bia".into(),
            own: false,
            time: 100,
            text: text.into(),
            files: Vec::new(),
            deleted: false,
        }
    }

    #[test]
    fn label_keeps_its_date_name_and_copy() {
        let dir = tmp();
        let mut b = Book::load(&dir, &ana());
        assert!(b.labels().is_empty());
        assert_eq!(
            b.set(ROOM, "Fiscal", " \n ", "", &msg(7, "oi"), 500),
            Err(LabelError::NoName)
        );
        let seen = Kept {
            files: vec![
                " guia.pdf ".into(),
                "\u{7}".into(),
                "x".repeat(FILE_NAME_MAX + 9),
            ],
            deleted: true,
            ..msg(7, " ISS de março:\r\nR$ 1.200\u{0} ")
        };
        b.set(
            ROOM,
            " Fiscal \n 2026 ",
            "  ISS\n do  mês ",
            " pagar dia 10\r\nconferir ",
            &seen,
            500,
        )
        .unwrap();
        let l = b.labels().remove(0);
        assert_eq!(l.name, "ISS do mês");
        assert_eq!(l.note, "pagar dia 10\nconferir");
        assert_eq!((l.at, l.room.as_str()), (500, ROOM));
        assert_eq!(l.room_name, "Fiscal 2026");
        // A cópia: texto com as quebras, sem controles; nomes de arquivo
        // numa linha e cortados; "apagada" não vem da tela.
        assert_eq!(l.msg.text, "ISS de março:\nR$ 1.200");
        assert_eq!(l.msg.files.len(), 2);
        assert_eq!(l.msg.files[0], "guia.pdf");
        assert_eq!(l.msg.files[1].chars().count(), FILE_NAME_MAX);
        assert!(!l.msg.deleted && l.msg.author == "Bia");
        // Mudar o nome não muda a data, a cópia, nem cria outra.
        b.set(ROOM, "Outro", "Impostos", "", &msg(7, "outro texto"), 900)
            .unwrap();
        let again = b.labels();
        assert_eq!(again.len(), 1);
        assert_eq!((again[0].name.as_str(), again[0].at), ("Impostos", 500));
        assert!(again[0].note.is_empty());
        assert_eq!(again[0].msg, l.msg);
        assert_eq!(again[0].room_name, "Fiscal 2026");
        // Nome, anotação e texto longos são cortados.
        b.set(
            ROOM,
            "",
            &"x".repeat(NAME_MAX + 20),
            &"n".repeat(NOTE_MAX + 400),
            &msg(7, ""),
            900,
        )
        .unwrap();
        b.set(
            ROOM,
            "",
            "longa",
            "",
            &msg(8, &"y".repeat(TEXT_MAX + 50)),
            901,
        )
        .unwrap();
        let all = b.labels();
        // Das postas por último para as primeiras; no mesmo segundo, a
        // posta depois vem antes.
        assert_eq!(all[0].msg.id, 8);
        b.set(ROOM, "", "mesmo segundo", "", &msg(9, "oi"), 901)
            .unwrap();
        assert_eq!(b.labels()[0].msg.id, 9);
        assert_eq!(b.remove(ROOM, 9), Ok(true));
        assert_eq!(all[0].msg.text.chars().count(), TEXT_MAX);
        assert_eq!(all[1].name.chars().count(), NAME_MAX);
        assert_eq!(all[1].note.chars().count(), NOTE_MAX);
        // Fica gravada e volta igual.
        b.save(&dir).unwrap();
        assert_eq!(Book::load(&dir, &ana()).labels(), all);
        // Tirar.
        assert_eq!(b.remove(ROOM, 7), Ok(true));
        assert_eq!(b.remove(ROOM, 7), Ok(false));
        assert!(b.has_room(ROOM) && !b.has_room("outra1234"));
        assert_eq!(b.labels().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn limits_and_what_cannot_be_labelled() {
        let mut b = Book::load(&tmp(), &ana());
        for (room, id) in [("../fora", 1), ("ab", 1), ("", 1), (ROOM, 0), (ROOM, -3)] {
            assert_eq!(
                b.set(room, "", "x", "", &msg(id, "oi"), 1),
                Err(LabelError::NotAllowed),
                "{room} {id}"
            );
        }
        for i in 1..=MAX as i64 {
            b.set(ROOM, "", "x", "", &msg(i, "oi"), i).unwrap();
        }
        assert_eq!(
            b.set(ROOM, "", "x", "", &msg(9_999, "oi"), 1),
            Err(LabelError::Full)
        );
        // No limite, mudar uma que já existe continua valendo.
        assert!(b.set(ROOM, "", "y", "", &msg(1, "oi"), 1).is_ok());
    }

    #[test]
    fn another_account_does_not_see_the_labels() {
        let dir = tmp();
        let mut b = Book::load(&dir, &ana());
        b.set(ROOM, "Fiscal", "ISS", "", &msg(7, "segredo da Ana"), 5)
            .unwrap();
        b.save(&dir).unwrap();
        // A mesma conta de novo: continuam.
        assert_eq!(Book::load(&dir, &ana()).labels().len(), 1);
        // Outro usuário no mesmo servidor, ou outro servidor: não aparecem
        // e saem do disco.
        let bia = Owner {
            uid: "bia".into(),
            ..ana()
        };
        std::fs::write(dir.join("labels.json.bad"), b"resto da Ana").unwrap();
        let mut other = Book::load(&dir, &bia);
        assert!(other.labels().is_empty());
        assert!(!dir.join(FILE).exists());
        assert!(!dir.join("labels.json.bad").exists());
        other
            .set(ROOM, "Fiscal", "minha", "", &msg(7, "da Bia"), 6)
            .unwrap();
        other.save(&dir).unwrap();
        let back = Book::load(&dir, &ana());
        assert!(back.labels().is_empty());
        assert!(!dir.join(FILE).exists());
        // A mesma pessoa com outro id: as etiquetas seguem com ela.
        let mut mine = Book::load(&dir, &ana());
        mine.set(ROOM, "Fiscal", "ISS", "", &msg(7, "da Ana"), 7)
            .unwrap();
        assert!(!mine.is_blocked());
        mine.set_owner(bia.clone());
        mine.save(&dir).unwrap();
        assert_eq!(Book::load(&dir, &bia).labels().len(), 1);
        // Arquivo sem dono (mexido à mão) também não é de ninguém.
        std::fs::write(dir.join(FILE), br#"{"v":1,"labels":[]}"#).unwrap();
        assert!(Book::load(&dir, &ana()).labels().is_empty());
        assert!(!dir.join(FILE).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_newer_or_broken_file_is_not_written_over() {
        // Versão mais nova (mesmo de outra conta): nada aparece e nada é
        // gravado por cima.
        let dir = tmp();
        let newer = br#"{"v":2,"owner":{"server":"x","uid":"y"},"labels":[],"futuro":true}"#;
        std::fs::write(dir.join(FILE), newer).unwrap();
        let mut b = Book::load(&dir, &ana());
        assert_eq!(
            b.set(ROOM, "", "x", "", &msg(1, "oi"), 1),
            Err(LabelError::Newer)
        );
        assert_eq!(b.remove(ROOM, 1), Err(LabelError::Newer));
        assert!(!b.sync(ROOM, &[Seen::Deleted(1)]));
        b.save(&dir).unwrap();
        assert_eq!(std::fs::read(dir.join(FILE)).unwrap(), newer);
        let _ = std::fs::remove_dir_all(dir);
        // Ilegível: posto de lado, e a conta segue com etiquetas novas.
        let dir = tmp();
        std::fs::write(dir.join(FILE), b"{quebrado").unwrap();
        let mut b = Book::load(&dir, &ana());
        assert!(b.labels().is_empty());
        assert_eq!(
            std::fs::read(dir.join("labels.json.bad")).unwrap(),
            b"{quebrado"
        );
        b.set(ROOM, "", "x", "", &msg(1, "oi"), 1).unwrap();
        b.save(&dir).unwrap();
        assert_eq!(Book::load(&dir, &ana()).labels().len(), 1);
        // Entradas inválidas, repetidas ou malformadas não entram; as
        // outras ficam, com os limites de quem grava.
        let bad = json!({"v": 1, "owner": ana(), "labels": [
            {"room": "../fora", "name": "x", "at": 1, "msg": {"id": 1}},
            {"room": ROOM, "name": "ok", "at": 2, "msg": {"id": 1, "text": "um"}},
            {"room": ROOM, "name": "repetida", "at": 3, "msg": {"id": 1}},
            {"room": ROOM, "name": " ", "at": 4, "msg": {"id": 2}},
            {"room": ROOM, "name": "sem mensagem", "at": 5},
            {"room": ROOM, "name": "número errado", "at": 5, "msg": {"id": 0}},
            {"room": ROOM, "name": "x".repeat(90), "at": 6,
             "msg": {"id": 3, "text": "y".repeat(TEXT_MAX + 50), "deleted": true, "files": ["a.pdf"]}},
        ]});
        std::fs::write(dir.join(FILE), serde_json::to_vec(&bad).unwrap()).unwrap();
        let labels = Book::load(&dir, &ana()).labels();
        assert_eq!(
            std::fs::read(dir.join("labels.json.bad")).unwrap(),
            serde_json::to_vec(&bad).unwrap()
        );
        let names: Vec<&str> = labels.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["x".repeat(NAME_MAX).as_str(), "ok"]);
        // Apagada no arquivo: sem texto nem arquivos.
        assert!(labels[0].msg.deleted);
        assert!(labels[0].msg.text.is_empty() && labels[0].msg.files.is_empty());
        assert_eq!(labels[1].msg.text, "um");
        let _ = std::fs::remove_dir_all(dir);
    }

    fn plain(id: i64, text: &str) -> Value {
        json!({"id": id, "actorType": "users", "actorId": "bia", "actorDisplayName": " Bia ",
               "timestamp": 100, "message": text, "messageType": "comment", "systemMessage": ""})
    }

    #[test]
    fn the_server_tells_what_was_edited_and_deleted() {
        let data = json!([
            plain(10, "valor novo"),
            // Arquivo: o texto é o nome dele.
            {"id": 11, "actorType": "users", "actorId": "ana", "actorDisplayName": "Ana",
             "timestamp": 101, "message": "{file}", "messageType": "comment", "systemMessage": "",
             "messageParameters": {"file": {"type": "file", "id": "9", "name": "guia.pdf", "path": "Talk/guia.pdf"}}},
            // Apagada: vem sem o conteúdo.
            {"id": 12, "messageType": "comment_deleted", "message": "Mensagem apagada", "systemMessage": ""},
            // Linhas escondidas: o alvo vem como mensagem respondida.
            {"id": 20, "systemMessage": "message_edited", "message": "{actor} editou",
             "parent": plain(13, "editada depois")},
            {"id": 21, "systemMessage": "message_deleted", "message": "{actor} apagou",
             "parent": {"id": 14, "messageType": "comment_deleted", "message": "Mensagem apagada"}},
            // Resposta a uma mensagem apagada, no formato resumido.
            {"id": 22, "actorDisplayName": "Bia", "message": "ok", "systemMessage": "",
             "parent": {"id": 15, "deleted": true}},
            // Linha do sistema e mensagem sem texto não dizem nada.
            {"id": 23, "systemMessage": "user_added", "message": "{actor} entrou"},
            {"id": 24, "systemMessage": ""},
            {"id": 0, "message": "sem número", "systemMessage": ""},
        ]);
        let seen = observe(&data, "ana");
        let ids: Vec<(i64, bool)> = seen
            .iter()
            .map(|s| match s {
                Seen::Now(k) => (k.id, false),
                Seen::Deleted(id) => (*id, true),
            })
            .collect();
        assert_eq!(
            ids,
            [
                (10, false),
                (11, false),
                (12, true),
                (13, false),
                (14, true),
                (15, true),
                (22, false)
            ]
        );
        let Seen::Now(file) = &seen[1] else {
            panic!("arquivo")
        };
        assert_eq!((file.text.as_str(), file.own), ("guia.pdf", true));
        assert_eq!(file.files, ["guia.pdf"]);
        assert!(observe(&json!({"nada": 1}), "ana").is_empty());

        let mut b = Book::load(&tmp(), &ana());
        for id in [10, 12, 13, 14, 15] {
            b.set(ROOM, "Fiscal", "ISS", "nota", &msg(id, "valor antigo"), id)
                .unwrap();
        }
        // De outra conversa: nada muda.
        assert!(!b.sync("outra1234", &seen));
        assert!(b.sync(ROOM, &seen));
        let of = |b: &Book, id: i64| b.labels().into_iter().find(|l| l.msg.id == id).unwrap();
        assert_eq!(of(&b, 10).msg.text, "valor novo");
        assert_eq!(of(&b, 10).msg.author, "Bia");
        assert_eq!(of(&b, 13).msg.text, "editada depois");
        for id in [12, 14, 15] {
            let l = of(&b, id);
            assert!(l.msg.deleted && l.msg.text.is_empty(), "{id}");
            // A etiqueta fica, com o nome, a anotação e a data.
            assert_eq!(
                (l.name.as_str(), l.note.as_str(), l.at),
                ("ISS", "nota", id)
            );
        }
        // De novo a mesma resposta: nada a gravar. E a apagada não volta.
        assert!(!b.sync(ROOM, &seen));
        assert!(!b.sync(ROOM, &[Seen::Now(msg(12, "voltou"))]));
        assert!(of(&b, 12).msg.deleted);
    }
}
