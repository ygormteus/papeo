//! Conversas e mensagens guardadas pelo Papeo (spec 52, R11, R12, R14,
//! R16): só na pasta da conta, com teto (500 conversas, 500 mensagens por
//! conversa), gravação atômica e só das conversas que mudaram.
//!
//! `chats.json` guarda a lista (e os nomes e pares LID/número aprendidos);
//! cada conversa tem `msgs/<hash>.json`, carregado sob demanda (poucas na
//! memória ao mesmo tempo).

use crate::content::{Card, Geo, Kind, LinkPreview, Parsed, Poll, Quote, Vote};
use crate::event::{History, Incoming};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

mod stories;
pub use stories::{Contact, Story, StoryAuthor, Viewer, CONTACTS_MAX, STATUS_JID, STATUS_TTL};

pub const CHATS_MAX: usize = 500;
pub const MSGS_MAX: usize = 500;
/// Recibos por pessoa (R52) só em grupos de até tantos outros participantes
/// e nas últimas mensagens minhas: o arquivo da conversa não cresce sem
/// limite.
const TRACK_OTHERS_MAX: u32 = 256;
const TRACK_MSGS: usize = 20;
/// Conversas com as mensagens na memória ao mesmo tempo.
const LOADED_MAX: usize = 12;
const NAMES_MAX: usize = 5000;
const LID_MAX: usize = 10_000;
/// Miniatura guardada (base64 vira ~4/3 disto).
const THUMB_MAX: usize = 32 * 1024;
const INDEX_FILE: &str = "chats.json";
const MSGS_DIR: &str = "msgs";

fn is_false(b: &bool) -> bool {
    !*b
}

/// Situação de uma mensagem minha (R41); só avança.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Sent,
    Delivered,
    Read,
    Played,
}

/// Pessoa citada com "@" (R43): o JID e o nome conhecido.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Mention {
    pub jid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Resultado da busca na conversa (R46).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub id: String,
    pub ts: i64,
    pub from_me: bool,
    pub sender_name: Option<String>,
    pub kind: Kind,
    /// Trecho com o termo.
    pub text: String,
}

/// Fotos, vídeos, documentos e links guardados da conversa (R49), dos
/// mais novos para os mais antigos.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Gallery {
    pub media: Vec<Msg>,
    pub docs: Vec<Msg>,
    pub links: Vec<Found>,
}

/// Teto de cada lista da galeria.
const GALLERY_MAX: usize = 60;

/// Última mensagem, para a lista.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub from_me: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub revoked: bool,
    /// Linha de chamada (spec 53).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<CallLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Chat {
    /// JID da conversa (número no lugar do LID quando conhecido).
    pub id: String,
    /// Nome do contato no celular (histórico) ou assunto do grupo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub group: bool,
    #[serde(default)]
    pub ts: i64,
    #[serde(default)]
    pub unread: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<Preview>,
    /// Silenciada no WhatsApp até este instante (segundos; `i64::MAX` =
    /// para sempre).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted_until: Option<i64>,
    /// Arquivada (R26), sincronizado com o celular.
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
    /// Fixada desde (segundos) (R27).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<i64>,
    /// Trancada (R28).
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Marcada como não lida (R29).
    #[serde(default, skip_serializing_if = "is_false")]
    pub marked_unread: bool,
    /// Lembrar depois (R37): só neste computador.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remind_at: Option<i64>,
    /// Quando o lembrete chegou: a conversa sobe na lista até ser lida (a
    /// hora dela continua a da última mensagem).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surfaced: Option<i64>,
    /// Prazo das mensagens temporárias (segundos), se ligadas (R50).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ephemeral: Option<u32>,
    /// Participantes do grupo, com a própria conta (R52).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u32>,
}

impl Chat {
    pub fn muted(&self, now: i64) -> bool {
        self.muted_until.is_some_and(|t| t > now)
    }

