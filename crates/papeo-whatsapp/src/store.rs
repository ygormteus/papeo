//! Conversas e mensagens guardadas pelo Papeo (spec 52, R11, R12, R14,
//! R16): só na pasta da conta, com teto (500 conversas, 500 mensagens por
//! conversa), gravação atômica e só das conversas que mudaram.
//!
//! `chats.json` guarda a lista (e os nomes e pares LID/número aprendidos);
//! cada conversa tem `msgs/<hash>.json`, carregado sob demanda (poucas na
//! memória ao mesmo tempo).

use crate::content::{Kind, Parsed, Quote};
use crate::event::{History, Incoming};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

pub const CHATS_MAX: usize = 500;
pub const MSGS_MAX: usize = 500;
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
}

impl Chat {
    pub fn muted(&self, now: i64) -> bool {
        self.muted_until.is_some_and(|t| t > now)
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
    /// A mensagem original codificada (base64), para baixar a mídia. Nunca
    /// vai para a tela (`for_ui`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    /// Só na tela: tem mídia para baixar.
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_media: bool,
}

impl Msg {
    /// Cópia para a tela: sem a mensagem codificada.
    pub fn for_ui(&self) -> Msg {
        Msg {
            has_media: self.media.is_some(),
            media: None,
            ..self.clone()
        }
    }

    fn preview(&self) -> Preview {
        Preview {
            kind: self.kind,
            text: self.text.chars().take(200).collect(),
            from_me: self.from_me,
            sender_name: self.sender_name.clone(),
            file_name: self.file_name.clone(),
            revoked: self.revoked,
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
}

/// O que mudou com uma mensagem.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// Mensagem nova na conversa.
    New { chat: String, msg: Msg },
    /// Mensagem existente mudou (reação, edição, apagada).
    Updated { chat: String, msg: Msg },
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
}

pub struct Store {
    dir: PathBuf,
    chats: HashMap<String, Chat>,
    lid_pn: HashMap<String, String>,
    names: HashMap<String, String>,
    msgs: HashMap<String, Vec<Msg>>,
    loaded: VecDeque<String>,
    dirty: HashSet<String>,
    index_dirty: bool,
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
            msgs: HashMap::new(),
            loaded: VecDeque::new(),
            dirty: HashSet::new(),
            index_dirty: false,
        }
    }

    /// Guarda vazio (conta desvinculada: nada é lido do disco).
    pub fn empty(dir: &Path) -> Store {
        Store {
            dir: dir.to_owned(),
            chats: HashMap::new(),
            lid_pn: HashMap::new(),
            names: HashMap::new(),
            msgs: HashMap::new(),
            loaded: VecDeque::new(),
            dirty: HashSet::new(),
            index_dirty: false,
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
            };
            let data = serde_json::to_vec(&index).map_err(std::io::Error::other)?;
            write_atomic(&self.dir.join(INDEX_FILE), &data)?;
            self.index_dirty = false;
        }
        Ok(())
    }

    pub fn is_dirty(&self) -> bool {
        self.index_dirty || !self.dirty.is_empty()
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
        let chat = self.chats.entry(to.to_owned()).or_insert_with(|| Chat {
            id: to.to_owned(),
            ..Chat::default()
        });
        chat.unread = chat.unread.saturating_add(old.unread);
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

    fn msg_of(inc: &Incoming, body: &crate::content::Body) -> Msg {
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
            quote: body.quote.clone(),
            media: inc
                .media
                .as_ref()
                .map(|m| base64::engine::general_purpose::STANDARD.encode(m)),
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
                .filter(|c| c.id != keep)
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
                let msg = Self::msg_of(inc, body);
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
                } else if count_unread {
                    c.unread = c.unread.saturating_add(1);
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
            Parsed::Skip => None,
        }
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
        }
    }

    /// Mensagem enviada daqui (o WhatsApp não devolve as nossas).
    pub fn push_sent(&mut self, chat: &str, msg: Msg) -> Option<Change> {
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
            let is_new = !self.chats.contains_key(&chat);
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
            // `apply` de mensagens próprias zera as não lidas: vale a do celular.
            if is_new {
                if let Some(c) = self.chats.get_mut(&chat) {
                    c.unread = hc.unread;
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
        }
    }

    /// Conversas, mais recentes primeiro.
    pub fn chats(&self, now: i64) -> Vec<ChatView> {
        let mut list: Vec<ChatView> = self.chats.values().map(|c| self.view(c, now)).collect();
        list.sort_by(|a, b| b.ts.cmp(&a.ts).then_with(|| a.id.cmp(&b.id)));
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
        list[start..end].iter().map(Msg::for_ui).collect()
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

    pub fn find(&mut self, chat: &str, id: &str) -> Option<Msg> {
        if !self.chats.contains_key(chat) {
            return None;
        }
        self.msgs_mut(chat).iter().find(|m| m.id == id).cloned()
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
        self.index_dirty = true;
        let list = self.msgs_mut(chat);
        list.iter()
            .rev()
            .take_while(|m| !m.from_me)
            .take(n)
            .map(|m| (m.id.clone(), m.sender.clone()))
            .collect()
    }

    /// Lida em outro aparelho: só zera aqui (o WhatsApp já sabe).
    pub fn mark_read_local(&mut self, chat: &str) {
        if let Some(c) = self.chats.get_mut(chat) {
            if c.unread > 0 {
                c.unread = 0;
                self.index_dirty = true;
            }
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
            .fold(0u32, |n, c| n.saturating_add(c.unread))
    }
}

/// A alteração veio de quem escreveu a mensagem: eu (qualquer aparelho)
/// na minha, o contato na conversa individual, a mesma pessoa no grupo (pelo
/// LID ou pelo número).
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
        }
    }

    const ANA: &str = "5511999@s.whatsapp.net";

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
                messages: vec![
                    inc("888@lid", "h1", 40, "antiga", false),
                    inc("888@lid", "h2", 50, "minha", true),
                ],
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
}
