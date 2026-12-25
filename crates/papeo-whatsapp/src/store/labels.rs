//! Etiquetas em mensagens (spec 57): a pessoa dá um nome a uma mensagem
//! (e, se quiser, uma anotação); a etiqueta guarda quando foi posta e a
//! própria cópia do texto e, em voz e áudio, do arquivo, para continuar à
//! mão depois que a mensagem sai do histórico guardado.
//!
//! `labels.json` fica na pasta da conta, com as cópias de áudio em
//! `labels/<chave>`. Diferente do resto da pasta, isto não volta do
//! WhatsApp: arquivo de uma versão mais nova não é regravado, e arquivo
//! ilegível é posto de lado (`labels.json.bad`) em vez de sumir.

use super::*;

pub const LABELS_FILE: &str = "labels.json";
const LABELS_DIR: &str = "labels";
const LABELS_VERSION: u32 = 1;
/// Etiquetas por conta (no máximo).
pub const LABELS_MAX: usize = 500;
pub const LABEL_NAME_MAX: usize = 40;
pub const LABEL_NOTE_MAX: usize = 500;
/// Cópia do texto da mensagem (caracteres).
const LABEL_TEXT_MAX: usize = 4000;
/// Cópia de um áudio (bytes) e de todos os áudios da conta.
pub const LABEL_AUDIO_MAX: u64 = 16 * 1024 * 1024;
pub const LABEL_AUDIO_TOTAL: u64 = 300 * 1024 * 1024;

/// Uma mensagem etiquetada.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Label {
    /// Identificador próprio (hex): também o nome do arquivo do áudio.
    pub key: String,
    /// Conversa da mensagem.
    pub chat: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Quando a etiqueta foi posta (segundos Unix); não muda ao editar.
    #[serde(default)]
    pub at: i64,
    /// Cópia enxuta da mensagem (sem miniatura, citação nem o que serve
    /// para baixar a mídia).
    pub msg: Msg,
    /// A cópia do áudio está em disco.
    #[serde(default, skip_serializing_if = "is_false")]
    pub audio: bool,
}

/// Etiqueta para a tela.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelView {
    #[serde(flatten)]
    pub label: Label,
    /// Nome da conversa agora.
    pub chat_name: String,
    pub group: bool,
    /// Conversa trancada (R9): quem chama decide se mostra.
    pub locked: bool,
    /// Voz ou áudio sem a cópia do arquivo (R5).
    pub audio_missing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelError {
    /// A mensagem não está guardada (nem já etiquetada).
    NotFound,
    /// Visualização única ou apagada (R10); linha de chamada não é achada
    /// como mensagem e sai como `NotFound`.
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

#[derive(Serialize)]
struct LabelsFile<'a> {
    v: u32,
    labels: &'a [Label],
}

pub(super) struct Loaded {
    pub labels: Vec<Label>,
    /// O arquivo não pode ser regravado (e por quê): etiquetas só na
    /// leitura, vazias.
    pub blocked: Option<LabelError>,
}

fn is_key(key: &str) -> bool {
    key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit())
}

fn key_of(chat: &str, id: &str, now: i64) -> String {
    let mut h = Sha256::new();
    h.update(chat.as_bytes());
    h.update([0]);
    h.update(id.as_bytes());
    h.update([0]);
    h.update(now.to_le_bytes());
    h.finalize()
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Texto de uma linha, sem caracteres de controle, até `max` caracteres.
fn one_line(text: &str, max: usize) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.chars().take(max).collect()
}

/// Anotação: quebras de linha ficam; o resto dos controles sai.
fn note_text(text: &str) -> String {
    let clean: String = text
        .replace("\r\n", "\n")
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    clean.trim().chars().take(LABEL_NOTE_MAX).collect()
}

/// A cópia que a etiqueta guarda da mensagem.
fn copy_of(m: &Msg) -> Msg {
    Msg {
        id: m.id.clone(),
        from_me: m.from_me,
        sender: m.sender.clone(),
        sender_name: m.sender_name.clone(),
        ts: m.ts,
        kind: m.kind,
        text: m.text.chars().take(LABEL_TEXT_MAX).collect(),
        file_name: m.file_name.clone(),
        mime: m.mime.clone(),
        size: m.size,
        seconds: m.seconds,
        edited: m.edited,
        revoked: m.revoked,
        forwarded: m.forwarded,
        mentions: m.mentions.clone(),
        transcript: m.transcript.as_deref().map(transcript_text),
        ..Msg::default()
    }
}

/// A cópia refeita a partir da mensagem da conversa. A transcrição que só a
/// cópia tinha (feita quando a mensagem já tinha saído do histórico) fica.
fn refreshed(old: &Msg, live: &Msg) -> Msg {
    let mut fresh = copy_of(live);
    if fresh.transcript.is_none() && !live.revoked {
        fresh.transcript = old.transcript.clone();
    }
    fresh
}