    /// Só a marca de trancada, sem nada vindo do WhatsApp ainda.
    fn is_stub(&self) -> bool {
        self.ts == 0 && self.last.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Reaction {
    /// JID de quem reagiu (vazio = a própria conta).
    #[serde(default)]
    pub sender: String,
    pub emoji: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Msg {
    pub id: String,
    #[serde(default)]
    pub from_me: bool,
    /// JID de quem enviou (grupos).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sender: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender_name: Option<String>,
    #[serde(default)]
    pub ts: i64,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<u32>,
    /// Miniatura JPEG em base64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<Quote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<Reaction>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub edited: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub revoked: bool,
    /// Favoritada (R35).
    #[serde(default, skip_serializing_if = "is_false")]
    pub starred: bool,
    /// Chegou encaminhada (R34).
    #[serde(default, skip_serializing_if = "is_false")]
    pub forwarded: bool,
    /// Situação (minhas mensagens, R41).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
    /// Em grupo, quem já recebeu e quem já leu (minhas mensagens, até
    /// todos; R52). Nunca vão para a tela.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub got: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<Mention>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<LinkPreview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geo: Option<Geo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cards: Vec<Card>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll: Option<Poll>,
    /// Segredo da enquete (base64), para votar e abrir os votos. Nunca vai
    /// para a tela.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    /// Visualização única (R50): só o aviso, sem o conteúdo.
    #[serde(default, skip_serializing_if = "is_false")]
    pub view_once: bool,
    /// A mensagem original codificada (base64), para baixar a mídia. Nunca
    /// vai para a tela (`for_ui`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    /// Só na tela: tem mídia para baixar.
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_media: bool,
    /// Linha de chamada (spec 53, R6): mensagem local, com `kind: other`
    /// (uma versão antiga lê como tipo que o leitor não mostra).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<CallLine>,
}

/// Chamada na conversa (spec 53, R6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallLine {
    #[serde(default, skip_serializing_if = "is_false")]
    pub video: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub group: bool,
    pub outcome: crate::session::CallOutcome,
    /// Duração da conversa (segundos).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secs: Option<u32>,
}

impl Msg {
    /// Cópia para a tela: sem a mensagem codificada.
    pub fn for_ui(&self) -> Msg {
        Msg {
            has_media: self.media.is_some(),
            media: None,
            secret: None,
            got: Vec::new(),
            seen: Vec::new(),
            ..self.clone()
        }
    }

    /// Guarda o recibo de um participante do grupo (R52): se a lista mudou e
    /// a situação que os outros (`others`) já alcançaram.
    fn group_receipt(&mut self, who: &str, status: Status, others: u32) -> (bool, Option<Status>) {
        if self.status >= Some(Status::Read) {
            return (false, None);
        }
        let add = |list: &mut Vec<String>| {
            let new = list.len() < TRACK_OTHERS_MAX as usize && !list.iter().any(|x| x == who);
            if new {
                list.push(who.to_owned());
            }
            new
        };
        let mut added = add(&mut self.got);
        if status >= Status::Read {
            added |= add(&mut self.seen);
        }
        (added, self.group_status(others))
    }

    /// Esquece quem recebeu e quem leu; `true` se havia algo.
    fn forget_receipts(&mut self) -> bool {
        let had = !self.got.is_empty() || !self.seen.is_empty();
        self.got.clear();
        self.seen.clear();
        had
    }

    fn group_status(&mut self, others: u32) -> Option<Status> {
        if others == 0 {
            return None;
        }
        let others = others as usize;
        if self.seen.len() >= others {
            // Lida por todos: não precisa mais da lista.
            self.got.clear();
            self.seen.clear();
            Some(Status::Read)
        } else if self.got.len() >= others {
            Some(Status::Delivered)
        } else {
            None
        }
    }

    /// Texto em que a busca procura (R46).
    fn searchable(&self) -> String {
        let mut s = self.text.to_lowercase();
        for extra in [
            self.file_name.as_deref(),
            self.link.as_ref().and_then(|l| l.title.as_deref()),
        ]
        .into_iter()
        .flatten()
        {
            s.push('\n');
            s.push_str(&extra.to_lowercase());
        }
        if let Some(p) = &self.poll {
            for o in &p.options {
                s.push('\n');
                s.push_str(&o.to_lowercase());
            }
        }
        s
    }

    /// Texto com o nome no lugar do "@número" citado (R43), para a lista e
    /// os avisos.
    pub fn shown_text(&self) -> String {
        if self.mentions.is_empty() {
            return self.text.clone();
        }
        // "@" seguido do número inteiro (5 a 20 dígitos), como na tela
        // (`withMentions`): "@5511" não acerta dentro de "@55119".
        let mut out = String::with_capacity(self.text.len());
        let mut rest = self.text.as_str();
        while let Some(at) = rest.find('@') {
            out.push_str(&rest[..at]);
            out.push('@');
            let after = &rest[at + 1..];
            let digits = after.bytes().take_while(u8::is_ascii_digit).count();
            let user = &after[..digits];
            let mention = (5..=20)
                .contains(&digits)
                .then(|| {
                    self.mentions
                        .iter()
                        .find(|m| m.jid.split('@').next() == Some(user))
                })
                .flatten();
            match mention {
                Some(m) => {
                    let name = m
                        .name
                        .as_deref()
                        .map(str::trim)
                        .filter(|n| !n.is_empty())
                        .map(str::to_owned)
                        .or_else(|| phone_of(&m.jid))
                        .unwrap_or_else(|| user.to_owned());
                    out.push_str(&name);
                    rest = &after[digits..];
                }
                None => rest = after,
            }
        }
        out.push_str(rest);
        out
    }

    fn preview(&self) -> Preview {
        Preview {
            kind: self.kind,
            text: self.shown_text().chars().take(200).collect(),
            from_me: self.from_me,
            sender_name: self.sender_name.clone(),
            file_name: self.file_name.clone(),
            revoked: self.revoked,
            call: self.call,
        }
    }
}

/// Conversa para a tela.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatView {
    pub id: String,
    /// Nome conhecido (do celular, do grupo ou o de exibição da pessoa).
    pub name: Option<String>,
    /// Número com `+`, para conversa individual com número.
    pub phone: Option<String>,
    pub group: bool,
    pub ts: i64,
    pub unread: u32,
    pub muted: bool,
    pub last: Option<Preview>,
    pub archived: bool,
    pub pinned: Option<i64>,
    pub locked: bool,
    pub marked_unread: bool,
    pub remind_at: Option<i64>,
    pub ephemeral: Option<u32>,
}

/// O que mudou com uma mensagem.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// Mensagem nova na conversa.
    New { chat: String, msg: Msg },
    /// Mensagem existente mudou (reação, edição, apagada).
    Updated { chat: String, msg: Msg },
    /// Só a conversa mudou (prazo das temporárias, R50).
    Chat { chat: String },
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Index {
    #[serde(default)]
    chats: Vec<Chat>,
    #[serde(default)]
    lid_pn: HashMap<String, String>,
    #[serde(default)]
    names: HashMap<String, String>,
    /// "Manter conversas arquivadas" do WhatsApp (R26); sem o sinal do
    /// WhatsApp, vale o padrão dele (manter).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    keep_archived: Option<bool>,
    /// Agenda do celular (R61), pelo JID que o WhatsApp sincroniza.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    contacts: HashMap<String, Contact>,
}

pub struct Store {
    dir: PathBuf,
    chats: HashMap<String, Chat>,
    lid_pn: HashMap<String, String>,
    names: HashMap<String, String>,
    keep_archived: Option<bool>,
    msgs: HashMap<String, Vec<Msg>>,
    loaded: VecDeque<String>,
    dirty: HashSet<String>,
    index_dirty: bool,
    /// Conta os tamanhos de grupo esquecidos, e `size_forgot` guarda a
    /// contagem do último esquecimento de cada grupo: a resposta pedida
    /// antes dele não vale mais (R52). Só na memória.
    size_gen: u64,
    size_forgot: HashMap<String, u64>,
    /// Status das últimas 24 h (R60–R62), em `status.json`.
    stories: Vec<Story>,
    stories_dirty: bool,
    contacts: HashMap<String, Contact>,
    /// Cópia inteira da agenda chegando: quando chegou o último contato
    /// dela e quem veio (quem não veio saiu, R61). Só na memória.
    contacts_sync: Option<(i64, HashSet<String>)>,
}

/// Grava num temporário e troca (nunca deixa o arquivo pela metade).
fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

fn file_key(chat: &str) -> String {
    let hash = Sha256::digest(chat.as_bytes());
    hash.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

fn is_pn(jid: &str) -> bool {
    jid.ends_with("@s.whatsapp.net")
}

fn is_lid(jid: &str) -> bool {
    jid.ends_with("@lid")
}

/// `+5511…` de um JID com número.
pub fn phone_of(jid: &str) -> Option<String> {
    let user = jid.strip_suffix("@s.whatsapp.net")?;
    (!user.is_empty() && user.bytes().all(|b| b.is_ascii_digit())).then(|| format!("+{user}"))
}

impl Store {
    /// Abre a pasta (o que estiver ilegível começa vazio: é só um cache do
    /// que o WhatsApp manda de novo).
    pub fn open(dir: &Path) -> Store {
        let index: Index = std::fs::read(dir.join(INDEX_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Store {
            dir: dir.to_owned(),
            chats: index.chats.into_iter().map(|c| (c.id.clone(), c)).collect(),
            lid_pn: index.lid_pn,
            names: index.names,
            keep_archived: index.keep_archived,
            contacts: index.contacts,
            stories: stories::load(dir),
            stories_dirty: false,
            contacts_sync: None,
            msgs: HashMap::new(),
            loaded: VecDeque::new(),
            dirty: HashSet::new(),
            index_dirty: false,
            size_gen: 0,
            size_forgot: HashMap::new(),
        }
    }

    /// Guarda vazio (conta desvinculada: nada é lido do disco).
    pub fn empty(dir: &Path) -> Store {
        Store {
            dir: dir.to_owned(),
            chats: HashMap::new(),
            lid_pn: HashMap::new(),
            names: HashMap::new(),
            keep_archived: None,
            contacts: HashMap::new(),
            stories: Vec::new(),
            stories_dirty: false,
            contacts_sync: None,
            msgs: HashMap::new(),
            loaded: VecDeque::new(),
            dirty: HashSet::new(),
            index_dirty: false,
            size_gen: 0,
            size_forgot: HashMap::new(),
        }
    }

    fn msgs_path(&self, chat: &str) -> PathBuf {
        self.dir
            .join(MSGS_DIR)
            .join(format!("{}.json", file_key(chat)))
    }

    /// Mensagens da conversa na memória (carrega do disco se preciso).
    fn msgs_mut(&mut self, chat: &str) -> &mut Vec<Msg> {
        if !self.msgs.contains_key(chat) {
            let list: Vec<Msg> = std::fs::read(self.msgs_path(chat))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            self.msgs.insert(chat.to_owned(), list);
            self.loaded.push_back(chat.to_owned());
            self.evict();
        } else if let Some(pos) = self.loaded.iter().position(|c| c == chat) {
            // Usada agora: vai para o fim da fila.
            let c = self.loaded.remove(pos).unwrap_or_default();
            self.loaded.push_back(c);
        }
        self.msgs.entry(chat.to_owned()).or_default()
    }

    fn evict(&mut self) {
        while self.loaded.len() > LOADED_MAX {
            let Some(old) = self.loaded.pop_front() else {
                break;
            };
            if self.dirty.remove(&old) {
                let _ = self.write_msgs(&old);
            }
            self.msgs.remove(&old);
        }
    }

    fn write_msgs(&self, chat: &str) -> std::io::Result<()> {
        let Some(list) = self.msgs.get(chat) else {
            return Ok(());
        };
        std::fs::create_dir_all(self.dir.join(MSGS_DIR))?;
        let data = serde_json::to_vec(list).map_err(std::io::Error::other)?;
        write_atomic(&self.msgs_path(chat), &data)
    }

    /// Grava o que mudou.
    pub fn flush(&mut self) -> std::io::Result<()> {
        self.settle_stories();
        std::fs::create_dir_all(&self.dir)?;
        let dirty: Vec<String> = self.dirty.drain().collect();
        for chat in &dirty {
            self.write_msgs(chat)?;
        }
        if self.index_dirty {
            let index = Index {
                chats: self.chats.values().cloned().collect(),
                lid_pn: self.lid_pn.clone(),
                names: self.names.clone(),
                keep_archived: self.keep_archived,
                contacts: self.contacts.clone(),
            };
            let data = serde_json::to_vec(&index).map_err(std::io::Error::other)?;
            write_atomic(&self.dir.join(INDEX_FILE), &data)?;
            self.index_dirty = false;
        }
        if self.stories_dirty {
            let data = serde_json::to_vec(&self.stories).map_err(std::io::Error::other)?;
            write_atomic(&self.dir.join(stories::STATUS_FILE), &data)?;
            self.stories_dirty = false;
        }
        Ok(())
    }

    pub fn is_dirty(&self) -> bool {
        self.index_dirty || self.stories_dirty || !self.dirty.is_empty() || self.stories_due()
    }

    /// Aprende que `lid` e `pn` são a mesma pessoa; junta as conversas.
    pub fn learn(&mut self, lid: &str, pn: &str) {
        if !is_lid(lid) || !is_pn(pn) || self.lid_pn.get(lid).is_some_and(|p| p == pn) {
            return;
        }
        if self.lid_pn.len() >= LID_MAX {
            return;
        }
        self.lid_pn.insert(lid.to_owned(), pn.to_owned());
        self.index_dirty = true;
        self.rekey_stories(lid, pn);
        if self.chats.contains_key(lid) {
            self.merge(lid, pn);
        }
    }

    /// Move a conversa `from` para `to` (juntando com a que já existir).
    fn merge(&mut self, from: &str, to: &str) {
        let Some(old) = self.chats.remove(from) else {
            return;
        };
        let mut moved = std::mem::take(self.msgs_mut(from));
        self.msgs.remove(from);
        self.loaded.retain(|c| c != from);
        self.dirty.remove(from);
        let _ = std::fs::remove_file(self.msgs_path(from));
        let list = self.msgs_mut(to);
        let seen: HashSet<String> = list.iter().map(|m| m.id.clone()).collect();
        moved.retain(|m| !seen.contains(&m.id));
        list.append(&mut moved);
        list.sort_by_key(|m| m.ts);
        let excess = list.len().saturating_sub(MSGS_MAX);
        list.drain(..excess);
        let created = self.chats.get(to).is_none_or(Chat::is_stub);
        let chat = self.chats.entry(to.to_owned()).or_insert_with(|| Chat {
            id: to.to_owned(),
            ..Chat::default()
        });
        chat.unread = chat.unread.saturating_add(old.unread);
        // Trancada continua trancada; o resto vem da antiga só se a outra é
        // nova.
        chat.locked |= old.locked;
        chat.marked_unread |= old.marked_unread;
        chat.pinned = chat.pinned.or(old.pinned);
        chat.remind_at = chat.remind_at.or(old.remind_at);
        if created {
            chat.archived = old.archived;
            chat.muted_until = old.muted_until;
            chat.group = old.group;
        }
        if old.ts > chat.ts {
            chat.ts = old.ts;
            chat.last = old.last;
        }
        if chat.name.is_none() {
            chat.name = old.name;
        }
        self.dirty.insert(to.to_owned());
        self.index_dirty = true;
    }

    /// Endereço único da conversa: o número quando o LID é conhecido.
    pub fn canonical(&mut self, jid: &str, alt: Option<&str>) -> String {
        if is_lid(jid) {
            if let Some(pn) = alt.filter(|a| is_pn(a)) {
                self.learn(jid, pn);
                return pn.to_owned();
            }
            if let Some(pn) = self.lid_pn.get(jid) {
                return pn.clone();
            }
        } else if is_pn(jid) {
            if let Some(lid) = alt.filter(|a| is_lid(a)) {
                self.learn(lid, jid);
            }
        }
        jid.to_owned()
    }

    /// Lê sem aprender nada (conferir o destino de um envio).
    pub fn resolve(&self, jid: &str) -> String {
        self.lid_pn
            .get(jid)
            .cloned()
            .unwrap_or_else(|| jid.to_owned())
    }

    fn remember_name(&mut self, jid: &str, name: &str) {
        let name = name.trim();
        if jid.is_empty() || name.is_empty() || name.chars().count() > 100 {
            return;
        }
        if self.names.get(jid).is_some_and(|n| n == name) {
            return;
        }
        if self.names.len() >= NAMES_MAX && !self.names.contains_key(jid) {
            return;
        }
        self.names.insert(jid.to_owned(), name.to_owned());
        self.index_dirty = true;
    }

    pub fn push_name(&mut self, jid: &str, name: &str) {
        self.remember_name(jid, name);
    }

    /// Nome do grupo (ou do contato) vindo do WhatsApp.
    /// Nome da conversa (assunto do grupo); `true` se mudou.
    pub fn set_chat_name(&mut self, chat: &str, name: &str) -> bool {
        let name: String = name.trim().chars().take(100).collect();
        match self.chats.get_mut(chat) {
            Some(c) if !name.is_empty() && c.name.as_deref() != Some(name.as_str()) => {
                c.name = Some(name);
                self.index_dirty = true;
                true
            }
            _ => false,
        }
    }

    /// Silêncio da conversa; `true` se mudou.
    pub fn set_muted(&mut self, chat: &str, until: Option<i64>) -> bool {
        match self.chats.get_mut(chat) {
            Some(c) if c.muted_until != until => {
                c.muted_until = until;
                self.index_dirty = true;
                true
            }
            _ => false,
        }
    }

    /// A conversa ainda não tem nome.
    pub fn is_unnamed(&self, chat: &str) -> bool {
        self.chats.get(chat).is_some_and(|c| c.name.is_none())
    }

    fn msg_of(&self, inc: &Incoming, body: &crate::content::Body) -> Msg {
        let poll = body.poll.clone().map(|mut p| {
            p.votes = votes_from_hashes(&p.options, &inc.votes);
            p.creator = if inc.from_me {
                String::new()
            } else {
                inc.sender.clone()
            };
            p
        });
        Msg {
            id: inc.id.clone(),
            from_me: inc.from_me,
            sender: if inc.is_group && !inc.from_me {
                inc.sender.clone()
            } else {
                String::new()
            },
            sender_name: (inc.is_group && !inc.from_me && !inc.push_name.trim().is_empty())
                .then(|| inc.push_name.trim().chars().take(100).collect()),
            ts: inc.ts,
            kind: body.kind,
            text: body.text.clone(),
            file_name: body.file_name.clone(),
            mime: body.mime.clone(),
            size: body.size,
            seconds: body.seconds,
            thumb: body
                .thumb
                .as_ref()
                .filter(|t| t.len() <= THUMB_MAX)
                .map(|t| base64::engine::general_purpose::STANDARD.encode(t)),
            width: body.width,
            height: body.height,
            forwarded: body.forwarded,
            quote: body.quote.clone(),
            status: inc.from_me.then_some(Status::Sent),
            mentions: body
                .mentions
                .iter()
                .map(|jid| Mention {
                    jid: jid.clone(),
                    name: self.name_of(jid),
                })
                .collect(),
            link: body.link.clone(),
            geo: body.geo.clone(),
            cards: body.cards.clone(),
            poll,
            secret: body
                .secret
                .as_ref()
                .map(|s| base64::engine::general_purpose::STANDARD.encode(s)),
            view_once: body.view_once,
            media: inc
                .media
                .as_ref()
                .map(|m| base64::engine::general_purpose::STANDARD.encode(m)),
            ..Msg::default()
        }
    }

    /// Mensagem para a tela só a partir do conteúdo, sem conversa (publicação
    /// de canal, R63): nada guardado, nada de quem enviou.
    pub fn plain_msg(id: &str, ts: i64, body: &crate::content::Body) -> Msg {
        Msg {
            id: id.to_owned(),
            ts,
            kind: body.kind,
            text: body.text.clone(),
            file_name: body.file_name.clone(),
            mime: body.mime.clone(),
            size: body.size,
            seconds: body.seconds,
            thumb: body
                .thumb
                .as_ref()
                .filter(|t| t.len() <= THUMB_MAX)
                .map(|t| base64::engine::general_purpose::STANDARD.encode(t)),
            width: body.width,
            height: body.height,
            forwarded: body.forwarded,
            link: body.link.clone(),
            geo: body.geo.clone(),
            cards: body.cards.clone(),
            poll: body.poll.clone(),
            has_media: matches!(
                body.kind,
                Kind::Image
                    | Kind::Video
                    | Kind::Audio
                    | Kind::Voice
                    | Kind::Document
                    | Kind::Sticker
            ),
            ..Msg::default()
        }
    }

    /// Cria a conversa (com a hora da mensagem que a trouxe) se faltar.
    fn ensure_chat(&mut self, chat: &str, group: bool, ts: i64) {
        if !self.chats.contains_key(chat) {
            self.chats.insert(
                chat.to_owned(),
                Chat {
                    id: chat.to_owned(),
                    group,
                    ts,
                    ..Chat::default()
                },
            );
            self.index_dirty = true;
            self.trim_chats(chat);
        }
    }

    /// Mais de `CHATS_MAX`: sai a de atividade mais antiga (nunca `keep`, a
    /// que acabou de chegar).
    fn trim_chats(&mut self, keep: &str) {
        while self.chats.len() > CHATS_MAX {
            let Some(oldest) = self
                .chats
                .values()
                // Fixada e trancada não saem (a trancada perderia a tranca).
                .filter(|c| c.id != keep && c.pinned.is_none() && !c.locked)
                .min_by_key(|c| c.ts)
                .map(|c| c.id.clone())
            else {
                break;
            };
            self.chats.remove(&oldest);
            self.msgs.remove(&oldest);
            self.loaded.retain(|c| c != &oldest);
            self.dirty.remove(&oldest);
            let _ = std::fs::remove_file(self.msgs_path(&oldest));
        }
    }

    /// Aplica uma mensagem. `count_unread`: mensagem de outra pessoa que a
    /// pessoa ainda não viu (conversa fechada ou janela sem foco).
    pub fn apply(&mut self, inc: &Incoming, count_unread: bool) -> Option<Change> {
        let chat = self.canonical(&inc.chat, inc.chat_alt.as_deref());
        if !inc.push_name.trim().is_empty() && !inc.from_me {
            let who = if inc.is_group {
                inc.sender.clone()
            } else {
                chat.clone()
            };
            self.remember_name(&who, &inc.push_name);
        }
        match &inc.parsed {
            Parsed::Body(body) => {
                self.ensure_chat(&chat, inc.is_group, inc.ts);
                let msg = self.msg_of(inc, body);
                let list = self.msgs_mut(&chat);
                if list.iter().any(|m| m.id == msg.id) {
                    return None;
                }
                // Quase sempre no fim; fora de ordem, no lugar certo.
                let pos = list.partition_point(|m| m.ts <= msg.ts);
                list.insert(pos, msg.clone());
                let excess = list.len().saturating_sub(MSGS_MAX);
                list.drain(..excess);
                self.dirty.insert(chat.clone());
                let c = self.chats.get_mut(&chat)?;
                if msg.ts >= c.ts {
                    c.ts = msg.ts;
                    c.last = Some(msg.preview());
                }
                if inc.from_me {
                    // Respondida em outro aparelho: lida.
                    c.unread = 0;
                    c.marked_unread = false;
                } else if count_unread {
                    c.unread = c.unread.saturating_add(1);
                }
                // Mensagem nova tira do arquivo, salvo "manter arquivadas".
                if c.archived && !self.keep_archived.unwrap_or(true) && msg.ts >= c.ts {
                    c.archived = false;
                }
                // O prazo das temporárias vem em cada mensagem (R50).
                if let Some(secs) = body.expiration.filter(|_| msg.ts >= c.ts) {
                    c.ephemeral = (secs > 0).then_some(secs);
                }
                self.index_dirty = true;
                Some(Change::New { chat, msg })
            }
            Parsed::Reaction { target, emoji } => {
                let sender = if inc.from_me {
                    String::new()
                } else if inc.is_group {
                    inc.sender.clone()
                } else {
                    chat.clone()
                };
                // Em grupo, a mesma pessoa pode vir pelo LID ou pelo número.
                let alt = inc
                    .sender_alt
                    .as_deref()
                    .filter(|_| inc.is_group && !inc.from_me);
                self.update(&chat, target, |m| {
                    m.reactions
                        .retain(|r| r.sender != sender && Some(r.sender.as_str()) != alt);
                    if !emoji.is_empty() {
                        m.reactions.push(Reaction {
                            sender: sender.clone(),
                            emoji: emoji.chars().take(16).collect(),
                        });
                    }
                    true
                })
            }
            // Só o autor apaga ou edita (a biblioteca não confere): um
            // contato não reescreve nem some com a mensagem de outra pessoa.
            // Apagada por administrador de grupo fica à vista no Papeo.
            Parsed::Revoke { target } => self.update(&chat, target, |m| {
                if !same_author(m, inc) {
                    return false;
                }
                m.revoked = true;
                m.text.clear();
                m.thumb = None;
                m.media = None;
                m.quote = None;
                m.file_name = None;
                true
            }),
            Parsed::Edit { target, text } => self.update(&chat, target, |m| {
                if m.revoked || !same_author(m, inc) {
                    return false;
                }
                m.text = text.clone();
                m.edited = true;
                true
            }),
            Parsed::Ephemeral { seconds } => {
                self.ensure_chat(&chat, inc.is_group, inc.ts);
                let c = self.chats.get_mut(&chat)?;
                let next = (*seconds > 0).then_some(*seconds);
                if c.ephemeral == next {
                    return None;
                }
                c.ephemeral = next;
                self.index_dirty = true;
                Some(Change::Chat { chat })
            }
            // O voto precisa da sessão para abrir: o app cuida (`set_vote`).
            Parsed::PollVote { .. } | Parsed::Skip => None,
        }
    }

    /// Recibo de mensagens minhas (R41): a situação só avança. Devolve as
    /// mensagens que mudaram.
    pub fn set_status(
        &mut self,
        chat: &str,
        from: Option<&str>,
        ids: &[String],
        status: Status,
    ) -> Vec<Msg> {
        let Some(c) = self.chats.get(chat) else {
            return Vec::new();
        };
        // Grupo: só quando todos os outros chegam lá (R52); sem o tamanho,
        // fica "enviada". Grupo grande demais não guarda quem leu.
        let group = c.group.then(|| c.size.unwrap_or(0).saturating_sub(1));
        let tracked = group.is_some_and(|o| o <= TRACK_OTHERS_MAX);
        // A mesma pessoa pelo LID ou pelo número conta uma vez.
        let who = from.map(|w| self.resolve(w));
        let mut changed = Vec::new();
        let mut touched = false;
        let mut mine = 0;
        for m in self.msgs_mut(chat).iter_mut().rev().take(MSGS_MAX) {
            if !m.from_me {
                continue;
            }
            mine += 1;
            let recent = tracked && mine <= TRACK_MSGS;
            if !recent {
                touched |= m.forget_receipts();
            }
            if !ids.contains(&m.id) {
                continue;
            }
            let next = match (group, who.as_deref()) {
                (Some(others), Some(who)) if recent => {
                    let (added, next) = m.group_receipt(who, status, others);
                    touched |= added;
                    next
                }
                (Some(_), _) => None,
                (None, _) => Some(status),
            };
            if let Some(next) = next.filter(|n| m.status.is_none_or(|s| s < *n)) {
                m.status = Some(next);
                changed.push(m.clone());
            }
        }
        if touched || !changed.is_empty() {
            self.dirty.insert(chat.to_owned());
        }
        changed
    }

    /// Versão dos tamanhos de grupo (R52): quem pede o tamanho anota antes
    /// e entrega com `set_group_size`.
    pub fn size_gen(&self) -> u64 {
        self.size_gen
    }

    /// Tamanho do grupo (R52), pedido quando a versão era `since`; devolve
    /// as minhas mensagens cuja situação mudou com ele, ou `None` se o
    /// tamanho deste grupo foi esquecido no meio do caminho (a resposta é
    /// velha).
    pub fn set_group_size(&mut self, chat: &str, size: u32, since: u64) -> Option<Vec<Msg>> {
        if self.size_forgot.get(chat).is_some_and(|f| *f > since) {
            return None;
        }
        match self.chats.get_mut(chat) {
            Some(c) if c.group && size > 0 && c.size != Some(size) => {
                c.size = Some(size);
                self.index_dirty = true;
            }
            _ => return Some(Vec::new()),
        }
        let others = size.saturating_sub(1);
        let mut changed = Vec::new();
        let mut touched = false;
        for m in self.msgs_mut(chat).iter_mut().rev().take(MSGS_MAX) {
            if !m.from_me || (m.got.is_empty() && m.seen.is_empty()) {
                continue;
            }
            if others > TRACK_OTHERS_MAX {
                touched |= m.forget_receipts();
                continue;
            }
            if let Some(next) = m
                .group_status(others)
                .filter(|n| m.status.is_none_or(|s| s < *n))
            {
                m.status = Some(next);
                changed.push(m.clone());
            }
        }
        if touched || !changed.is_empty() {
            self.dirty.insert(chat.to_owned());
        }
        Some(changed)
    }

    /// O grupo precisa do tamanho (R52).
    pub fn needs_size(&self, chat: &str) -> bool {
        self.chats
            .get(chat)
            .is_some_and(|c| c.group && c.size.is_none())
    }

    /// Esquece o tamanho (entrou ou saiu gente): a próxima consulta traz o
    /// novo, e a que estava a caminho não vale mais.
    pub fn forget_size(&mut self, chat: &str) {
        if !self.chats.get(chat).is_some_and(|c| c.group) {
            return;
        }
        self.size_gen += 1;
        self.size_forgot.insert(chat.to_owned(), self.size_gen);
        if let Some(c) = self.chats.get_mut(chat).filter(|c| c.size.is_some()) {
            c.size = None;
            self.index_dirty = true;
        }
    }

    /// Prazo das temporárias mudou (R55, R59); `true` se mudou.
    pub fn set_ephemeral(&mut self, chat: &str, seconds: u32) -> bool {
        let next = (seconds > 0).then_some(seconds);
        match self.chats.get_mut(chat) {
            Some(c) if c.ephemeral != next => {
                c.ephemeral = next;
                self.index_dirty = true;
                true
            }
            _ => false,
        }
    }

    /// Voto aberto numa enquete guardada (R44): troca o voto anterior da
    /// mesma pessoa (`voter` vazio = a própria conta; `alt` = o outro
    /// endereço dela).
    pub fn set_vote(
        &mut self,
        chat: &str,
        target: &str,
        voter: &str,
        alt: Option<&str>,
        options: Vec<String>,
    ) -> Option<Change> {
        self.update(chat, target, |m| {
            let Some(p) = m.poll.as_mut() else {
                return false;
            };
            let options: Vec<String> = options
                .into_iter()
                .filter(|o| p.options.contains(o))
                .collect();
            p.votes
                .retain(|v| v.voter != voter && Some(v.voter.as_str()) != alt);
            if !options.is_empty() && p.votes.len() < 2048 {
                p.votes.push(Vote {
                    voter: voter.to_owned(),
                    options,
                });
            }
            true
        })
    }

    /// Busca nas mensagens guardadas da conversa (R46), das mais novas para
    /// as mais antigas.
    pub fn search(&mut self, chat: &str, query: &str, limit: usize) -> Vec<Found> {
        let query = query.trim().to_lowercase();
        if query.is_empty() || !self.chats.contains_key(chat) {
            return Vec::new();
        }
        self.msgs_mut(chat)
            .iter()
            .rev()
            .filter(|m| !m.revoked && m.searchable().contains(&query))
            .take(limit)
            .map(|m| Found {
                id: m.id.clone(),
                ts: m.ts,
                from_me: m.from_me,
                sender_name: m.sender_name.clone(),
                kind: m.kind,
                text: snippet(&m.text, &query),
            })
            .collect()
    }

    /// Fotos, vídeos, documentos e links guardados da conversa (R49).
    pub fn gallery(&mut self, chat: &str) -> Gallery {
        let mut g = Gallery::default();
        if !self.chats.contains_key(chat) {
            return g;
        }
        for m in self.msgs_mut(chat).iter().rev().filter(|m| !m.revoked) {
            match m.kind {
                Kind::Image | Kind::Video if g.media.len() < GALLERY_MAX => {
                    g.media.push(m.for_ui())
                }
                Kind::Document if g.docs.len() < GALLERY_MAX => g.docs.push(m.for_ui()),
                _ => {}
            }
            if g.links.len() < GALLERY_MAX {
                for url in urls_in(&m.text) {
                    g.links.push(Found {
                        id: m.id.clone(),
                        ts: m.ts,
                        from_me: m.from_me,
                        sender_name: m.sender_name.clone(),
                        kind: m.kind,
                        text: url,
                    });
                }
            }
        }
        g.links.truncate(GALLERY_MAX);
        g
    }

    /// Prazo das mensagens temporárias da conversa (R50).
    pub fn ephemeral(&self, chat: &str) -> Option<u32> {
        self.chats.get(chat).and_then(|c| c.ephemeral)
    }

    /// Nomes das pessoas citadas que faltavam (aprendidos depois).
    fn named(&self, mut m: Msg) -> Msg {
        for mention in m.mentions.iter_mut().filter(|x| x.name.is_none()) {
            mention.name = self.name_of(&mention.jid);
        }
        m
    }

    /// Altera uma mensagem guardada; `f` devolve `false` quando recusa.
    fn update(
        &mut self,
        chat: &str,
        target: &str,
        f: impl FnOnce(&mut Msg) -> bool,
    ) -> Option<Change> {
        if !self.chats.contains_key(chat) {
            return None;
        }
        let list = self.msgs_mut(chat);
        let msg = list.iter_mut().find(|m| m.id == target)?;
        if !f(msg) {
            return None;
        }
        let msg = msg.clone();
        let is_last = list.last().is_some_and(|m| m.id == msg.id);
        self.dirty.insert(chat.to_owned());
        if is_last {
            if let Some(c) = self.chats.get_mut(chat) {
                c.last = Some(msg.preview());
                self.index_dirty = true;
            }
        }
        Some(Change::Updated {
            chat: chat.to_owned(),
            msg,
        })
    }

    /// A própria reação a uma mensagem (`emoji` vazio tira); devolve a
    /// mensagem como ficou.
    pub fn set_my_reaction(&mut self, chat: &str, target: &str, emoji: &str) -> Option<Msg> {
        match self.update(chat, target, |m| {
            m.reactions.retain(|r| !r.sender.is_empty());
            if !emoji.is_empty() {
                m.reactions.push(Reaction {
                    sender: String::new(),
                    emoji: emoji.chars().take(16).collect(),
                });
            }
            true
        })? {
            Change::Updated { msg, .. } | Change::New { msg, .. } => Some(msg),
            Change::Chat { .. } => None,
        }
    }

    /// Mensagem enviada daqui (o WhatsApp não devolve as nossas).
    pub fn push_sent(&mut self, chat: &str, mut msg: Msg) -> Option<Change> {
        msg.status.get_or_insert(Status::Sent);
        let group = chat.ends_with("@g.us");
        self.ensure_chat(chat, group, msg.ts);
        let list = self.msgs_mut(chat);
        if list.iter().any(|m| m.id == msg.id) {
            return None;
        }
        list.push(msg.clone());
        let excess = list.len().saturating_sub(MSGS_MAX);
        list.drain(..excess);
        self.dirty.insert(chat.to_owned());
        let c = self.chats.get_mut(chat)?;
        c.ts = c.ts.max(msg.ts);
        c.last = Some(msg.preview());
        c.unread = 0;
        c.marked_unread = false;
        c.surfaced = None;
        self.index_dirty = true;
        Some(Change::New {
            chat: chat.to_owned(),
            msg,
        })
    }

    /// Linha de chamada na conversa (spec 53, R6), uma por chamada; a
    /// perdida conta como não lida quando `count_unread` (conversa fora da
    /// vista).
    pub fn add_call(
        &mut self,
        chat: &str,
        id: &str,
        from_me: bool,
        ts: i64,
        line: CallLine,
        count_unread: bool,
    ) -> Option<Change> {
        let msg = Msg {
            id: format!("call:{id}"),
            from_me,
            ts,
            kind: Kind::Other,
            call: Some(line),
            ..Msg::default()
        };
        let group = chat.ends_with("@g.us");
        self.ensure_chat(chat, group, ts);
        let list = self.msgs_mut(chat);
        if list.iter().any(|m| m.id == msg.id) {
            return None;
        }
        let at = list.partition_point(|m| m.ts <= ts);
        // Mais velha que tudo na conversa cheia: sairia no mesmo instante.
        if at == 0 && list.len() >= MSGS_MAX {
            return None;
        }
        list.insert(at, msg.clone());
        let excess = list.len().saturating_sub(MSGS_MAX);
        list.drain(..excess);
        self.dirty.insert(chat.to_owned());
        let c = self.chats.get_mut(chat)?;
        if ts >= c.ts {
            c.ts = ts;
            c.last = Some(msg.preview());
        }
        if count_unread && !from_me && line.outcome == crate::session::CallOutcome::Missed {
            c.unread += 1;
        }
        self.index_dirty = true;
        Some(Change::New {
            chat: chat.to_owned(),
            msg,
        })
    }

    /// Lote do histórico (ao vincular): conversas, nomes e mensagens, sem
    /// avisar nem contar como novas (o número de não lidas vem do celular).
    pub fn apply_history(&mut self, h: &History) {
        for (lid, pn) in &h.lid_pn {
            self.learn(lid, pn);
        }
        for (jid, name) in &h.push_names {
            self.remember_name(jid, name);
        }
        for hc in &h.chats {
            let alt = if is_lid(&hc.id) {
                hc.pn.as_deref()
            } else {
                hc.lid.as_deref()
            };
            let chat = self.canonical(&hc.id, alt);
            // A conversa mínima (trancada antes de chegar qualquer coisa)
            // conta como nova: o celular dá o resto.
            let is_new = self.chats.get(&chat).is_none_or(Chat::is_stub);
            self.ensure_chat(&chat, chat.ends_with("@g.us"), hc.ts);
            if let Some(c) = self.chats.get_mut(&chat) {
                if is_new {
                    c.unread = hc.unread;
                }
                if c.name.is_none() {
                    c.name = hc.name.clone();
                }
                if is_new || hc.muted_until.is_some() {
                    c.muted_until = hc.muted_until;
                }
                c.ts = c.ts.max(hc.ts);
            }
            for m in &hc.messages {
                let mut m = m.clone();
                m.chat = chat.clone();
                m.chat_alt = None;
                self.apply(&m, false);
            }
            if let Some(c) = self.chats.get_mut(&chat) {
                // `apply` de mensagens próprias zera as não lidas: vale a do
                // celular.
                if is_new {
                    c.unread = hc.unread;
                }
                // O que o celular diz no histórico vale para conversa nova
                // (ou quando ligado); depois, mandam os eventos de cada ação.
                // Depois das mensagens: elas não tiram do arquivo aqui.
                if is_new {
                    c.archived = hc.archived;
                    c.pinned = hc.pinned;
                    c.marked_unread = hc.marked_unread;
                }
                if is_new || hc.ephemeral.is_some() {
                    c.ephemeral = hc.ephemeral;
                }
                if hc.locked {
                    c.locked = true;
                }
            }
        }
        self.index_dirty = true;
    }

    fn display_name(&self, c: &Chat) -> Option<String> {
        c.name.clone().or_else(|| self.names.get(&c.id).cloned())
    }

    /// Nome de quem enviou (para avisos): o salvo, o de exibição ou nada.
    pub fn name_of(&self, jid: &str) -> Option<String> {
        self.chats
            .get(jid)
            .and_then(|c| c.name.clone())
            .or_else(|| self.names.get(jid).cloned())
            .or_else(|| {
                self.lid_pn
                    .get(jid)
                    .and_then(|pn| self.names.get(pn).cloned())
            })
    }

    pub fn chat(&self, chat: &str) -> Option<ChatView> {
        let c = self.chats.get(chat)?;
        Some(self.view(c, 0))
    }

    fn view(&self, c: &Chat, now: i64) -> ChatView {
        ChatView {
            id: c.id.clone(),
            name: self.display_name(c),
            phone: phone_of(&c.id),
            group: c.group,
            ts: c.ts,
            unread: c.unread,
            muted: c.muted(now),
            last: c.last.clone(),
            archived: c.archived,
            pinned: c.pinned,
            locked: c.locked,
            marked_unread: c.marked_unread,
            remind_at: c.remind_at,
            ephemeral: c.ephemeral,
        }
    }

    /// Conversas, mais recentes primeiro.
    pub fn chats(&self, now: i64) -> Vec<ChatView> {
        let mut list: Vec<ChatView> = self.chats.values().map(|c| self.view(c, now)).collect();
        // O lembrete que chegou (R37) põe a conversa no topo até ser lida.
        let rank = |v: &ChatView| {
            self.chats
                .get(&v.id)
                .and_then(|c| c.surfaced)
                .map_or(v.ts, |s| s.max(v.ts))
        };
        list.sort_by(|a, b| rank(b).cmp(&rank(a)).then_with(|| a.id.cmp(&b.id)));
        list
    }

    pub fn has_chat(&self, chat: &str) -> bool {
        self.chats.contains_key(chat)
    }

    /// Até `limit` mensagens antes de `before` (id), da mais antiga para a
    /// mais nova; sem `before`, as últimas.
    pub fn messages(&mut self, chat: &str, before: Option<&str>, limit: usize) -> Vec<Msg> {
        if !self.chats.contains_key(chat) {
            return Vec::new();
        }
        let list = self.msgs_mut(chat);
        let end = match before {
            Some(id) => match list.iter().position(|m| m.id == id) {
                Some(pos) => pos,
                None => return Vec::new(),
            },
            None => list.len(),
        };
        let start = end.saturating_sub(limit);
        let page: Vec<Msg> = list[start..end].iter().map(Msg::for_ui).collect();
        page.into_iter().map(|m| self.named(m)).collect()
    }

    /// Uma mensagem (com a mídia codificada), para baixar.
    /// Troca a mensagem codificada da mídia (o celular enviou de novo, com
    /// caminho novo no servidor).
    pub fn set_media(&mut self, chat: &str, id: &str, raw: &[u8]) {
        if !self.chats.contains_key(chat) {
            return;
        }
        let encoded = base64::engine::general_purpose::STANDARD.encode(raw);
        if let Some(m) = self.msgs_mut(chat).iter_mut().find(|m| m.id == id) {
            if m.media.is_some() {
                m.media = Some(encoded);
                self.dirty.insert(chat.to_owned());
            }
        }
    }

    /// Uma mensagem de verdade (as linhas de chamada não existem no
    /// WhatsApp: nada de citar, reagir, encaminhar nem marcar como lida).
    pub fn find(&mut self, chat: &str, id: &str) -> Option<Msg> {
        if !self.chats.contains_key(chat) {
            return None;
        }
        self.msgs_mut(chat)
            .iter()
            .find(|m| m.id == id && m.call.is_none())
            .cloned()
    }

    /// A linha de uma chamada (spec 53).
    pub fn find_call(&mut self, chat: &str, call: &str) -> Option<Msg> {
        if !self.chats.contains_key(chat) {
            return None;
        }
        let id = format!("call:{call}");
        self.msgs_mut(chat)
            .iter()
            .find(|m| m.id == id && m.call.is_some())
            .cloned()
    }

    /// Zera as não lidas; devolve as mensagens de outras pessoas a marcar
    /// como lidas no WhatsApp (id e, em grupo, quem enviou), no máximo 50.
    pub fn mark_read(&mut self, chat: &str) -> Vec<(String, String)> {
        let Some(c) = self.chats.get_mut(chat).filter(|c| c.unread > 0) else {
            // Nada por ler: nenhum "lido" a mandar.
            return Vec::new();
        };
        let n = (c.unread as usize).min(50);
        c.unread = 0;
        c.surfaced = None;
        self.index_dirty = true;
        let list = self.msgs_mut(chat);
        list.iter()
            .rev()
            .filter(|m| m.call.is_none())
            .take_while(|m| !m.from_me)
            .take(n)
            .map(|m| (m.id.clone(), m.sender.clone()))
            .collect()
    }

    /// Lida em outro aparelho: só zera aqui (o WhatsApp já sabe).
    pub fn mark_read_local(&mut self, chat: &str) {
        if let Some(c) = self.chats.get_mut(chat) {
            if c.unread > 0 || c.marked_unread {
                c.unread = 0;
                c.marked_unread = false;
                c.surfaced = None;
                self.index_dirty = true;
            }
        }
    }

    /// Abriu a conversa marcada como não lida: tira a marca (`true` se
    /// tinha, para avisar os outros aparelhos).
    pub fn take_marked_unread(&mut self, chat: &str) -> bool {
        match self.chats.get_mut(chat) {
            Some(c) if c.marked_unread => {
                c.marked_unread = false;
                c.surfaced = None;
                self.index_dirty = true;
                true
            }
            _ => false,
        }
    }

    pub fn is_muted(&self, chat: &str, now: i64) -> bool {
        self.chats.get(chat).is_some_and(|c| c.muted(now))
    }

    /// Soma das não lidas (conversas silenciadas no WhatsApp não contam).
    pub fn unread_total(&self, now: i64) -> u32 {
        self.chats
            .values()
            .filter(|c| !c.muted(now))
            // Marcada como não lida conta uma (como no WhatsApp).
            .fold(0u32, |n, c| {
                n.saturating_add(c.unread.max(u32::from(c.marked_unread)))
            })
    }

    // ---- Organizar (R26–R31, R37)

    fn chat_mut(&mut self, chat: &str) -> Option<&mut Chat> {
        let c = self.chats.get_mut(chat)?;
        self.index_dirty = true;
        Some(c)
    }

    /// Arquiva ou desarquiva; `true` se mudou.
    pub fn set_archived(&mut self, chat: &str, archived: bool) -> bool {
        let Some(c) = self.chat_mut(chat) else {
            return false;
        };
        let changed = c.archived != archived;
        c.archived = archived;
        if archived {
            // Arquivar desafixa, como no WhatsApp.
            c.pinned = None;
        }
        changed
    }

    pub fn set_pinned(&mut self, chat: &str, at: Option<i64>) -> bool {
        let Some(c) = self.chat_mut(chat) else {
            return false;
        };
        let changed = c.pinned.is_some() != at.is_some();
        c.pinned = at;
        changed
    }

    /// Quantas fixadas (o WhatsApp deixa 3).
    pub fn pinned_count(&self) -> usize {
        self.chats.values().filter(|c| c.pinned.is_some()).count()
    }

    pub fn set_locked(&mut self, chat: &str, locked: bool) -> bool {
        // Ainda não guardada (fora do histórico): nasce trancada, para a
        // primeira mensagem não aparecer aberta.
        if locked && !self.chats.contains_key(chat) {
            self.chats.insert(
                chat.to_owned(),
                Chat {
                    id: chat.to_owned(),
                    group: chat.ends_with("@g.us"),
                    locked: true,
                    ..Chat::default()
                },
            );
            self.index_dirty = true;
            return true;
        }
        let Some(c) = self.chat_mut(chat) else {
            return false;
        };
        let changed = c.locked != locked;
        c.locked = locked;
        changed
    }

    pub fn is_locked(&self, chat: &str) -> bool {
        self.chats.get(chat).is_some_and(|c| c.locked)
    }

    /// Marcada como não lida (`true`) ou lida (zera as não lidas).
    pub fn set_marked_unread(&mut self, chat: &str, unread: bool) -> bool {
        let Some(c) = self.chat_mut(chat) else {
            return false;
        };
        let before = (c.marked_unread, c.unread);
        c.marked_unread = unread;
        if !unread {
            c.unread = 0;
            c.surfaced = None;
        }
        before != (c.marked_unread, c.unread)
    }

    pub fn set_keep_archived(&mut self, keep: bool) {
        if self.keep_archived != Some(keep) {
            self.keep_archived = Some(keep);
            self.index_dirty = true;
        }
    }

    /// Lembrar depois (R37); `None` cancela.
    pub fn set_remind(&mut self, chat: &str, at: Option<i64>) -> bool {
        let Some(c) = self.chat_mut(chat) else {
            return false;
        };
        let changed = c.remind_at != at;
        c.remind_at = at;
        changed
    }

    /// Conversas cujo "lembrar depois" chegou: voltam como não lidas.
    pub fn due_reminders(&mut self, now: i64) -> Vec<String> {
        let due: Vec<String> = self
            .chats
            .values()
            .filter(|c| c.remind_at.is_some_and(|t| t <= now))
            .map(|c| c.id.clone())
            .collect();
        for id in &due {
            if let Some(c) = self.chats.get_mut(id) {
                c.remind_at = None;
                c.marked_unread = true;
                c.archived = false;
                c.surfaced = Some(now);
            }
            self.index_dirty = true;
        }
        due
    }

    /// Apaga a conversa e as mensagens dela (R31).
    pub fn delete_chat(&mut self, chat: &str) -> bool {
        if self.chats.remove(chat).is_none() {
            return false;
        }
        self.msgs.remove(chat);
        self.loaded.retain(|c| c != chat);
        self.dirty.remove(chat);
        let _ = std::fs::remove_file(self.msgs_path(chat));
        self.index_dirty = true;
        true
    }

    /// Tira as mensagens e mantém a conversa (R31); as favoritas ficam.
    pub fn clear_chat(&mut self, chat: &str) -> bool {
        if !self.chats.contains_key(chat) {
            return false;
        }
        self.msgs_mut(chat).retain(|m| m.starred);
        let last = self.msgs_mut(chat).last().map(Msg::preview);
        if let Some(c) = self.chats.get_mut(chat) {
            c.last = last;
            c.unread = 0;
            c.marked_unread = false;
            c.surfaced = None;
        }
        self.dirty.insert(chat.to_owned());
        self.index_dirty = true;
        true
    }

    /// Apaga uma mensagem só aqui (R33).
    pub fn delete_message(&mut self, chat: &str, id: &str) -> bool {
        if !self.chats.contains_key(chat) {
            return false;
        }
        let list = self.msgs_mut(chat);
        let before = list.len();
        list.retain(|m| m.id != id);
        if list.len() == before {
            return false;
        }
        let last = list.last().map(Msg::preview);
        if let Some(c) = self.chats.get_mut(chat) {
            c.last = last;
        }
        self.dirty.insert(chat.to_owned());
        self.index_dirty = true;
        true
    }

    /// Favorita ou não (R35); devolve a mensagem como ficou.
    pub fn set_starred(&mut self, chat: &str, id: &str, starred: bool) -> Option<Msg> {
        match self.update(chat, id, |m| {
            m.starred = starred;
            true
        })? {
            Change::Updated { msg, .. } | Change::New { msg, .. } => Some(msg),
            Change::Chat { .. } => None,
        }
    }

    /// Texto novo de uma mensagem própria (R32).
    pub fn edit_own(&mut self, chat: &str, id: &str, text: &str) -> Option<Msg> {
        match self.update(chat, id, |m| {
            if !m.from_me || m.revoked {
                return false;
            }
            m.text = text.to_owned();
            m.edited = true;
            true
        })? {
            Change::Updated { msg, .. } | Change::New { msg, .. } => Some(msg),
            Change::Chat { .. } => None,
        }
    }

    /// Apagada para todos por mim (R33).
    pub fn revoke_own(&mut self, chat: &str, id: &str) -> Option<Msg> {
        match self.update(chat, id, |m| {
            if !m.from_me {
                return false;
            }
            m.revoked = true;
            m.text.clear();
            m.thumb = None;
            m.media = None;
            m.quote = None;
            m.file_name = None;
            true
        })? {
            Change::Updated { msg, .. } | Change::New { msg, .. } => Some(msg),
            Change::Chat { .. } => None,
        }
    }

    /// A última mensagem da conversa (para o intervalo das ações).
    pub fn last_msg(&mut self, chat: &str) -> Option<Msg> {
        if !self.chats.contains_key(chat) {
            return None;
        }
        self.msgs_mut(chat).last().cloned()
    }

    /// Cria a conversa individual nova (R38), se faltar; `true` se criou.
    pub fn open_chat(&mut self, chat: &str, now: i64) -> bool {
        let created = !self.chats.contains_key(chat);
        self.ensure_chat(chat, chat.ends_with("@g.us"), now);
        created
    }

    /// Tira a conversa nova que ficou sem mensagem (R38); `true` se tirou.
    pub fn drop_if_empty(&mut self, chat: &str) -> bool {
        let empty = self.chats.get(chat).is_some_and(|c| {
            c.last.is_none()
                && c.pinned.is_none()
                && !c.locked
                && !c.archived
                && c.remind_at.is_none()
        }) && self.msgs_mut(chat).is_empty();
        empty && self.delete_chat(chat)
    }
}

/// A alteração veio de quem escreveu a mensagem: eu (qualquer aparelho)
/// na minha, o contato na conversa individual, a mesma pessoa no grupo (pelo
/// LID ou pelo número).
/// Opções de uma enquete cujos hashes foram marcados (R44).
pub fn option_names(options: &[String], hashes: &[Vec<u8>]) -> Vec<String> {
    options
        .iter()
        .filter(|o| {
            let h = whatsapp_rust::wacore::poll::compute_option_hash(o);
            hashes.iter().any(|c| c.as_slice() == h.as_slice())
        })
        .cloned()
        .collect()
}

/// Votos que o histórico traz já abertos (hashes das opções) em nomes.
fn votes_from_hashes(options: &[String], votes: &[(String, Vec<Vec<u8>>)]) -> Vec<Vote> {
    if votes.is_empty() {
        return Vec::new();
    }
    let hashes: Vec<([u8; 32], &String)> = options
        .iter()
        .map(|o| (whatsapp_rust::wacore::poll::compute_option_hash(o), o))
        .collect();
    let mut out: Vec<Vote> = Vec::new();
    for (voter, chosen) in votes {
        let names: Vec<String> = hashes
            .iter()
            .filter(|(h, _)| chosen.iter().any(|c| c.as_slice() == h.as_slice()))
            .map(|(_, o)| (*o).clone())
            .collect();
        // O último voto da pessoa vale.
        out.retain(|v| &v.voter != voter);
        if !names.is_empty() {
            out.push(Vote {
                voter: voter.clone(),
                options: names,
            });
        }
    }
    out
}

/// Trecho do texto em volta do termo (minúsculo), até ~120 caracteres.
fn snippet(text: &str, query: &str) -> String {
    let lower = text.to_lowercase();
    let chars: Vec<char> = text.chars().collect();
    // Posição em caracteres (o minúsculo pode mudar o tamanho em bytes).
    let at = lower
        .find(query)
        .map(|b| lower[..b].chars().count())
        .unwrap_or(0)
        .min(chars.len());
    let start = at.saturating_sub(40);
    let end = (at + 80).min(chars.len());
    let mut s: String = chars[start..end].iter().collect();
    if start > 0 {
        s.insert(0, '…');
    }
    if end < chars.len() {
        s.push('…');
    }
    s
}

/// Links `http(s)://` do texto (R49), até 5.
fn urls_in(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace())
        .filter(|w| w.starts_with("https://") || w.starts_with("http://"))
        .map(|w| {
            w.trim_end_matches(['.', ',', ')', ';', '!', '?'])
                .to_owned()
        })
        .filter(|w| w.len() > 8 && w.len() <= 2048)
        .take(5)
        .collect()
}

fn same_author(m: &Msg, inc: &Incoming) -> bool {
    if m.from_me != inc.from_me {
        return false;
    }
    if inc.from_me || !inc.is_group {
        return true;
    }
    !m.sender.is_empty()
        && (m.sender == inc.sender || inc.sender_alt.as_deref() == Some(m.sender.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::Body;
    use crate::event::HistoryChat;

    fn tmp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "papeo-wa-store-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn inc(chat: &str, id: &str, ts: i64, text: &str, from_me: bool) -> Incoming {
        Incoming {
            id: id.into(),
            chat: chat.into(),
            chat_alt: None,
            sender: chat.into(),
            sender_alt: None,
            push_name: "Ana".into(),
            from_me,
            is_group: chat.ends_with("@g.us"),
            ts,
            parsed: Parsed::Body(Body {
                text: text.into(),
                ..Body::default()
            }),
            media: None,
            votes: Vec::new(),
        }
    }

    #[test]
    fn receipts_polls_search_and_gallery() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(
            &inc(ANA, "a", 10, "veja https://exemplo.com/x.", false),
            true,
        );
        s.push_sent(
            ANA,
            Msg {
                id: "m".into(),
                from_me: true,
                ts: 20,
                text: "Combinado".into(),
                ..Msg::default()
            },
        );
        // Recibos só avançam e só nas minhas.
        let ids = vec!["m".to_owned(), "a".to_owned()];
        assert_eq!(s.set_status(ANA, None, &ids, Status::Read).len(), 1);
        assert!(s.set_status(ANA, None, &ids, Status::Delivered).is_empty());
        assert_eq!(s.find(ANA, "m").unwrap().status, Some(Status::Read));
        assert_eq!(s.find(ANA, "a").unwrap().status, None);

        // Enquete: votos do histórico (hashes) e votos abertos depois.
        let mut p = inc(ANA, "p", 30, "Almoço?", false);
        let poll = Poll {
            options: vec!["Sim".into(), "Não".into()],
            selectable: 1,
            ..Poll::default()
        };
        if let Parsed::Body(b) = &mut p.parsed {
            b.kind = Kind::Poll;
            b.poll = Some(poll);
            b.secret = Some(vec![1; 32]);
        }
        p.votes = vec![(
            ANA.to_owned(),
            vec![whatsapp_rust::wacore::poll::compute_option_hash("Não").to_vec()],
        )];
        s.apply(&p, true);
        let m = s.find(ANA, "p").unwrap();
        assert!(
            m.secret.is_some() && m.for_ui().secret.is_none(),
            "segredo não vai à tela"
        );
        assert_eq!(m.poll.as_ref().unwrap().votes[0].options, ["Não"]);
        s.set_vote(ANA, "p", ANA, None, vec!["Sim".into(), "Talvez".into()]);
        s.set_vote(ANA, "p", "", None, vec!["Não".into()]);
        let votes = s.find(ANA, "p").unwrap().poll.unwrap().votes;
        assert_eq!(votes.len(), 2);
        assert_eq!(
            votes[0].options,
            ["Sim"],
            "troca o voto; opção estranha sai"
        );
        s.set_vote(ANA, "p", "", None, vec![]);
        assert_eq!(
            s.find(ANA, "p").unwrap().poll.unwrap().votes.len(),
            1,
            "tirou o voto"
        );

        // Menção: o nome na lista.
        s.push_sent(
            ANA,
            Msg {
                id: "n".into(),
                from_me: true,
                ts: 60,
                text: "oi @5511777".into(),
                mentions: vec![Mention {
                    jid: "5511777@s.whatsapp.net".into(),
                    name: Some("Bia".into()),
                }],
                ..Msg::default()
            },
        );
        assert_eq!(s.chat(ANA).unwrap().last.unwrap().text, "oi @Bia");
        let longer = Msg {
            text: "@55117778 e @5511777".into(),
            mentions: vec![Mention {
                jid: "5511777@s.whatsapp.net".into(),
                name: None,
            }],
            ..Msg::default()
        };
        assert_eq!(
            longer.shown_text(),
            "@55117778 e @+5511777",
            "só o número inteiro"
        );

        // Busca: mais novas primeiro, sem diferença de maiúsculas.
        let found = s.search(ANA, "COMBIN", 10);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "m");
        assert_eq!(s.search(ANA, "almoço", 10)[0].id, "p");
        assert!(s.search(ANA, "  ", 10).is_empty());

        // Galeria: links sem a pontuação do fim.
        let g = s.gallery(ANA);
        assert_eq!(g.links.len(), 1);
        assert_eq!(g.links[0].text, "https://exemplo.com/x");

        // Temporárias: ligadas pela mensagem de protocolo e pelo prazo da
        // mensagem.
        let mut e = inc(ANA, "e", 40, "", false);
        e.parsed = Parsed::Ephemeral { seconds: 86_400 };
        assert!(matches!(s.apply(&e, true), Some(Change::Chat { .. })));
        assert_eq!(s.chat(ANA).unwrap().ephemeral, Some(86_400));
        let mut off = inc(ANA, "f", 70, "oi", false);
        if let Parsed::Body(b) = &mut off.parsed {
            b.expiration = Some(0);
        }
        s.apply(&off, true);
        assert_eq!(s.chat(ANA).unwrap().ephemeral, None);
        let _ = std::fs::remove_dir_all(dir);
    }

    const ANA: &str = "5511999@s.whatsapp.net";
    const BIA: &str = "5511888@s.whatsapp.net";

    #[test]
    fn organize_chats() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(&inc(ANA, "a", 10, "oi", false), true);
        s.apply(&inc(BIA, "b", 20, "olá", false), true);
        // Fixar e arquivar: arquivar desafixa.
        assert!(s.set_pinned(ANA, Some(30)));
        assert_eq!(s.pinned_count(), 1);
        assert!(s.set_archived(ANA, true));
        assert_eq!(s.pinned_count(), 0, "arquivar desafixa");
        // Sem o sinal do WhatsApp, vale o padrão: manter arquivada.
        s.apply(&inc(ANA, "b2", 35, "ainda arquivada", false), true);
        assert!(s.chats(0).iter().find(|c| c.id == ANA).unwrap().archived);
        // Mensagem nova tira do arquivo, salvo "manter arquivadas".
        s.set_keep_archived(false);
        s.apply(&inc(ANA, "c", 40, "e aí", false), true);
        assert!(!s.chats(0).iter().find(|c| c.id == ANA).unwrap().archived);
        s.set_archived(ANA, true);
        s.set_keep_archived(true);
        s.apply(&inc(ANA, "d", 50, "?", false), true);
        assert!(s.chats(0).iter().find(|c| c.id == ANA).unwrap().archived);
        // Mensagem antiga fora de ordem não tira do arquivo.
        s.set_keep_archived(false);
        s.apply(&inc(ANA, "old", 5, "velha", false), true);
        assert!(s.chats(0).iter().find(|c| c.id == ANA).unwrap().archived);
        // Não lida: conta uma; abrir tira a marca.
        s.mark_read(BIA);
        assert!(s.set_marked_unread(BIA, true));
        assert_eq!(s.chats(0).iter().find(|c| c.id == BIA).unwrap().unread, 0);
        let total = s.unread_total(0);
        assert!(total >= 1);
        assert!(s.take_marked_unread(BIA));
        assert!(!s.take_marked_unread(BIA));
        // Trancada.
        assert!(s.set_locked(BIA, true));
        assert!(s.is_locked(BIA));
        // Persiste.
        s.flush().unwrap();
        let s = Store::open(&dir);
        let ana = s.chats(0).into_iter().find(|c| c.id == ANA).unwrap();
        assert!(ana.archived);
        assert!(s.is_locked(BIA));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn locked_survives_unknown_chats_and_merges() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        // Trancada no celular antes de chegar mensagem: a primeira já chega
        // trancada.
        assert!(s.set_locked("777@lid", true));
        s.apply(&inc("777@lid", "a", 10, "segredo", false), true);
        assert!(s.is_locked("777@lid"));
        // O LID vira número: continua trancada.
        let mut m = inc("777@lid", "b", 20, "de novo", false);
        m.chat_alt = Some(ANA.into());
        s.apply(&m, true);
        assert!(s.is_locked(ANA) && !s.has_chat("777@lid"));
        // O teto de conversas não tira a trancada.
        for i in 0..(CHATS_MAX + 2) {
            s.apply(
                &inc(
                    &format!("55{i:09}@s.whatsapp.net"),
                    "x",
                    100 + i as i64,
                    "oi",
                    false,
                ),
                false,
            );
        }
        assert!(s.is_locked(ANA), "trancada ficou");
        // Conversa nova sem mensagem sai; com mensagem, fica.
        assert!(s.open_chat("5511111@s.whatsapp.net", 5));
        assert!(s.drop_if_empty("5511111@s.whatsapp.net"));
        assert!(!s.drop_if_empty(ANA));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn remind_later_brings_the_chat_back() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(&inc(ANA, "a", 10, "oi", false), true);
        s.apply(
            &inc("5521888@s.whatsapp.net", "z", 60, "outra", false),
            true,
        );
        s.mark_read(ANA);
        s.set_archived(ANA, true);
        assert!(s.set_remind(ANA, Some(100)));
        assert!(s.due_reminders(99).is_empty());
        assert_eq!(s.due_reminders(100), vec![ANA.to_owned()]);
        let c = s.chats(0).into_iter().find(|c| c.id == ANA).unwrap();
        assert!(c.marked_unread && !c.archived && c.remind_at.is_none());
        assert_eq!(c.ts, 10, "a hora mostrada é a da última mensagem");
        assert_eq!(s.chats(0)[0].id, ANA, "sobe na lista");
        assert!(s.due_reminders(200).is_empty(), "uma vez só");
        // A hora da conversa continua a da última mensagem: uma mensagem
        // posterior a ela (mas anterior ao lembrete) ainda conta como nova.
        s.set_keep_archived(false);
        s.set_archived(ANA, true);
        s.apply(&inc(ANA, "b", 50, "depois", false), true);
        assert!(!s.chats(0)[0].archived, "mensagem nova tirou do arquivo");
        s.mark_read(ANA);
        let list = s.chats(0);
        assert_eq!(
            (list[0].ts, list[1].id.as_str()),
            (60, ANA),
            "lida: volta ao lugar"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn delete_clear_star_edit_revoke() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(&inc(ANA, "a", 10, "oi", false), true);
        s.apply(&inc(ANA, "b", 20, "minha", true), true);
        s.apply(&inc(ANA, "c", 30, "última", false), true);
        // Editar e apagar para todos: só a própria.
        assert!(s.edit_own(ANA, "a", "trocada").is_none(), "de outra pessoa");
        let m = s.edit_own(ANA, "b", "minha, editada").unwrap();
        assert!(m.edited && m.text == "minha, editada");
        assert!(s.revoke_own(ANA, "a").is_none());
        assert!(s.revoke_own(ANA, "b").unwrap().revoked);
        assert!(
            s.edit_own(ANA, "b", "de novo").is_none(),
            "apagada não edita"
        );
        // Favoritar; limpar deixa só as favoritas.
        assert!(s.set_starred(ANA, "a", true).unwrap().starred);
        assert!(s.clear_chat(ANA));
        let left = s.messages(ANA, None, 50);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, "a");
        assert_eq!(s.chats(0)[0].last.as_ref().unwrap().text, "oi");
        // Apagar para mim.
        assert!(s.delete_message(ANA, "a"));
        assert!(!s.delete_message(ANA, "a"));
        assert!(s.chats(0)[0].last.is_none());
        // Apagar a conversa.
        assert!(s.delete_chat(ANA));
        assert!(s.chats(0).is_empty());
        assert!(s.messages(ANA, None, 50).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn messages_unread_and_persistence() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        assert!(matches!(
            s.apply(&inc(ANA, "a", 10, "oi", false), true),
            Some(Change::New { .. })
        ));
        assert!(
            s.apply(&inc(ANA, "a", 10, "oi", false), true).is_none(),
            "repetida"
        );
        s.apply(&inc(ANA, "b", 20, "tudo bem?", false), true);
        assert_eq!(s.unread_total(0), 2);
        let view = s.chats(0);
        assert_eq!(view[0].name.as_deref(), Some("Ana"), "nome de exibição");
        assert_eq!(view[0].phone.as_deref(), Some("+5511999"));
        assert_eq!(view[0].last.as_ref().unwrap().text, "tudo bem?");
        let read = s.mark_read(ANA);
        assert_eq!(read.len(), 2);
        assert_eq!(s.unread_total(0), 0);
        s.flush().unwrap();
        let mut again = Store::open(&dir);
        let ids: Vec<String> = again
            .messages(ANA, None, 50)
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(
            again.messages(ANA, Some("b"), 50).len(),
            1,
            "anteriores a b"
        );
        // Resposta de outro aparelho zera as não lidas.
        again.apply(&inc(ANA, "c", 30, "x", false), true);
        again.apply(&inc(ANA, "d", 31, "respondi", true), true);
        assert_eq!(again.unread_total(0), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn lid_and_number_are_one_chat() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(&inc("777@lid", "a", 10, "pelo lid", false), true);
        assert!(s.has_chat("777@lid"));
        // Agora com o número junto: a conversa do LID passa para o número.
        let mut m = inc("777@lid", "b", 20, "com número", false);
        m.chat_alt = Some(ANA.into());
        s.apply(&m, true);
        assert!(!s.has_chat("777@lid"));
        let ids: Vec<String> = s
            .messages(ANA, None, 50)
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(s.chats(0)[0].unread, 2);
        // Depois, só o LID já cai no número.
        s.apply(&inc("777@lid", "c", 30, "de novo", false), true);
        assert_eq!(s.messages(ANA, None, 50).len(), 3);
        assert_eq!(s.resolve("777@lid"), ANA);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reactions_edits_and_revokes() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(&inc(ANA, "a", 10, "foto", false), true);
        let mut r = inc(ANA, "r1", 11, "", false);
        r.parsed = Parsed::Reaction {
            target: "a".into(),
            emoji: "❤️".into(),
        };
        let Some(Change::Updated { msg, .. }) = s.apply(&r, true) else {
            panic!("reação");
        };
        assert_eq!(msg.reactions[0].emoji, "❤️");
        r.parsed = Parsed::Reaction {
            target: "a".into(),
            emoji: String::new(),
        };
        let Some(Change::Updated { msg, .. }) = s.apply(&r, true) else {
            panic!()
        };
        assert!(msg.reactions.is_empty(), "tirou a reação");
        let mine = s.set_my_reaction(ANA, "a", "👍").expect("minha reação");
        assert_eq!(mine.reactions.len(), 1);
        assert!(
            mine.reactions[0].sender.is_empty(),
            "a própria fica sem remetente"
        );
        let mine = s.set_my_reaction(ANA, "a", "😂").expect("troca");
        assert_eq!(mine.reactions[0].emoji, "😂");
        assert!(s
            .set_my_reaction(ANA, "a", "")
            .unwrap()
            .reactions
            .is_empty());
        assert!(s.set_my_reaction(ANA, "nada", "👍").is_none());
        let mut e = inc(ANA, "e1", 12, "", false);
        e.parsed = Parsed::Edit {
            target: "a".into(),
            text: "foto nova".into(),
        };
        let Some(Change::Updated { msg, .. }) = s.apply(&e, true) else {
            panic!()
        };
        assert!(msg.edited && msg.text == "foto nova");
        e.parsed = Parsed::Revoke { target: "a".into() };
        let Some(Change::Updated { msg, .. }) = s.apply(&e, true) else {
            panic!()
        };
        assert!(msg.revoked && msg.text.is_empty());
        assert!(s.chats(0)[0].last.as_ref().unwrap().revoked);
        assert_eq!(s.unread_total(0), 1, "reação e edição não contam");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn group_read_by_everyone() {
        const GRUPO: &str = "1203@g.us";
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(&inc(GRUPO, "g0", 10, "oi", false), false);
        s.push_sent(
            GRUPO,
            Msg {
                id: "m".into(),
                from_me: true,
                ts: 20,
                text: "Combinado".into(),
                status: Some(Status::Sent),
                ..Msg::default()
            },
        );
        let ids = vec!["m".to_owned()];
        // Sem o tamanho: fica "enviada", mas guarda quem leu.
        assert!(s
            .set_status(GRUPO, Some("1@lid"), &ids, Status::Read)
            .is_empty());
        assert!(s.needs_size(GRUPO));
        // Três participantes (eu e mais dois): um leu, falta o outro.
        assert!(s.set_group_size(GRUPO, 3, s.size_gen()).unwrap().is_empty());
        assert!(!s.needs_size(GRUPO));
        let changed = s.set_status(GRUPO, Some("2@lid"), &ids, Status::Delivered);
        assert_eq!(
            changed[0].status,
            Some(Status::Delivered),
            "todos receberam"
        );
        assert!(s
            .set_status(GRUPO, Some("2@lid"), &ids, Status::Delivered)
            .is_empty());
        assert!(changed[0].for_ui().got.is_empty(), "lista fora da tela");
        let changed = s.set_status(GRUPO, Some("2@lid"), &ids, Status::Read);
        assert_eq!(changed[0].status, Some(Status::Read), "todos leram");
        let m = s.find(GRUPO, "m").unwrap();
        assert!(m.got.is_empty() && m.seen.is_empty(), "esquece quem leu");
        // Recibo sem participante não conta em grupo.
        s.push_sent(
            GRUPO,
            Msg {
                id: "n".into(),
                from_me: true,
                ts: 30,
                ..Msg::default()
            },
        );
        assert!(s
            .set_status(GRUPO, None, &["n".to_owned()], Status::Read)
            .is_empty());
        // Entrou gente: esquece o tamanho; a resposta pedida antes não vale,
        // a nova recalcula.
        s.set_status(GRUPO, Some("1@lid"), &["n".to_owned()], Status::Read);
        let before = s.size_gen();
        s.forget_size(GRUPO);
        assert!(s.needs_size(GRUPO));
        assert!(
            s.set_group_size(GRUPO, 2, before).is_none(),
            "resposta velha"
        );
        assert!(s.needs_size(GRUPO));
        let changed = s.set_group_size(GRUPO, 2, s.size_gen()).unwrap();
        assert_eq!(changed[0].status, Some(Status::Read));
        assert!(s.set_ephemeral(GRUPO, 86_400));
        assert!(!s.set_ephemeral(GRUPO, 86_400));
        assert_eq!(s.ephemeral(GRUPO), Some(86_400));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn group_receipts_stay_small() {
        const GRUPO: &str = "1204@g.us";
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(&inc(GRUPO, "g0", 10, "oi", false), false);
        for i in 0..=TRACK_MSGS {
            s.push_sent(
                GRUPO,
                Msg {
                    id: format!("m{i}"),
                    from_me: true,
                    ts: 20 + i as i64,
                    status: Some(Status::Sent),
                    ..Msg::default()
                },
            );
        }
        // Entrar gente em outro grupo não descarta a resposta deste.
        s.apply(&inc("1205@g.us", "h0", 10, "oi", false), false);
        let before = s.size_gen();
        s.forget_size("1205@g.us");
        assert!(s.set_group_size(GRUPO, 3, before).unwrap().is_empty());
        // A mesma pessoa pelo LID e pelo número conta uma vez.
        s.learn("9@lid", "5511900000009@s.whatsapp.net");
        let last = vec![format!("m{TRACK_MSGS}")];
        assert!(s
            .set_status(GRUPO, Some("9@lid"), &last, Status::Read)
            .is_empty());
        assert!(s
            .set_status(
                GRUPO,
                Some("5511900000009@s.whatsapp.net"),
                &last,
                Status::Read
            )
            .is_empty());
        let m = s.find(GRUPO, &last[0]).unwrap();
        assert_eq!(m.seen, vec!["5511900000009@s.whatsapp.net".to_owned()]);
        // Só as últimas mensagens minhas guardam quem leu.
        let oldest = vec!["m0".to_owned()];
        assert!(s
            .set_status(GRUPO, Some("1@lid"), &oldest, Status::Read)
            .is_empty());
        assert!(s.find(GRUPO, "m0").unwrap().seen.is_empty());
        // Grupo grande demais: esquece as listas.
        assert!(s
            .set_group_size(GRUPO, TRACK_OTHERS_MAX + 2, s.size_gen())
            .unwrap()
            .is_empty());
        assert!(s.find(GRUPO, &last[0]).unwrap().seen.is_empty());
        assert!(s
            .set_status(GRUPO, Some("1@lid"), &last, Status::Read)
            .is_empty());
        assert!(s.find(GRUPO, &last[0]).unwrap().got.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_the_author_edits_or_revokes() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(&inc(ANA, "meu", 10, "minha", true), false);
        let mut e = inc(ANA, "x1", 11, "", false);
        e.parsed = Parsed::Edit {
            target: "meu".into(),
            text: "forjada".into(),
        };
        assert!(s.apply(&e, true).is_none(), "contato não edita a minha");
        e.parsed = Parsed::Revoke {
            target: "meu".into(),
        };
        assert!(s.apply(&e, true).is_none(), "contato não apaga a minha");

        const GRUPO: &str = "1203@g.us";
        let mut m = inc(GRUPO, "g1", 20, "do Pedro", false);
        m.sender = "111@lid".into();
        s.apply(&m, false);
        let mut other = inc(GRUPO, "x2", 21, "", false);
        other.sender = "222@lid".into();
        other.parsed = Parsed::Edit {
            target: "g1".into(),
            text: "forjada".into(),
        };
        assert!(s.apply(&other, true).is_none(), "outro membro não edita");
        other.parsed = Parsed::Revoke {
            target: "g1".into(),
        };
        assert!(s.apply(&other, true).is_none(), "outro membro não apaga");
        let mut mine = inc(GRUPO, "x3", 22, "", true);
        mine.parsed = Parsed::Edit {
            target: "g1".into(),
            text: "forjada".into(),
        };
        assert!(s.apply(&mine, true).is_none(), "eu não edito a do Pedro");
        let mut pedro = inc(GRUPO, "x4", 23, "", false);
        pedro.sender = "5511777@s.whatsapp.net".into();
        pedro.sender_alt = Some("111@lid".into());
        pedro.parsed = Parsed::Edit {
            target: "g1".into(),
            text: "corrigida".into(),
        };
        let Some(Change::Updated { msg, .. }) = s.apply(&pedro, true) else {
            panic!("o autor edita (pelo número, com o LID ao lado)")
        };
        assert_eq!(msg.text, "corrigida");
        let msgs = s.messages(ANA, None, 50);
        assert_eq!(msgs[0].text, "minha");
        assert!(!msgs[0].revoked);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn history_sets_names_and_unread() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        let h = History {
            chats: vec![HistoryChat {
                id: "888@lid".into(),
                pn: Some(ANA.into()),
                lid: None,
                name: Some("Ana Souza".into()),
                unread: 3,
                ts: 50,
                muted_until: Some(i64::MAX),
                archived: true,
                pinned: Some(45),
                messages: vec![
                    inc("888@lid", "h1", 40, "antiga", false),
                    inc("888@lid", "h2", 50, "minha", true),
                ],
                ..HistoryChat::default()
            }],
            push_names: vec![],
            lid_pn: vec![],
        };
        s.apply_history(&h);
        let v = s.chats(0);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].id, ANA);
        assert_eq!(v[0].name.as_deref(), Some("Ana Souza"));
        assert_eq!(v[0].unread, 3, "a contagem do celular vale");
        assert!(v[0].muted, "silenciada no celular");
        assert!(
            v[0].archived && v[0].pinned == Some(45),
            "arquivada e fixada no celular"
        );
        assert_eq!(s.unread_total(0), 0, "silenciada não conta");
        assert_eq!(s.messages(ANA, None, 10).len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn caps_and_ui_copy() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        for i in 0..(MSGS_MAX + 10) {
            s.apply(&inc(ANA, &format!("m{i}"), i as i64, "x", false), false);
        }
        assert_eq!(s.messages(ANA, None, 10_000).len(), MSGS_MAX);
        for i in 0..(CHATS_MAX + 3) {
            s.apply(
                &inc(
                    &format!("{i}@s.whatsapp.net"),
                    "a",
                    1000 + i as i64,
                    "x",
                    false,
                ),
                false,
            );
        }
        assert_eq!(s.chats(0).len(), CHATS_MAX);
        assert!(!s.has_chat(ANA), "a mais antiga saiu");
        let mut m = inc(ANA, "img", 5000, "", false);
        m.media = Some(vec![1, 2, 3]);
        m.parsed = Parsed::Body(Body {
            kind: Kind::Image,
            ..Body::default()
        });
        s.apply(&m, false);
        let ui = s.messages(ANA, None, 1).pop().unwrap();
        assert!(ui.has_media && ui.media.is_none());
        assert!(s.find(ANA, "img").unwrap().media.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn muted_chats_do_not_count() {
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(&inc(ANA, "a", 10, "oi", false), true);
        s.set_muted(ANA, Some(i64::MAX));
        assert_eq!(s.unread_total(100), 0);
        assert!(s.chats(100)[0].muted);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_old_call_line_on_a_full_chat_is_left_out() {
        use crate::session::CallOutcome;
        let dir = tmp();
        let mut s = Store::open(&dir);
        for i in 0..MSGS_MAX {
            s.apply(
                &inc(ANA, &format!("m{i}"), 100 + i as i64, "oi", false),
                true,
            );
        }
        let unread = s.chats(100)[0].unread;
        let line = CallLine {
            video: false,
            group: false,
            outcome: CallOutcome::Missed,
            secs: None,
        };
        assert!(s.add_call(ANA, "OLD", false, 50, line, true).is_none());
        assert_eq!(s.chats(100)[0].unread, unread);
        assert!(s.add_call(ANA, "NEW", false, 10_000, line, true).is_some());
        assert_eq!(s.chats(100)[0].unread, unread + 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn call_lines_count_once_and_old_readers_cope() {
        use crate::session::CallOutcome;
        let dir = tmp();
        let mut s = Store::open(&dir);
        s.apply(&inc(ANA, "a", 10, "oi", false), true);
        s.apply(&inc(ANA, "b", 30, "tudo bem?", false), true);
        let missed = CallLine {
            video: false,
            group: false,
            outcome: CallOutcome::Missed,
            secs: None,
        };
        // Entra na ordem da hora; a perdida conta como não lida.
        assert!(s.add_call(ANA, "C1", false, 20, missed, true).is_some());
        assert!(
            s.add_call(ANA, "C1", false, 20, missed, true).is_none(),
            "uma por chamada"
        );
        let ids: Vec<String> = s
            .messages(ANA, None, 10)
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, ["a", "call:C1", "b"]);
        assert_eq!(s.chats(100)[0].unread, 3);
        // A mais nova vira a prévia da conversa; conversada não conta.
        let talked = CallLine {
            outcome: CallOutcome::Talked,
            secs: Some(75),
            ..missed
        };
        s.add_call(ANA, "C2", true, 40, talked, true);
        let view = &s.chats(100)[0];
        assert_eq!(view.unread, 3);
        assert_eq!(view.last.as_ref().and_then(|p| p.call), Some(talked));
        // Volta do disco igual.
        s.flush().unwrap();
        let again = Store::open(&dir);
        assert_eq!(
            again.chats(100)[0].last.as_ref().and_then(|p| p.call),
            Some(talked)
        );
        // Gravada como `other` (uma versão antiga não conhece `call`) e um
        // tipo desconhecido de uma versão nova vira `other`.
        let json = serde_json::to_value(Msg {
            call: Some(talked),
            kind: Kind::Other,
            ..Msg::default()
        })
        .unwrap();
        assert_eq!(json["kind"], "other");
        let newer: Msg = serde_json::from_str(r#"{"id":"x","kind":"hologram"}"#).unwrap();
        assert_eq!(newer.kind, Kind::Other);
        // A linha não vai ao WhatsApp: nem achada para citar ou reagir, nem
        // no "lido" (que vai para as mensagens de verdade).
        assert!(s.find(ANA, "call:C1").is_none());
        assert!(s
            .find_call(ANA, "C1")
            .is_some_and(|m| m.call == Some(missed)));
        let read: Vec<String> = s.mark_read(ANA).into_iter().map(|(id, _)| id).collect();
        assert_eq!(read, ["b", "a"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