fn is_audio(kind: Kind) -> bool {
    matches!(kind, Kind::Voice | Kind::Audio)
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

pub(super) fn load(dir: &Path) -> Loaded {
    let path = dir.join(LABELS_FILE);
    let empty = |blocked| Loaded {
        labels: Vec::new(),
        blocked,
    };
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
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return empty(None),
        // Existe e não deu para ler agora: nada é gravado por cima.
        Err(_) => return empty(Some(LabelError::Unreadable)),
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return empty(set_aside(&path));
    };
    if value.get("v").and_then(|v| v.as_u64()) > Some(u64::from(LABELS_VERSION)) {
        return empty(Some(LabelError::Newer));
    }
    let Some(list) = value.get("labels").and_then(|l| l.as_array()) else {
        return empty(set_aside(&path));
    };
    // Entrada por entrada: uma malformada não derruba as outras. Com
    // alguma malformada, o arquivo como estava fica guardado ao lado e as
    // cópias de áudio não são varridas (a entrada pode ser recuperada).
    let parsed: Vec<Label> = list
        .iter()
        .filter_map(|v| serde_json::from_value::<Label>(v.clone()).ok())
        .collect();
    let malformed = parsed.len() != list.len();
    if malformed {
        let _ = std::fs::copy(&path, path.with_extension("json.bad"));
    }
    let mut seen = HashSet::new();
    let mut labels: Vec<Label> = parsed
        .into_iter()
        .filter(|l| is_key(&l.key) && !l.chat.is_empty() && !l.msg.id.is_empty())
        .map(|mut l| {
            // Os mesmos limites de quem grava, para arquivo mexido à mão.
            l.name = one_line(&l.name, LABEL_NAME_MAX);
            l.note = note_text(&l.note);
            l.msg = copy_of(&l.msg);
            l
        })
        .filter(|l| !l.name.is_empty())
        .filter(|l| seen.insert((l.chat.clone(), l.msg.id.clone())))
        .collect();
    labels.sort_by_key(|l| l.at);
    let extra = labels.len().saturating_sub(LABELS_MAX);
    labels.drain(..extra);
    // A cópia do áudio que sumiu do disco deixa de constar (pode ser
    // refeita); arquivo sem etiqueta sai da pasta.
    let folder = dir.join(LABELS_DIR);
    for l in labels.iter_mut().filter(|l| l.audio) {
        l.audio = !l.msg.revoked && folder.join(&l.key).is_file();
    }
    let kept: HashSet<&str> = labels
        .iter()
        .filter(|l| l.audio)
        .map(|l| l.key.as_str())
        .collect();
    let entries = (!malformed).then(|| std::fs::read_dir(&folder).ok());
    if let Some(entries) = entries.flatten() {
        for entry in entries.filter_map(Result::ok) {
            if !entry.file_name().to_str().is_some_and(|n| kept.contains(n)) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    Loaded {
        labels,
        blocked: None,
    }
}

impl Store {
    /// As etiquetas mudaram: gravar e avisar a tela.
    fn touch_labels(&mut self) {
        self.labels_dirty = true;
        self.labels_changed = true;
    }

    /// As etiquetas mudaram desde a última pergunta (para avisar a tela).
    pub fn take_labels_changed(&mut self) -> bool {
        std::mem::take(&mut self.labels_changed)
    }

    fn label_path(&self, key: &str) -> PathBuf {
        self.dir.join(LABELS_DIR).join(key)
    }

    fn label_at(&self, chat: &str, id: &str) -> Option<usize> {
        self.labels
            .iter()
            .position(|l| l.chat == chat && l.msg.id == id)
    }

    fn label_view(&self, l: &Label) -> LabelView {
        let chat = self.chats.get(&l.chat);
        LabelView {
            // A conversa pode ter saído pelo teto de conversas: o nome vem
            // de onde ainda houver, e o grupo, do endereço.
            chat_name: chat
                .and_then(|c| self.display_name(c))
                .or_else(|| self.name_of(&l.chat))
                .or_else(|| phone_of(&l.chat))
                .unwrap_or_default(),
            group: l.chat.ends_with("@g.us"),
            locked: chat.is_some_and(|c| c.locked),
            audio_missing: is_audio(l.msg.kind) && !l.msg.revoked && !l.audio,
            label: Label {
                msg: self.named(l.msg.clone()),
                ..l.clone()
            },
        }
    }

    /// Todas as etiquetas da conta, das postas por último para as primeiras.
    pub fn labels(&self) -> Vec<LabelView> {
        let mut out: Vec<LabelView> = self.labels.iter().map(|l| self.label_view(l)).collect();
        out.sort_by_key(|l| std::cmp::Reverse(l.label.at));
        out
    }

    /// Põe ou muda a etiqueta de uma mensagem (R1, R2). A data é a da
    /// primeira vez; a cópia da mensagem é refeita se ela ainda está
    /// guardada na conversa.
    pub fn set_label(
        &mut self,
        chat: &str,
        id: &str,
        name: &str,
        note: &str,
        now: i64,
    ) -> Result<LabelView, LabelError> {
        if let Some(why) = self.labels_blocked {
            return Err(why);
        }
        let name = one_line(name, LABEL_NAME_MAX);
        if name.is_empty() {
            return Err(LabelError::NoName);
        }
        let note = note_text(note);
        let live = self.find(chat, id);
        let at = match self.label_at(chat, id) {
            Some(at) => {
                let l = &mut self.labels[at];
                l.name = name;
                l.note = note;
                if let Some(m) = &live {
                    l.msg = refreshed(&l.msg, m);
                }
                at
            }
            None => {
                let m = live.ok_or(LabelError::NotFound)?;
                if m.view_once || m.revoked {
                    return Err(LabelError::NotAllowed);
                }
                if self.labels.len() >= LABELS_MAX {
                    return Err(LabelError::Full);
                }
                self.labels.push(Label {
                    key: key_of(chat, id, now),
                    chat: chat.to_owned(),
                    name,
                    note,
                    at: now,
                    msg: copy_of(&m),
                    audio: false,
                });
                self.labels.len() - 1
            }
        };
        self.touch_labels();
        Ok(self.label_view(&self.labels[at]))
    }

    /// Tira a etiqueta (e a cópia do áudio).
    pub fn remove_label(&mut self, chat: &str, id: &str) -> bool {
        let Some(at) = self.label_at(chat, id) else {
            return false;
        };
        if self.labels_blocked.is_some() {
            return false;
        }
        let gone = self.labels.remove(at);
        let _ = std::fs::remove_file(self.label_path(&gone.key));
        self.touch_labels();
        true
    }

    /// A etiqueta pede a cópia do áudio (voz ou áudio, ainda sem ela).
    pub fn label_wants_audio(&self, chat: &str, id: &str) -> bool {
        self.label_at(chat, id).is_some_and(|at| {
            let l = &self.labels[at];
            is_audio(l.msg.kind) && !l.msg.revoked && !l.audio
        })
    }

    /// Guarda a cópia do áudio da mensagem etiquetada (R5): só se a
    /// etiqueta ainda existe, o arquivo cabe e o total da conta também.
    pub fn put_label_audio(&mut self, chat: &str, id: &str, bytes: &[u8]) -> bool {
        if self.retired || self.labels_blocked.is_some() || !self.label_wants_audio(chat, id) {
            return false;
        }
        let Some(at) = self.label_at(chat, id) else {
            return false;
        };
        let size = bytes.len() as u64;
        if size == 0 || size > LABEL_AUDIO_MAX {
            return false;
        }
        let folder = self.dir.join(LABELS_DIR);
        // Só as cópias das etiquetas que existem contam no total.
        let used: u64 = self
            .labels
            .iter()
            .filter(|l| l.audio)
            .filter_map(|l| std::fs::metadata(self.label_path(&l.key)).ok())
            .map(|m| m.len())
            .sum();
        if used.saturating_add(size) > LABEL_AUDIO_TOTAL {
            return false;
        }
        let path = self.label_path(&self.labels[at].key);
        if std::fs::create_dir_all(&folder).is_err() || write_atomic(&path, bytes).is_err() {
            return false;
        }
        self.labels[at].audio = true;
        self.touch_labels();
        true
    }

    /// Onde está a cópia do áudio de uma mensagem etiquetada, e o tipo
    /// dela (quem chama lê o arquivo fora do lock do guarda).
    pub fn label_audio(&self, chat: &str, id: &str) -> Option<(PathBuf, Kind, Option<String>)> {
        let l = &self.labels[self.label_at(chat, id)?];
        if !l.audio || l.msg.revoked {
            return None;
        }
        Some((self.label_path(&l.key), l.msg.kind, l.msg.mime.clone()))
    }

    /// Transcrição de um áudio que só a etiqueta ainda guarda (spec 58,
    /// R6); `true` se foi guardada.
    pub(super) fn label_transcript(&mut self, chat: &str, id: &str, text: &str) -> bool {
        let Some(at) = self.label_at(chat, id) else {
            return false;
        };
        let m = &mut self.labels[at].msg;
        if m.revoked || !is_audio(m.kind) {
            return false;
        }
        m.transcript = Some(text.to_owned());
        self.touch_labels();
        true
    }

    /// A cópia do áudio sumiu do disco: a etiqueta volta a pedi-la.
    pub fn label_audio_lost(&mut self, chat: &str, id: &str) {
        let Some(at) = self.label_at(chat, id) else {
            return;
        };
        if self.labels[at].audio && !self.label_path(&self.labels[at].key).is_file() {
            self.labels[at].audio = false;
            self.touch_labels();
        }
    }

    /// A mensagem mudou no histórico (edição, apagada para todos): a cópia
    /// acompanha (R6). Apagada perde o texto e o áudio.
    pub(super) fn sync_label(&mut self, chat: &str, msg: &Msg) {
        let Some(at) = self.label_at(chat, &msg.id) else {
            return;
        };
        let fresh = refreshed(&self.labels[at].msg, msg);
        if self.labels[at].msg == fresh {
            return;
        }
        self.labels[at].msg = fresh;
        if msg.revoked {
            self.drop_label_audio(at);
        }
        self.touch_labels();
    }

    fn drop_label_audio(&mut self, at: usize) {
        let _ = std::fs::remove_file(self.label_path(&self.labels[at].key));
        self.labels[at].audio = false;
    }

    /// Edição (`text`) ou apagada para todos de uma mensagem que já saiu do
    /// histórico: vale para a cópia, com a mesma conferência de autoria.
    pub(super) fn label_remote(
        &mut self,
        chat: &str,
        target: &str,
        inc: &Incoming,
        text: Option<&str>,
    ) {
        let Some(at) = self.label_at(chat, target) else {
            return;
        };
        if !same_author(&self.labels[at].msg, inc) || self.labels[at].msg.revoked {
            return;
        }
        match text {
            Some(text) => {
                let m = &mut self.labels[at].msg;
                m.text = text.chars().take(LABEL_TEXT_MAX).collect();
                m.edited = true;
            }
            None => {
                let m = &mut self.labels[at].msg;
                m.revoked = true;
                m.text.clear();
                m.file_name = None;
                m.transcript = None;
                self.drop_label_audio(at);
            }
        }
        self.touch_labels();
    }

    /// Conversa apagada: as etiquetas dela saem (R7).
    pub(super) fn drop_labels(&mut self, chat: &str) {
        let keys: Vec<String> = self
            .labels
            .iter()
            .filter(|l| l.chat == chat)
            .map(|l| l.key.clone())
            .collect();
        if keys.is_empty() {
            return;
        }
        for key in &keys {
            let _ = std::fs::remove_file(self.label_path(key));
        }
        self.labels.retain(|l| l.chat != chat);
        self.touch_labels();
    }

    /// A conversa mudou de endereço (LID → número): as etiquetas vão
    /// junto; a mesma mensagem etiquetada nos dois endereços fica uma vez.
    pub(super) fn rekey_labels(&mut self, from: &str, to: &str) {
        if !self.labels.iter().any(|l| l.chat == from) {
            return;
        }
        let taken: HashSet<String> = self
            .labels
            .iter()
            .filter(|l| l.chat == to)
            .map(|l| l.msg.id.clone())
            .collect();
        let mut dropped = Vec::new();
        self.labels.retain(|l| {
            let repeated = l.chat == from && taken.contains(&l.msg.id);
            if repeated {
                dropped.push(l.key.clone());
            }
            !repeated
        });
        for key in dropped {
            let _ = std::fs::remove_file(self.label_path(&key));
        }
        for l in self.labels.iter_mut().filter(|l| l.chat == from) {
            l.chat = to.to_owned();
        }
        self.touch_labels();
    }

    /// Grava as etiquetas (chamado pelo `flush`).
    pub(super) fn write_labels(&mut self) -> std::io::Result<()> {
        if self.labels_blocked.is_some() {
            self.labels_dirty = false;
            return Ok(());
        }
        let file = LabelsFile {
            v: LABELS_VERSION,
            labels: &self.labels,
        };
        let data = serde_json::to_vec(&file).map_err(std::io::Error::other)?;
        write_atomic(&self.dir.join(LABELS_FILE), &data)?;
        self.labels_dirty = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::Body;

    const ANA: &str = "5511999990000@s.whatsapp.net";

    fn tmp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "papeo-wa-labels-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn inc(chat: &str, id: &str, ts: i64, body: Body) -> Incoming {
        Incoming {
            id: id.into(),
            chat: chat.into(),
            chat_alt: None,
            sender: chat.into(),
            sender_alt: None,
            push_name: "Ana".into(),
            from_me: false,
            is_group: false,
            ts,
            parsed: Parsed::Body(body),
            media: None,
            votes: Vec::new(),
        }
    }

    fn text(chat: &str, id: &str, ts: i64, text: &str) -> Incoming {
        inc(
            chat,
            id,
            ts,
            Body {
                text: text.into(),
                ..Body::default()
            },
        )
    }

    fn voice(chat: &str, id: &str, ts: i64) -> Incoming {
        inc(
            chat,
            id,
            ts,
            Body {
                kind: Kind::Voice,
                seconds: Some(42),
                mime: Some("audio/ogg; codecs=opus".into()),
                ..Body::default()
            },
        )
    }

    fn act(chat: &str, id: &str, parsed: Parsed) -> Incoming {
        Incoming {
            parsed,
            ..text(chat, id, 999, "")
        }
    }

    #[test]
    fn label_keeps_its_date_name_and_copy() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(&text(ANA, "m1", 100, "ISS de março: R$ 1.200"), true);
        assert_eq!(
            s.set_label(ANA, "nada", "ISS", "", 500).unwrap_err(),
            LabelError::NotFound
        );
        assert_eq!(
            s.set_label(ANA, "m1", " \n ", "", 500).unwrap_err(),
            LabelError::NoName
        );
        let v = s
            .set_label(
                ANA,
                "m1",
                "  ISS\n do  mês ",
                " pagar dia 10\r\nconferir ",
                500,
            )
            .unwrap();
        assert_eq!(v.label.name, "ISS do mês");
        assert_eq!(v.label.note, "pagar dia 10\nconferir");
        assert_eq!(v.label.at, 500);
        assert_eq!(v.label.msg.text, "ISS de março: R$ 1.200");
        assert_eq!(v.chat_name, "Ana");
        assert!(!v.audio_missing && !v.locked);
        // Mudar o nome não muda a data nem cria outra.
        let v = s.set_label(ANA, "m1", "Impostos", "", 900).unwrap();
        assert_eq!((v.label.name.as_str(), v.label.at), ("Impostos", 500));
        assert!(v.label.note.is_empty());
        assert_eq!(s.labels().len(), 1);
        // Nome e anotação longos são cortados.
        let long = "x".repeat(LABEL_NAME_MAX + 20);
        let v = s
            .set_label(ANA, "m1", &long, &"n".repeat(900), 900)
            .unwrap();
        assert_eq!(v.label.name.chars().count(), LABEL_NAME_MAX);
        assert_eq!(v.label.note.chars().count(), LABEL_NOTE_MAX);
        // Fica gravada e volta igual.
        s.flush().unwrap();
        let again = Store::open(&dir);
        assert_eq!(again.labels(), s.labels());
        // Tirar.
        assert!(s.remove_label(ANA, "m1"));
        assert!(!s.remove_label(ANA, "m1"));
        assert!(s.labels().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn label_outlives_the_history_cap_with_text_and_audio() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(&voice(ANA, "audio", 10), true);
        s.apply(&text(ANA, "texto", 11, "folha de pagamento"), true);
        let v = s.set_label(ANA, "audio", "Folha", "", 50).unwrap();
        assert!(v.audio_missing, "ainda sem a cópia do arquivo");
        s.set_label(ANA, "texto", "Folha", "", 60).unwrap();
        assert!(s.label_wants_audio(ANA, "audio"));
        assert!(!s.label_wants_audio(ANA, "texto"));
        // A cópia do áudio: só de etiqueta de áudio, com tamanho que cabe.
        assert!(!s.put_label_audio(ANA, "texto", b"ogg"));
        assert!(!s.put_label_audio(ANA, "audio", b""));
        let big = vec![0u8; LABEL_AUDIO_MAX as usize + 1];
        assert!(!s.put_label_audio(ANA, "audio", &big), "acima de 16 MB");
        assert!(s.put_label_audio(ANA, "audio", b"OggS-audio"));
        assert!(!s.put_label_audio(ANA, "audio", b"de novo"), "já tem");
        let (path, kind, mime) = s.label_audio(ANA, "audio").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"OggS-audio");
        assert_eq!(kind, Kind::Voice);
        assert_eq!(mime.as_deref(), Some("audio/ogg; codecs=opus"));
        assert!(s.label_audio(ANA, "texto").is_none());
        // A conversa passa do limite: as mensagens saem, as etiquetas ficam.
        for i in 0..(MSGS_MAX as i64 + 5) {
            s.apply(&text(ANA, &format!("n{i}"), 100 + i, "oi"), true);
        }
        assert!(s.find(ANA, "audio").is_none() && s.find(ANA, "texto").is_none());
        s.flush().unwrap();
        let mut again = Store::open(&dir);
        let labels = again.labels();
        assert_eq!(labels.len(), 2);
        // Das postas por último para as primeiras.
        assert_eq!(labels[0].label.msg.text, "folha de pagamento");
        assert_eq!(labels[1].label.msg.seconds, Some(42));
        assert!(!labels[1].audio_missing);
        let (path, _, _) = again.label_audio(ANA, "audio").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"OggS-audio");
        // A cópia some do disco: a etiqueta volta a pedi-la, agora e ao reabrir.
        std::fs::remove_file(&path).unwrap();
        assert!(Store::open(&dir).label_wants_audio(ANA, "audio"));
        again.label_audio_lost(ANA, "audio");
        assert!(again.label_audio(ANA, "audio").is_none());
        assert!(again.put_label_audio(ANA, "audio", b"OggS-audio"));
        // Sem a mensagem no histórico ainda dá para renomear.
        let v = again
            .set_label(ANA, "audio", "Folha 2026", "", 999)
            .unwrap();
        assert_eq!((v.label.name.as_str(), v.label.at), ("Folha 2026", 50));
        assert_eq!(v.label.msg.seconds, Some(42));
        // Tirar a etiqueta apaga o arquivo.
        let key = v.label.key.clone();
        assert!(dir.join(LABELS_DIR).join(&key).exists());
        assert!(again.remove_label(ANA, "audio"));
        assert!(!dir.join(LABELS_DIR).join(&key).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn revoke_and_edit_reach_the_copy_even_after_the_cap() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(&voice(ANA, "audio", 10), true);
        s.apply(&text(ANA, "texto", 11, "valor antigo"), true);
        s.set_label(ANA, "audio", "A", "", 50).unwrap();
        s.set_label(ANA, "texto", "T", "nota", 51).unwrap();
        assert!(s.put_label_audio(ANA, "audio", b"OggS"));
        // Ainda no histórico: a edição chega à cópia.
        s.apply(
            &act(
                ANA,
                "e1",
                Parsed::Edit {
                    target: "texto".into(),
                    text: "valor novo".into(),
                },
            ),
            true,
        );
        let t = |s: &Store| {
            s.labels()
                .into_iter()
                .find(|l| l.label.name == "T")
                .unwrap()
        };
        assert_eq!(t(&s).label.msg.text, "valor novo");
        assert!(t(&s).label.msg.edited);
        // Fora do histórico: edição e apagada valem para a cópia.
        for i in 0..(MSGS_MAX as i64 + 5) {
            s.apply(&text(ANA, &format!("n{i}"), 100 + i, "oi"), true);
        }
        s.apply(
            &act(
                ANA,
                "e2",
                Parsed::Edit {
                    target: "texto".into(),
                    text: "valor final".into(),
                },
            ),
            true,
        );
        assert_eq!(t(&s).label.msg.text, "valor final");
        // Só o autor: uma "apagada" vinda de mim não mexe na mensagem dela.
        let mut mine = act(
            ANA,
            "r0",
            Parsed::Revoke {
                target: "audio".into(),
            },
        );
        mine.from_me = true;
        s.apply(&mine, true);
        assert!(s.label_audio(ANA, "audio").is_some());
        s.apply(
            &act(
                ANA,
                "r1",
                Parsed::Revoke {
                    target: "audio".into(),
                },
            ),
            true,
        );
        let a = s
            .labels()
            .into_iter()
            .find(|l| l.label.name == "A")
            .unwrap();
        assert!(a.label.msg.revoked && !a.label.audio && !a.audio_missing);
        assert!(s.label_audio(ANA, "audio").is_none());
        assert!(!dir.join(LABELS_DIR).join(&a.label.key).exists());
        // Apagada: a etiqueta fica (nome e anotação), sem o conteúdo.
        s.apply(
            &act(
                ANA,
                "r2",
                Parsed::Revoke {
                    target: "texto".into(),
                },
            ),
            true,
        );
        let l = t(&s);
        assert!(l.label.msg.revoked && l.label.msg.text.is_empty());
        assert_eq!(l.label.note, "nota");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn deleting_and_moving_the_chat_follow_the_labels() {
        let dir = tmp();
        let lid = "123@lid";
        let mut s = Store::open(&dir);
        s.apply(&text(lid, "a", 10, "um"), true);
        s.apply(&text(lid, "b", 11, "dois"), true);
        s.apply(&text(ANA, "c", 12, "três"), true);
        s.set_label(lid, "a", "L", "", 50).unwrap();
        s.set_label(lid, "b", "L", "", 51).unwrap();
        s.set_label(ANA, "c", "L", "", 52).unwrap();
        // O LID vira o número: as etiquetas vão junto.
        s.learn(lid, ANA);
        assert!(s.labels().iter().all(|l| l.label.chat == ANA));
        assert_eq!(s.labels().len(), 3);
        // Limpar a conversa mantém as etiquetas (como as favoritas).
        assert!(s.clear_chat(ANA));
        assert_eq!(s.labels().len(), 3);
        // "Apagar para mim" de uma mensagem guardada tira a etiqueta dela.
        s.apply(&text(ANA, "d", 13, "quatro"), true);
        s.set_label(ANA, "d", "L", "", 53).unwrap();
        assert!(s.delete_message(ANA, "d"));
        assert_eq!(s.labels().len(), 3);
        // Apagar a conversa tira todas.
        assert!(s.delete_chat(ANA));
        assert!(s.labels().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn limits_and_what_cannot_be_labelled() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(
            &inc(
                ANA,
                "once",
                5,
                Body {
                    kind: Kind::Image,
                    view_once: true,
                    ..Body::default()
                },
            ),
            true,
        );
        assert_eq!(
            s.set_label(ANA, "once", "x", "", 1).unwrap_err(),
            LabelError::NotAllowed
        );
        s.apply(&text(ANA, "gone", 6, "some"), true);
        s.apply(
            &act(
                ANA,
                "r",
                Parsed::Revoke {
                    target: "gone".into(),
                },
            ),
            true,
        );
        assert_eq!(
            s.set_label(ANA, "gone", "x", "", 1).unwrap_err(),
            LabelError::NotAllowed
        );
        for i in 0..LABELS_MAX as i64 {
            s.apply(&text(ANA, &format!("m{i}"), 10 + i, "oi"), true);
            s.set_label(ANA, &format!("m{i}"), "x", "", i).unwrap();
        }
        s.apply(&text(ANA, "extra", 9_999, "oi"), true);
        assert_eq!(
            s.set_label(ANA, "extra", "x", "", 1).unwrap_err(),
            LabelError::Full
        );
        // No limite, mudar uma que já existe continua valendo.
        assert!(s.set_label(ANA, "m0", "y", "", 1).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_newer_or_broken_file_is_not_written_over() {
        // Versão mais nova: nada aparece e nada é gravado por cima.
        let dir = tmp();
        let newer = br#"{"v":2,"labels":[],"futuro":true}"#;
        std::fs::write(dir.join(LABELS_FILE), newer).unwrap();
        let mut s = Store::open(&dir);
        s.apply(&text(ANA, "m1", 100, "oi"), true);
        assert_eq!(
            s.set_label(ANA, "m1", "x", "", 1).unwrap_err(),
            LabelError::Newer
        );
        s.flush().unwrap();
        assert_eq!(std::fs::read(dir.join(LABELS_FILE)).unwrap(), newer);
        let _ = std::fs::remove_dir_all(dir);
        // Ilegível: posto de lado, e a conta segue com etiquetas novas.
        let dir = tmp();
        std::fs::write(dir.join(LABELS_FILE), b"{quebrado").unwrap();
        let mut s = Store::open(&dir);
        assert!(s.labels().is_empty());
        assert_eq!(
            std::fs::read(dir.join("labels.json.bad")).unwrap(),
            b"{quebrado"
        );
        s.apply(&text(ANA, "m1", 100, "oi"), true);
        s.set_label(ANA, "m1", "x", "", 1).unwrap();
        s.flush().unwrap();
        assert_eq!(Store::open(&dir).labels().len(), 1);
        // Entradas inválidas ou repetidas do arquivo não entram.
        let bad = serde_json::json!({"v": 1, "labels": [
            {"key": "../fora", "chat": ANA, "name": "x", "at": 1, "msg": {"id": "a"}},
            {"key": "00112233445566778899aabbccddeeff", "chat": ANA, "name": "ok", "at": 2, "msg": {"id": "a"}},
            {"key": "ffeeddccbbaa99887766554433221100", "chat": ANA, "name": "repetida", "at": 3, "msg": {"id": "a"}},
            {"key": "0123456789abcdef0123456789abcdef", "chat": ANA, "name": " ", "at": 4, "msg": {"id": "b"}},
            {"key": "89abcdef0123456789abcdef01234567", "chat": ANA, "name": "sem mensagem", "at": 5},
            {"key": "abcdef0123456789abcdef0123456789", "chat": "1203630000@g.us", "name": "x".repeat(90), "at": 6,
             "audio": true, "msg": {"id": "g", "kind": "voice", "text": "y".repeat(LABEL_TEXT_MAX + 50)}},
        ]});
        std::fs::write(dir.join(LABELS_FILE), serde_json::to_vec(&bad).unwrap()).unwrap();
        // Com entrada malformada, o arquivo como estava fica ao lado e a
        // pasta das cópias não é varrida.
        std::fs::create_dir_all(dir.join(LABELS_DIR)).unwrap();
        std::fs::write(dir.join(LABELS_DIR).join("orfao"), b"x").unwrap();
        let mut s = Store::open(&dir);
        assert!(dir.join(LABELS_DIR).join("orfao").exists());
        assert_eq!(
            std::fs::read(dir.join("labels.json.bad")).unwrap(),
            serde_json::to_vec(&bad).unwrap()
        );
        let labels = s.labels();
        let names: Vec<&str> = labels.iter().map(|l| l.label.name.as_str()).collect();
        // Uma entrada malformada não derruba as outras; os limites valem
        // também para o que vem do arquivo.
        assert_eq!(names, ["x".repeat(LABEL_NAME_MAX).as_str(), "ok"]);
        assert_eq!(labels[0].label.msg.text.chars().count(), LABEL_TEXT_MAX);
        // A conversa não existe mais (saiu pelo teto): grupo pelo endereço,
        // e a cópia do áudio que não está no disco deixa de constar.
        assert!(labels[0].group && labels[0].chat_name.is_empty());
        assert!(!labels[0].label.audio && labels[0].audio_missing);
        // Apagar a conversa ou a mensagem noutro aparelho tira a etiqueta
        // mesmo sem a conversa ou a mensagem no guarda (R7).
        // "Conversa nova" que ficou sem mensagem sai sem levar as etiquetas.
        s.set_locked("1203630000@g.us", true);
        s.set_locked("1203630000@g.us", false);
        assert!(s.drop_if_empty("1203630000@g.us"));
        assert_eq!(s.labels().len(), 2);
        assert!(!s.delete_chat("1203630000@g.us"));
        assert!(!s.delete_message(ANA, "a"));
        assert!(s.labels().is_empty());
        // Sem entrada malformada, arquivo sem etiqueta sai da pasta ao abrir.
        s.flush().unwrap();
        assert!(dir.join(LABELS_DIR).join("orfao").exists());
        drop(Store::open(&dir));
        assert!(!dir.join(LABELS_DIR).join("orfao").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn revoke(target: &str) -> Incoming {
        act(
            ANA,
            "apaga",
            Parsed::Revoke {
                target: target.into(),
            },
        )
    }

    #[test]
    fn transcript_is_kept_searched_and_copied_to_the_label() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(&voice(ANA, "audio", 10), true);
        s.apply(&text(ANA, "texto", 11, "bom dia"), true);
        s.set_label(ANA, "audio", "Fiscal", "", 50).unwrap();
        // Só áudio recebe transcrição; texto vazio não é guardado.
        assert_eq!(s.set_transcript(ANA, "texto", "oi"), (None, false));
        assert_eq!(s.set_transcript(ANA, "audio", "  \n "), (None, false));
        assert_eq!(s.set_transcript(ANA, "nada", "oi"), (None, false));
        let long = format!(
            " O ISS de março\r\nvence dia 10{} ",
            "!".repeat(TRANSCRIPT_MAX)
        );
        let (m, kept) = s.set_transcript(ANA, "audio", &long);
        let heard = m.unwrap().transcript.unwrap();
        assert!(kept && heard.starts_with("O ISS de março  vence dia 10!"));
        assert_eq!(heard.chars().count(), TRANSCRIPT_MAX);
        // A busca na conversa acha pelo que foi falado, com o trecho (R6).
        let found = s.search(ANA, "iss de MARÇO", 10);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "audio");
        assert!(found[0].text.starts_with("O ISS de março"));
        // A cópia da etiqueta acompanha, e tudo volta ao reabrir.
        assert_eq!(
            s.labels()[0].label.msg.transcript.as_deref(),
            Some(heard.as_str())
        );
        s.flush().unwrap();
        let mut again = Store::open(&dir);
        assert_eq!(
            again.find(ANA, "audio").unwrap().transcript.as_deref(),
            Some(heard.as_str())
        );
        assert_eq!(
            again.labels()[0].label.msg.transcript.as_deref(),
            Some(heard.as_str())
        );
        // Pedir de novo troca a anterior (R5).
        let (m, _) = again.set_transcript(ANA, "audio", "outra versão");
        assert_eq!(m.unwrap().transcript.as_deref(), Some("outra versão"));
        assert_eq!(
            again.labels()[0].label.msg.transcript.as_deref(),
            Some("outra versão")
        );
        // Apagada para todos: some da mensagem e da cópia (R10).
        again.apply(&revoke("audio"), true);
        assert!(again.find(ANA, "audio").unwrap().transcript.is_none());
        assert!(again.labels()[0].label.msg.transcript.is_none());
        assert!(again.search(ANA, "outra versão", 10).is_empty());
        assert_eq!(again.set_transcript(ANA, "audio", "de novo"), (None, false));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn transcript_of_audio_only_the_label_still_has() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(&voice(ANA, "audio", 10), true);
        s.apply(&text(ANA, "texto", 11, "folha"), true);
        s.set_label(ANA, "audio", "Folha", "", 50).unwrap();
        s.set_label(ANA, "texto", "Folha", "", 51).unwrap();
        for i in 0..(MSGS_MAX as i64 + 5) {
            s.apply(&text(ANA, &format!("n{i}"), 100 + i, "oi"), true);
        }
        assert!(s.find(ANA, "audio").is_none());
        // Sem a mensagem na conversa, a transcrição fica na cópia (R6); a
        // etiqueta de texto não recebe.
        assert_eq!(
            s.set_transcript(ANA, "audio", "fechamento da folha"),
            (None, true)
        );
        assert_eq!(s.set_transcript(ANA, "texto", "x"), (None, false));
        assert!(s.take_labels_changed());
        let of = |s: &Store| {
            s.labels()
                .into_iter()
                .find(|l| l.label.msg.id == "audio")
                .unwrap()
                .label
        };
        assert_eq!(
            of(&s).msg.transcript.as_deref(),
            Some("fechamento da folha")
        );
        // Renomear a etiqueta não perde a transcrição.
        s.set_label(ANA, "audio", "Folha 2026", "", 999).unwrap();
        assert_eq!(
            of(&s).msg.transcript.as_deref(),
            Some("fechamento da folha")
        );
        s.flush().unwrap();
        let mut again = Store::open(&dir);
        assert_eq!(
            of(&again).msg.transcript.as_deref(),
            Some("fechamento da folha")
        );
        // Apagada para todos depois de sair do histórico: a cópia a perde.
        again.apply(&revoke("audio"), true);
        assert!(of(&again).msg.transcript.is_none());
        assert_eq!(again.set_transcript(ANA, "audio", "de novo"), (None, false));
        let _ = std::fs::remove_dir_all(dir);
    }
}
