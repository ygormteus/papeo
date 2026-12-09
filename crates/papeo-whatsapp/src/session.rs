//! Uma sessão do WhatsApp (spec 52, R1–R3): abre a pasta da conta, liga o
//! cliente da biblioteca (SQLite, WebSocket, HTTP do Papeo, presença
//! manual, nome "Papeo") e entrega os eventos já no formato do Papeo.

use crate::content::{self, Parsed};
use crate::event::{self, Activity, Incoming, WaEvent};
use crate::http::ReqwestHttp;
use crate::store::Status;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use whatsapp_rust::download::{DownloadLimits, MediaType};
use whatsapp_rust::features::{
    message_range, ChatActivity, ClearChatOptions, GroupCreateOptions, GroupDescription,
    GroupParticipantOptions, GroupSubject, JoinGroupResult, MediaRetryResult, MediaReuploadRequest,
    MembershipApprovalMode, ParticipantChangeResponse, ParticipantType, PollVoteCiphertext,
    PresenceStatus, PreviousDescription, ProfilePictureLookup, ProfilePictureRequest,
    ProfilePictureTarget, ProfilePictureType,
};
use whatsapp_rust::pair_code::PairCodeOptions;
use whatsapp_rust::prelude::*;
use whatsapp_rust::transport::TokioWebSocketTransportFactory;
use whatsapp_rust::wacore::proto_helpers::{
    build_quote_context_with_info, MessageBuilderExt, MessageExt,
};
use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction;
use whatsapp_rust::wacore::store::DevicePropsOverride;
use whatsapp_rust::wacore::types::presence::ReceiptType;
use whatsapp_rust::waproto::protobuf::MessageField;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::{
    EditRequest, MessageId, MessageRef, MessageSecret, PollRef, PresencePolicy, SendOptions,
    SendRequest, UploadOptions,
};

mod call;
mod social;
pub use call::{CallAudio, CallOffer, CallOutcome, CallProblem, CallState, CALL_FRAME, RING_SECS};
use social::is_status;
pub use social::{
    channel_code, channel_jid_ok, poll_counts, ChannelCounts, ChannelInfo, ChannelPost,
    CommunityBrief, CommunityGroup, StatusMedia, StatusReady,
};

/// Mensagem guardada cuja mídia baixar (R19, R39).
pub struct MediaTarget<'a> {
    pub chat: &'a str,
    pub id: &'a str,
    /// Quem enviou, em grupo (vazio na própria ou fora de grupo).
    pub sender: &'a str,
    pub from_me: bool,
    /// A mensagem codificada guardada.
    pub raw: &'a [u8],
}

/// Mídia baixada. `updated`: a mensagem com o caminho novo, quando o
/// celular enviou de novo (guardar no lugar da antiga).
pub struct Downloaded {
    pub bytes: Vec<u8>,
    pub updated: Option<Vec<u8>>,
}

/// Chave da mídia (32 bytes) da parte da mensagem que tem arquivo.
fn media_key(m: &wa::Message) -> Option<[u8; 32]> {
    let key = m
        .image_message
        .as_option()
        .and_then(|x| x.media_key.as_deref())
        .or_else(|| {
            m.video_message
                .as_option()
                .and_then(|x| x.media_key.as_deref())
        })
        .or_else(|| {
            m.ptv_message
                .as_option()
                .and_then(|x| x.media_key.as_deref())
        })
        .or_else(|| {
            m.audio_message
                .as_option()
                .and_then(|x| x.media_key.as_deref())
        })
        .or_else(|| {
            m.document_message
                .as_option()
                .and_then(|x| x.media_key.as_deref())
        })
        .or_else(|| {
            m.sticker_message
                .as_option()
                .and_then(|x| x.media_key.as_deref())
        })?;
    key.try_into().ok()
}

/// Troca o caminho da mídia no servidor (depois de o celular enviar de novo).
fn set_direct_path(m: &mut wa::Message, path: String) {
    let path = Some(path);
    if let Some(x) = m.image_message.as_option_mut() {
        x.direct_path = path;
    } else if let Some(x) = m.video_message.as_option_mut() {
        x.direct_path = path;
    } else if let Some(x) = m.ptv_message.as_option_mut() {
        x.direct_path = path;
    } else if let Some(x) = m.audio_message.as_option_mut() {
        x.direct_path = path;
    } else if let Some(x) = m.document_message.as_option_mut() {
        x.direct_path = path;
    } else if let Some(x) = m.sticker_message.as_option_mut() {
        x.direct_path = path;
    }
}

/// Recebe os eventos. Chamado dentro das tarefas da sessão: deve ser rápido
/// (passar adiante por um canal, por exemplo).
pub type Sink = Arc<dyn Fn(WaEvent) + Send + Sync>;

/// Nome do arquivo das chaves e do estado do protocolo dentro da pasta.
pub const DB_FILE: &str = "wa.db";

pub struct Options {
    /// Pasta só desta conta (criada se faltar).
    pub dir: PathBuf,
    /// Vincular pelo número (só dígitos, com o código do país) em vez do QR.
    pub pair_phone: Option<String>,
    /// Mensagens guardadas por conversa do histórico.
    pub history_per_chat: usize,
}

pub struct Session {
    client: Arc<Client>,
    http: ReqwestHttp,
    handle: Mutex<Option<BotHandle>>,
    /// Chamadas tocando e a em curso (spec 53).
    calls: call::Calls,
    sink: Sink,
}

/// Mensagem citada numa resposta (R21).
pub struct QuoteRef {
    pub id: String,
    /// Quem enviou a citada (vazio = a própria conta).
    pub sender: String,
    /// A citada codificada (mídia) ou nada (texto: `text` vira a citada).
    pub message: Option<Vec<u8>>,
    pub text: String,
}

/// Arquivo a enviar (R20).
pub struct Outgoing {
    pub bytes: Vec<u8>,
    pub file_name: String,
    pub mime: String,
    pub caption: String,
    /// Como foto (senão, documento).
    pub photo: bool,
    /// Mensagem de voz gravada (Ogg/Opus), com a duração em segundos (R48).
    pub voice: Option<u32>,
}

/// Participante de grupo (R49).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Participant {
    pub jid: String,
    /// Número com `+`, quando o WhatsApp informa.
    pub phone: Option<String>,
    pub admin: bool,
    /// Quem criou o grupo (não perde o administrador).
    pub owner: bool,
    /// A própria conta.
    pub me: bool,
}

/// Configurações do grupo (R55).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupSettings {
    /// Só administradores enviam mensagens.
    pub announce: bool,
    /// Só administradores editam os dados.
    pub locked: bool,
    /// Aprovar quem entra.
    pub approval: bool,
    /// A própria conta é administradora.
    pub admin: bool,
    /// Participantes, com a própria conta.
    pub size: u32,
    /// Prazo das temporárias (segundos; 0 = desligadas).
    pub ephemeral: u32,
}

/// Dados da conversa vindos do WhatsApp (R49).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChatInfo {
    /// Recado do contato ou descrição do grupo.
    pub about: Option<String>,
    pub participants: Vec<Participant>,
    /// Contato bloqueado (só conversa individual).
    pub blocked: Option<bool>,
    /// Ainda participa (só grupo).
    pub member: Option<bool>,
    /// Só grupo (R55).
    pub group: Option<GroupSettings>,
}

/// Enquete criada (R51): o id, quem criou (como os outros veem) e o
/// segredo, para votar e abrir os votos.
pub struct CreatedPoll {
    pub id: String,
    pub creator: String,
    pub secret: Vec<u8>,
}

/// Grupo resumido: nome e tamanho (R52).
pub struct GroupBrief {
    pub chat: String,
    pub name: Option<String>,
    pub size: Option<u32>,
}

/// Quem não pôde entrar, sair ou mudar (R54, R56): o código do WhatsApp
/// (`403` privacidade, `409` já participa, `408` saiu há pouco...).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MemberFailure {
    pub jid: String,
    pub code: String,
}

/// Grupo criado (R54).
pub struct NewGroup {
    pub chat: String,
    pub failed: Vec<MemberFailure>,
    /// Quantos ficaram no grupo, com a própria conta; sem a consulta, nada.
    pub size: Option<u32>,
}

/// Prévia do grupo pelo link (R57).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupPreview {
    pub name: String,
    pub description: Option<String>,
    pub size: Option<u32>,
    pub approval: bool,
}

/// Pedido para entrar (R58).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinRequest {
    pub jid: String,
    pub at: Option<u64>,
}

/// Meu perfil (R53).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Profile {
    pub name: String,
    pub about: Option<String>,
    /// Número com `+`.
    pub phone: Option<String>,
    /// Endereço da própria conta (para a foto).
    pub jid: Option<String>,
}

/// Mudança nos dados de uma conversa (R55).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatSetting {
    Subject(String),
    Description(String),
    Announce(bool),
    Locked(bool),
    Approval(bool),
    /// Prazo das temporárias em segundos (0 desliga); também individual.
    Ephemeral(u32),
    RemovePhoto,
}

/// Ação sobre participantes (R56, R58).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberOp {
    Add,
    Remove,
    Promote,
    Demote,
    Approve,
    Reject,
}

/// Prazos de temporárias que o WhatsApp oferece.
pub const EPHEMERAL_CHOICES: [u32; 4] = [0, 86_400, 604_800, 7_776_000];

/// Código do link de convite (`https://chat.whatsapp.com/<código>` ou só o
/// código), conferido: só letras e números.
pub fn invite_code(input: &str) -> Option<String> {
    // O endereço em qualquer caixa; o código, como veio.
    fn strip<'a>(s: &'a str, prefix: &str) -> &'a str {
        match s.get(..prefix.len()) {
            Some(head) if head.eq_ignore_ascii_case(prefix) => &s[prefix.len()..],
            _ => s,
        }
    }
    let s = input.trim();
    let s = match strip(s, "https://") {
        rest if rest.len() < s.len() => rest,
        _ => strip(s, "http://"),
    };
    let s = strip(s, "www.");
    let s = strip(s, "chat.whatsapp.com/");
    let s = strip(s, "invite/");
    let s = s.split(['?', '#']).next().unwrap_or_default();
    let s = s.trim_end_matches('/');
    let ok = (6..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric());
    ok.then(|| s.to_owned())
}

/// Pessoa (número ou LID) como participante; grupo e outros servidores não.
pub fn person_jid(raw: &str) -> Option<Jid> {
    let jid: Jid = raw.trim().parse().ok()?;
    let digits = (5..=20).contains(&jid.user.len()) && jid.user.bytes().all(|b| b.is_ascii_digit());
    (digits && matches!(jid.server, Server::Pn | Server::Lid) && jid.device == 0)
        .then(|| jid.to_non_ad())
}

/// Participantes conferidos (só pessoas).
fn people(raw: &[String]) -> Result<Vec<Jid>, String> {
    raw.iter()
        .map(|r| person_jid(r).ok_or_else(|| "participante inválido".to_owned()))
        .collect()
}

fn failures(list: Vec<ParticipantChangeResponse>) -> Vec<MemberFailure> {
    list.into_iter()
        .filter(|r| !r.is_ok())
        .take(1024)
        .map(|r| MemberFailure {
            jid: jid_text(&r.jid),
            code: r
                .error
                .unwrap_or_default()
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .take(16)
                .collect(),
        })
        .collect()
}

/// Uma mensagem guardada, para as ações sobre ela (R32–R35).
pub struct MsgKey<'a> {
    pub chat: &'a str,
    pub id: &'a str,
    /// Quem enviou, em grupo (vazio na própria ou fora de grupo).
    pub sender: &'a str,
    pub from_me: bool,
    /// Segundos Unix.
    pub ts: i64,
}

/// Organizar a conversa (R26–R31), igual em todos os aparelhos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatOp {
    Archive(bool),
    Pin(bool),
    Lock(bool),
    /// `true` = lida; `false` = marcada como não lida.
    Read(bool),
    /// Silenciar até (segundos; `i64::MAX` = sempre) ou `None` para tirar.
    Mute(Option<i64>),
    Delete,
    Clear,
}

/// Quem escreveu, para endereçar a mensagem (só em grupo, de outra pessoa).
fn author_of(sender: &str, from_me: bool) -> Result<Option<Jid>, String> {
    if from_me || sender.is_empty() {
        return Ok(None);
    }
    sender
        .parse()
        .map(Some)
        .map_err(|_| "remetente inválido".to_owned())
}

fn msg_ref<'a>(
    jid: &'a Jid,
    author: Option<&'a Jid>,
    id: &str,
    from_me: bool,
) -> Result<MessageRef<'a>, String> {
    let msg_id = MessageId::new(id).map_err(|e| e.to_string())?;
    MessageRef::new(jid, msg_id, author, from_me).map_err(|e| e.to_string())
}

/// Mensagem enviada: id e a mensagem codificada (para guardar a mídia).
pub struct Sent {
    pub id: String,
    pub message: Vec<u8>,
}

/// Teto da foto de perfil (prévia).
const PICTURE_MAX: usize = 1024 * 1024;

/// Só os dígitos de um número de telefone (`+55 (11) 9…` → `5511…`), com 8
/// a 15 dígitos (E.164), ou `None`.
pub fn phone_digits(raw: &str) -> Option<String> {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    let ok_chars = raw
        .chars()
        .all(|c| c.is_ascii_digit() || " +-().".contains(c));
    (ok_chars && (8..=15).contains(&digits.len())).then_some(digits)
}

/// Endereço de conversa que o Papeo aceita como destino: contato (número ou
/// LID) ou grupo, sem aparelho.
pub fn chat_jid(raw: &str) -> Result<Jid, String> {
    let jid: Jid = raw
        .parse()
        .map_err(|_| "endereço de conversa inválido".to_owned())?;
    let ok = matches!(jid.server, Server::Pn | Server::Lid | Server::Group)
        && jid.device == 0
        && !jid.user.is_empty()
        && jid
            .user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    if ok && jid.to_string() == raw {
        Ok(jid)
    } else {
        Err("endereço de conversa inválido".to_owned())
    }
}

/// Endereço de grupo (`@g.us`) conferido.
fn group_jid(chat: &str) -> Result<Jid, String> {
    let jid = chat_jid(chat)?;
    if jid.server != Server::Group {
        return Err("não é grupo".to_owned());
    }
    Ok(jid)
}

fn jid_text(jid: &Jid) -> String {
    jid.to_non_ad_string()
}

fn incoming(m: &InboundMessage) -> Option<Incoming> {
    let info = &m.info;
    let src = &info.source;
    if info.is_status_stanza || matches!(src.chat.server, Server::Broadcast | Server::Newsletter) {
        return None;
    }
    let parsed = content::parse(&m.message);
    if parsed == Parsed::Skip {
        return None;
    }
    let chat = jid_text(&src.chat);
    let chat_alt = if src.is_group {
        None
    } else if src.is_from_me {
        src.recipient_alt.as_ref().map(jid_text)
    } else {
        src.sender_alt.as_ref().map(jid_text)
    };
    Some(Incoming {
        id: info.id.to_string(),
        chat,
        chat_alt,
        sender: jid_text(&src.sender),
        sender_alt: src.sender_alt.as_ref().map(jid_text),
        push_name: info.push_name.to_string(),
        from_me: src.is_from_me,
        is_group: src.is_group,
        ts: info.timestamp.as_secs(),
        media: event::media_of(&m.message, &parsed),
        parsed,
        votes: Vec::new(),
    })
}

fn translate(event: &Event, per_chat: usize, sink: &Sink) {
    match event {
        Event::PairingQrCode(qr) => sink(WaEvent::Qr(qr.code.clone())),
        Event::PairingCode(c) => sink(WaEvent::PairCode(c.code.clone())),
        Event::PairingQrCodesExhausted(_) => sink(WaEvent::PairTimeout),
        Event::PairSuccess(p) => sink(WaEvent::Paired {
            me: jid_text(&p.id),
        }),
        Event::Connected(_) => sink(WaEvent::Connected),
        Event::Disconnected(_) => sink(WaEvent::Disconnected),
        Event::LoggedOut(_) => sink(WaEvent::LoggedOut),
        Event::Messages(_) => {
            for m in event.messages() {
                if let Some(i) = incoming(m) {
                    sink(WaEvent::Message(Box::new(i)));
                } else if let Some(i) = social::status_incoming(m) {
                    sink(WaEvent::Status(Box::new(i)));
                } else if let Some((channel, post)) = social::channel_incoming(m) {
                    sink(WaEvent::ChannelPost {
                        channel,
                        post: Box::new(post),
                    });
                }
            }
        }
        Event::ContactUpdate(u) => {
            let a = &u.action;
            let pick = |raw: &Option<String>, server: Server| {
                raw.as_deref()
                    .and_then(|j| j.parse::<Jid>().ok())
                    .filter(|j| j.server == server)
                    .map(|j| jid_text(&j))
            };
            let mut pn = pick(&a.pn_jid, Server::Pn);
            let mut lid = pick(&a.lid_jid, Server::Lid);
            match u.jid.server {
                Server::Pn => pn = pn.or_else(|| Some(jid_text(&u.jid))),
                Server::Lid => lid = lid.or_else(|| Some(jid_text(&u.jid))),
                _ => return,
            }
            let name = a
                .full_name
                .as_deref()
                .or(a.first_name.as_deref())
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(|n| n.chars().take(100).collect());
            sink(WaEvent::Contact {
                jid: jid_text(&u.jid),
                contact: Some(crate::store::Contact { pn, lid, name }),
                full: u.from_full_sync,
            });
        }
        Event::ContactRemoved(u) => sink(WaEvent::Contact {
            jid: jid_text(&u.jid),
            contact: None,
            full: false,
        }),
        Event::NewsletterLiveUpdate(u) => {
            let updates = social::channel_counts(u);
            if !updates.is_empty() {
                sink(WaEvent::ChannelCounts {
                    channel: jid_text(&u.newsletter_jid),
                    updates,
                });
            }
        }
        Event::HistorySync(lazy) => {
            if let Some(sync) = lazy.get() {
                sink(WaEvent::History(Box::new(event::history(sync, per_chat))));
            }
        }
        Event::MarkChatAsReadUpdate(u) if u.action.read == Some(true) => {
            sink(WaEvent::ReadElsewhere {
                chat: jid_text(&u.jid),
            });
        }
        Event::MarkChatAsReadUpdate(u) if u.action.read == Some(false) => {
            sink(WaEvent::MarkedRead {
                chat: jid_text(&u.jid),
                read: false,
            });
        }
        Event::MuteUpdate(u) => sink(WaEvent::Muted {
            chat: jid_text(&u.jid),
            until: event::mute_until(u.action.muted.unwrap_or(false), u.action.mute_end_timestamp),
        }),
        Event::ArchiveUpdate(u) => sink(WaEvent::Archived {
            chat: jid_text(&u.jid),
            archived: u.action.archived == Some(true),
        }),
        Event::PinUpdate(u) => sink(WaEvent::Pinned {
            chat: jid_text(&u.jid),
            at: (u.action.pinned == Some(true)).then(|| u.timestamp.as_secs()),
        }),
        Event::LockChatUpdate(u) => sink(WaEvent::Locked {
            chat: jid_text(&u.jid),
            locked: u.action.locked == Some(true),
        }),
        Event::DeleteChatUpdate(u) => sink(WaEvent::ChatDeleted {
            chat: jid_text(&u.jid),
        }),
        Event::ClearChatUpdate(u) => sink(WaEvent::ChatCleared {
            chat: jid_text(&u.jid),
        }),
        Event::DeleteMessageForMeUpdate(u) => sink(WaEvent::DeletedForMe {
            chat: jid_text(&u.chat_jid),
            id: u.message_id.clone(),
        }),
        Event::StarUpdate(u) => sink(WaEvent::Starred {
            chat: jid_text(&u.chat_jid),
            id: u.message_id.clone(),
            starred: u.action.starred == Some(true),
        }),
        Event::UnarchiveChatsSettingUpdate(u) => {
            // O sinal do WhatsApp é o contrário da chave do celular.
            sink(WaEvent::KeepArchived(!u.unarchive_chats));
        }
        Event::Receipt(r) => {
            let status = match r.r#type {
                ReceiptType::Delivered => Status::Delivered,
                ReceiptType::Read => Status::Read,
                ReceiptType::Played => Status::Played,
                _ => return,
            };
            let src = &r.source;
            // Alguém viu status meus (R62).
            if is_status(&src.chat) {
                let person = matches!(src.sender.server, Server::Pn | Server::Lid);
                if person && !src.is_from_me && matches!(status, Status::Read | Status::Played) {
                    let pn = src.sender_alt.as_ref().filter(|a| a.server == Server::Pn);
                    sink(WaEvent::StatusViewed {
                        ids: r
                            .message_ids
                            .iter()
                            .take(512)
                            .map(|i| i.to_string())
                            .collect(),
                        who: jid_text(pn.unwrap_or(&src.sender)),
                        at: r.timestamp.as_secs(),
                    });
                }
                return;
            }
            if src.is_from_me || matches!(src.chat.server, Server::Broadcast | Server::Newsletter) {
                return;
            }
            sink(WaEvent::Receipt {
                chat: jid_text(&src.chat),
                chat_alt: (!src.is_group)
                    .then(|| src.sender_alt.as_ref().map(jid_text))
                    .flatten(),
                // Pelo número quando vem junto: a mesma pessoa conta uma vez
                // (R52).
                from: src.is_group.then(|| {
                    let pn = src.sender_alt.as_ref().filter(|a| a.server == Server::Pn);
                    jid_text(pn.unwrap_or(&src.sender))
                }),
                ids: r
                    .message_ids
                    .iter()
                    .take(512)
                    .map(|i| i.to_string())
                    .collect(),
                status,
            });
        }
        Event::ChatPresence(u) => {
            let src = &u.source;
            if src.is_from_me || matches!(src.chat.server, Server::Broadcast | Server::Newsletter) {
                return;
            }
            sink(WaEvent::Typing {
                chat: jid_text(&src.chat),
                sender: jid_text(&src.sender),
                state: match u.state {
                    ChatActivity::Typing => Activity::Typing,
                    ChatActivity::RecordingAudio => Activity::Recording,
                    _ => Activity::Idle,
                },
            });
        }
        Event::Presence(p) => sink(WaEvent::Presence {
            jid: jid_text(&p.from),
            online: matches!(p.status, PresenceStatus::Available),
            last_seen: p.last_seen.map(|t| t.as_secs()).filter(|t| *t > 0),
        }),
        Event::GroupUpdate(u) => {
            let mut name = None;
            let mut ephemeral = None;
            let mut members = false;
            match u.action.as_ref() {
                GroupNotificationAction::Subject { subject, .. } => {
                    name = Some(subject.chars().take(100).collect());
                }
                GroupNotificationAction::Ephemeral { expiration, .. } => {
                    ephemeral = Some(*expiration);
                }
                GroupNotificationAction::Add { .. } | GroupNotificationAction::Remove { .. } => {
                    members = true;
                }
                _ => {}
            }
            sink(WaEvent::Group {
                chat: jid_text(&u.group_jid),
                name,
                ephemeral,
                members,
            });
        }
        _ => {}
    }
}

impl Session {
    /// Abre a sessão e começa a conectar (vinculando, se ainda não tem
    /// chaves). Precisa rodar dentro do runtime Tokio.
    pub async fn start(opts: Options, sink: Sink) -> Result<Arc<Session>, String> {
        std::fs::create_dir_all(&opts.dir).map_err(|e| e.to_string())?;
        let db = opts.dir.join(DB_FILE);
        let db = db.to_str().ok_or("caminho da sessão inválido")?;
        let store = SqliteStore::open(db).await.map_err(|e| e.to_string())?;
        let per_chat = opts.history_per_chat;
        let events = sink.clone();
        let calls = call::Calls::default();
        let book = calls.clone();
        let http = ReqwestHttp::new()?;
        let mut builder = Bot::builder()
            .with_backend(store)
            .with_transport_factory(TokioWebSocketTransportFactory::new())
            .with_http_client(http.clone())
            .with_runtime(TokioRuntime)
            // Aparece como "Papeo" nos aparelhos conectados.
            .with_device_props(
                DevicePropsOverride::new()
                    .with_os("Papeo")
                    .with_platform_type(wa::device_props::PlatformType::DESKTOP),
            )
            // Nunca "disponível" sozinho: o celular continua notificando.
            .with_presence_policy(PresencePolicy::Manual)
            .on_event(move |event, _client| {
                if !call::on_call(&event, &book, &events) {
                    translate(&event, per_chat, &events);
                }
                async {}
            });
        if let Some(phone) = opts.pair_phone {
            builder = builder.with_pair_code(PairCodeOptions {
                phone_number: phone,
                ..Default::default()
            });
        }
        let bot = builder.build().await.map_err(|e| e.to_string())?;
        let client = bot.client();
        let handle = bot.spawn();
        Ok(Arc::new(Session {
            client,
            http,
            handle: Mutex::new(Some(handle)),
            calls,
            sink,
        }))
    }

    /// Cliente da biblioteca (para os recursos da etapa 3).
    pub fn client(&self) -> &Arc<Client> {
        &self.client
    }

    /// Já tem chaves de uma conta vinculada.
    pub async fn is_linked(&self) -> bool {
        self.client.is_logged_in()
    }

    /// Envia texto; devolve o id da mensagem.
    pub async fn send_text(&self, chat: &str, text: &str) -> Result<String, String> {
        self.send_text_quoted(chat, text, None, &[], None).await
    }

    /// Envia texto citando uma mensagem (R21), com menções (R43) e o prazo
    /// das temporárias da conversa (R50).
    pub async fn send_text_quoted(
        &self,
        chat: &str,
        text: &str,
        quote: Option<&QuoteRef>,
        mentions: &[String],
        ephemeral: Option<u32>,
    ) -> Result<String, String> {
        let jid = chat_jid(chat)?;
        let mut ctx = match quote {
            Some(q) => Some(self.quote_context(&jid, q)?),
            None => None,
        };
        if !mentions.is_empty() {
            ctx.get_or_insert_with(wa::ContextInfo::default)
                .mentioned_jid = mentions.to_vec();
        }
        let message = match ctx {
            Some(ctx) => wa::Message::text_with_context(text, ctx),
            None => wa::Message::text(text),
        };
        let sent = self.deliver(jid, message, ephemeral).await?;
        Ok(sent.message_id.to_string())
    }

    /// Envia com o prazo das temporárias, quando ligadas (R50).
    async fn deliver(
        &self,
        jid: Jid,
        message: wa::Message,
        ephemeral: Option<u32>,
    ) -> Result<whatsapp_rust::SendResult, String> {
        let mut request = SendRequest::new(&jid, message);
        if let Some(secs) = ephemeral.filter(|s| *s > 0) {
            request = request.with_options(SendOptions::default().with_ephemeral_expiration(secs));
        }
        self.client.send(request).await.map_err(|e| e.to_string())
    }

    /// Avisa "digitando", "gravando áudio" ou que parou (R42).
    pub async fn typing(&self, chat: &str, state: Activity) -> Result<(), String> {
        let jid = chat_jid(chat)?;
        let activity = match state {
            Activity::Typing => ChatActivity::Typing,
            Activity::Recording => ChatActivity::RecordingAudio,
            Activity::Idle => ChatActivity::Idle,
        };
        self.client
            .chatstate()
            .send(&jid, activity)
            .await
            .map_err(|e| e.to_string())
    }

    /// Disponível (conversa aberta e à vista no leitor) ou não (R2, R42).
    pub async fn set_active(&self, active: bool) -> Result<(), String> {
        let presence = self.client.presence();
        let done = if active {
            presence.set_available().await
        } else {
            presence.set_unavailable().await
        };
        done.map_err(|e| e.to_string())
    }

    /// Pede ao WhatsApp a presença de um contato (R42).
    pub async fn watch_presence(&self, chat: &str) -> Result<(), String> {
        let jid = chat_jid(chat)?;
        if jid.server == Server::Group {
            return Ok(());
        }
        self.client
            .presence()
            .subscribe(jid)
            .await
            .map_err(|e| e.to_string())
    }

    /// Quem criou a enquete, para endereçar o voto: quem enviou (como
    /// veio) ou a própria conta, no endereço que a conversa usa.
    fn poll_creator(&self, chat: &Jid, creator: &str) -> Result<Jid, String> {
        if !creator.is_empty() {
            return creator.parse().map_err(|_| "criador inválido".to_owned());
        }
        let lid = self.client.lid().map(|j| j.to_non_ad());
        let own = if chat.is_lid() || chat.server == Server::Group {
            lid.or_else(|| self.me())
        } else {
            self.me()
        };
        own.ok_or_else(|| "conta sem número".to_owned())
    }

    /// Vota (ou troca o voto) numa enquete guardada (R44). `creator`: quem
    /// a criou como veio (vazio = a própria conta).
    pub async fn poll_vote(
        &self,
        key: &MsgKey<'_>,
        creator: &str,
        secret: &[u8],
        options: &[String],
    ) -> Result<(), String> {
        let jid = chat_jid(key.chat)?;
        let author = author_of(key.sender, key.from_me)?;
        let target = msg_ref(&jid, author.as_ref(), key.id, key.from_me)?;
        let creator = self.poll_creator(&jid, creator)?;
        let secret = MessageSecret::try_from(secret).map_err(|e| e.to_string())?;
        let poll = PollRef::new(target, &creator, &secret).map_err(|e| e.to_string())?;
        self.client
            .polls()
            .vote(&poll, options)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Abre um voto recebido (R44): os hashes das opções marcadas.
    #[allow(clippy::too_many_arguments)]
    pub async fn open_vote(
        &self,
        chat: &str,
        poll_id: &str,
        creator: &str,
        secret: &[u8],
        voter: &str,
        enc_payload: &[u8],
        enc_iv: &[u8],
    ) -> Result<Vec<Vec<u8>>, String> {
        let jid = chat_jid(chat)?;
        let creator = self.poll_creator(&jid, creator)?;
        let voter: Jid = voter.parse().map_err(|_| "votante inválido".to_owned())?;
        self.client
            .polls()
            .decrypt_vote_raw(
                PollVoteCiphertext {
                    enc_payload,
                    enc_iv,
                },
                secret,
                poll_id,
                &creator,
                &voter,
            )
            .await
            .map_err(|e| e.to_string())
    }

    /// Recado do contato, participantes do grupo e bloqueio (R49).
    pub async fn chat_info(&self, chat: &str) -> Result<ChatInfo, String> {
        let jid = chat_jid(chat)?;
        if jid.server == Server::Group {
            let meta = self
                .client
                .groups()
                .fetch_metadata(&jid)
                .await
                .map_err(|e| e.to_string())?;
            let me = self.me();
            let my_lid = self.client.lid().map(|j| j.to_non_ad());
            let participants: Vec<Participant> = meta
                .participants
                .iter()
                .take(1024)
                .map(|p| {
                    let pn = p
                        .phone_number
                        .clone()
                        .or_else(|| (p.jid.server == Server::Pn).then(|| p.jid.clone()));
                    let mine = {
                        let jid = p.jid.to_non_ad();
                        Some(&jid) == me.as_ref()
                            || Some(&jid) == my_lid.as_ref()
                            || p.phone_number.as_ref().map(|j| j.to_non_ad()) == me
                    };
                    Participant {
                        jid: jid_text(&p.jid),
                        phone: pn.map(|j| format!("+{}", j.user)),
                        admin: matches!(
                            p.participant_type,
                            ParticipantType::Admin | ParticipantType::SuperAdmin
                        ),
                        owner: p.participant_type == ParticipantType::SuperAdmin,
                        me: mine,
                    }
                })
                .collect();
            let mine = participants.iter().find(|p| p.me);
            let member = mine.is_some();
            let admin = mine.is_some_and(|p| p.admin);
            let size = meta
                .participant_count
                .unwrap_or(meta.participants.len() as u32)
                .max(meta.participants.len() as u32);
            return Ok(ChatInfo {
                about: meta.description.filter(|d| !d.trim().is_empty()),
                participants,
                blocked: None,
                member: Some(member),
                group: Some(GroupSettings {
                    announce: meta.is_announcement,
                    locked: meta.is_locked,
                    approval: meta.membership_approval,
                    admin,
                    size,
                    ephemeral: meta.ephemeral.and_then(|e| e.expiration).unwrap_or(0),
                }),
            });
        }
        let about = self
            .client
            .contacts()
            .get_user_info(std::slice::from_ref(&jid))
            .await
            .ok()
            .and_then(|mut m| m.remove(&jid))
            .and_then(|u| u.status)
            .filter(|s| !s.trim().is_empty());
        let blocked = self.client.blocking().is_blocked(&jid).await.ok();
        Ok(ChatInfo {
            about,
            participants: Vec::new(),
            blocked,
            member: None,
            group: None,
        })
    }

    /// Bloqueia ou desbloqueia o contato (R49).
    pub async fn block(&self, chat: &str, on: bool) -> Result<(), String> {
        let jid = chat_jid(chat)?;
        if jid.server == Server::Group {
            return Err("grupo não se bloqueia".to_owned());
        }
        let blocking = self.client.blocking();
        let done = if on {
            blocking.block(&jid).await
        } else {
            blocking.unblock(&jid).await
        };
        done.map_err(|e| e.to_string())
    }

    /// Sai do grupo (R49).
    pub async fn leave_group(&self, chat: &str) -> Result<(), String> {
        let jid = chat_jid(chat)?;
        if jid.server != Server::Group {
            return Err("não é grupo".to_owned());
        }
        self.client
            .groups()
            .leave(jid)
            .await
            .map_err(|e| e.to_string())
    }

    /// Cria uma enquete na conversa (R51).
    pub async fn create_poll(
        &self,
        chat: &str,
        question: &str,
        options: &[String],
        multi: bool,
    ) -> Result<CreatedPoll, String> {
        let jid = chat_jid(chat)?;
        let selectable = if multi { options.len() as u32 } else { 1 };
        let created = self
            .client
            .polls()
            .create(jid, question, options, selectable)
            .await
            .map_err(|e| e.to_string())?;
        let (sent, creator, secret) = created.into_parts();
        Ok(CreatedPoll {
            id: sent.message_id.to_string(),
            creator: creator.to_non_ad_string(),
            secret: secret.as_bytes().to_vec(),
        })
    }

    /// Meu perfil (R53): nome, recado e número.
    pub async fn profile(&self) -> Profile {
        let me = self.me();
        let about = match &me {
            Some(jid) => self
                .client
                .contacts()
                .get_user_info(std::slice::from_ref(jid))
                .await
                .ok()
                .and_then(|mut m| m.remove(jid))
                .and_then(|u| u.status)
                .filter(|s| !s.trim().is_empty()),
            None => None,
        };
        Profile {
            name: self.client.push_name(),
            about,
            phone: me.as_ref().map(|j| format!("+{}", j.user)),
            jid: me.as_ref().map(jid_text),
        }
    }

    /// Muda o nome do perfil (R53). A biblioteca manda uma presença com o
    /// nome; quem chama decide se volta a "indisponível" (R2).
    pub async fn set_push_name(&self, name: &str) -> Result<(), String> {
        self.client
            .profile()
            .set_push_name(name)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Muda o recado (R53).
    pub async fn set_about(&self, text: &str) -> Result<(), String> {
        self.client
            .profile()
            .set_status_text(text)
            .await
            .map_err(|e| e.to_string())
    }

    /// Foto do perfil (`chat` vazio) ou do grupo (R53, R55); sem bytes, tira.
    pub async fn set_photo(&self, chat: Option<&str>, jpeg: Option<Vec<u8>>) -> Result<(), String> {
        match (chat, jpeg) {
            (None, Some(bytes)) => self
                .client
                .profile()
                .set_profile_picture(bytes)
                .await
                .map(|_| ())
                .map_err(|e| e.to_string()),
            (None, None) => self
                .client
                .profile()
                .remove_profile_picture()
                .await
                .map(|_| ())
                .map_err(|e| e.to_string()),
            (Some(chat), jpeg) => {
                let jid = group_jid(chat)?;
                let groups = self.client.groups();
                let done = match jpeg {
                    Some(bytes) => groups.set_profile_picture(jid, bytes).await.map(|_| ()),
                    None => groups.remove_profile_picture(jid).await.map(|_| ()),
                };
                done.map_err(|e| e.to_string())
            }
        }
    }

    /// Muda os dados de uma conversa (R55).
    pub async fn chat_set(&self, chat: &str, setting: ChatSetting) -> Result<(), String> {
        let jid = chat_jid(chat)?;
        if let ChatSetting::Ephemeral(secs) = setting {
            if jid.server != Server::Group {
                return self
                    .client
                    .set_chat_disappearing_timer(jid, secs)
                    .await
                    .map(|_| ())
                    .map_err(|e| e.to_string());
            }
        }
        let jid = group_jid(chat)?;
        let groups = self.client.groups();
        let done = match setting {
            ChatSetting::Subject(name) => {
                let name = GroupSubject::new(name).map_err(|e| e.to_string())?;
                groups.set_subject(jid, name).await
            }
            ChatSetting::Description(text) => {
                let text = if text.trim().is_empty() {
                    None
                } else {
                    Some(GroupDescription::new(text).map_err(|e| e.to_string())?)
                };
                groups
                    .set_description(jid, text, PreviousDescription::Resolve)
                    .await
            }
            ChatSetting::Announce(on) => groups.set_announce(jid, on).await,
            ChatSetting::Locked(on) => groups.set_locked(jid, on).await,
            ChatSetting::Approval(on) => {
                let mode = if on {
                    MembershipApprovalMode::On
                } else {
                    MembershipApprovalMode::Off
                };
                groups.set_membership_approval(jid, mode).await
            }
            ChatSetting::Ephemeral(secs) => groups.set_ephemeral(jid, secs).await,
            ChatSetting::RemovePhoto => groups.remove_profile_picture(jid).await.map(|_| ()),
        };
        done.map_err(|e| e.to_string())
    }

    /// Cria um grupo (R54).
    pub async fn create_group(&self, name: &str, members: &[String]) -> Result<NewGroup, String> {
        GroupSubject::new(name).map_err(|e| e.to_string())?;
        let members = people(members)?;
        let options = GroupCreateOptions::builder()
            .subject(name)
            .participants(
                members
                    .iter()
                    .cloned()
                    .map(GroupParticipantOptions::new)
                    .collect(),
            )
            .build();
        let created: whatsapp_rust::features::CreateGroupResult = self
            .client
            .groups()
            .create_group(options)
            .await
            .map_err(|e| e.to_string())?;
        let chat = created.metadata.id.clone();
        // A resposta de criar lista também quem a privacidade barrou (com
        // `error`, que a biblioteca não lê); quem entrou vem da consulta.
        let Ok(meta) = self.client.groups().fetch_metadata(&chat).await else {
            return Ok(NewGroup {
                chat: jid_text(&chat),
                failed: Vec::new(),
                size: None,
            });
        };
        let size = meta
            .participant_count
            .unwrap_or(meta.participants.len() as u32)
            .max(meta.participants.len() as u32);
        // Quem pediu e não entrou.
        let inside: Vec<Jid> = meta
            .participants
            .iter()
            .flat_map(|p| {
                [
                    Some(p.jid.to_non_ad()),
                    p.phone_number.as_ref().map(Jid::to_non_ad),
                    p.lid.as_ref().map(Jid::to_non_ad),
                ]
            })
            .flatten()
            .collect();
        let failed = members
            .iter()
            .filter(|m| !inside.contains(m))
            .map(|m| MemberFailure {
                jid: jid_text(m),
                code: String::new(),
            })
            .collect();
        Ok(NewGroup {
            chat: jid_text(&chat),
            failed,
            size: Some(size),
        })
    }

    /// Adiciona, remove, promove, rebaixa, aprova ou recusa participantes
    /// (R56, R58); devolve quem falhou.
    pub async fn group_members(
        &self,
        chat: &str,
        op: MemberOp,
        members: &[String],
    ) -> Result<Vec<MemberFailure>, String> {
        let jid = group_jid(chat)?;
        let members = people(members)?;
        let members = members.as_slice();
        let groups = self.client.groups();
        let done = match op {
            MemberOp::Add => groups.add_participants(jid, members).await,
            MemberOp::Remove => groups.remove_participants(jid, members).await,
            MemberOp::Promote => groups.promote_participants(jid, members).await,
            MemberOp::Demote => groups.demote_participants(jid, members).await,
            MemberOp::Approve => groups.approve_membership_requests(jid, members).await,
            MemberOp::Reject => groups.reject_membership_requests(jid, members).await,
        };
        done.map(failures).map_err(|e| e.to_string())
    }

    /// Link de convite (R57); `reset` troca o código.
    pub async fn invite_link(&self, chat: &str, reset: bool) -> Result<String, String> {
        let jid = group_jid(chat)?;
        let got = self
            .client
            .groups()
            .get_invite_link(jid, reset)
            .await
            .map_err(|e| e.to_string())?;
        let code = invite_code(&got).ok_or("link de convite inválido")?;
        Ok(format!("https://chat.whatsapp.com/{code}"))
    }

    /// Pedidos para entrar (R58).
    pub async fn join_requests(&self, chat: &str) -> Result<Vec<JoinRequest>, String> {
        let jid = group_jid(chat)?;
        let list = self
            .client
            .groups()
            .get_membership_requests(jid)
            .await
            .map_err(|e| e.to_string())?;
        Ok(list
            .into_iter()
            .take(1024)
            .map(|r| JoinRequest {
                jid: jid_text(&r.jid),
                at: r.request_time,
            })
            .collect())
    }

    /// Prévia do grupo pelo link (R57).
    pub async fn group_preview(&self, code: &str) -> Result<GroupPreview, String> {
        let meta = self
            .client
            .groups()
            .get_invite_info(code)
            .await
            .map_err(|e| e.to_string())?;
        Ok(GroupPreview {
            name: meta
                .subject
                .map(|s| s.chars().take(100).collect())
                .unwrap_or_default(),
            description: meta
                .description
                .filter(|d| !d.trim().is_empty())
                .map(|d| d.chars().take(2048).collect()),
            size: meta.participant_count.or_else(|| {
                (!meta.participants.is_empty()).then_some(meta.participants.len() as u32)
            }),
            approval: meta.membership_approval,
        })
    }

    /// Entra no grupo pelo link (R57): o grupo e se ficou esperando
    /// aprovação.
    pub async fn join_group(&self, code: &str) -> Result<(String, bool), String> {
        let joined = self
            .client
            .groups()
            .join_with_invite_code(code)
            .await
            .map_err(|e| e.to_string())?;
        let pending = matches!(joined, JoinGroupResult::PendingApproval(_));
        Ok((jid_text(joined.group_jid()), pending))
    }

    /// Tamanho do grupo (R52), com a própria conta.
    pub async fn group_size(&self, chat: &str) -> Result<u32, String> {
        let jid = group_jid(chat)?;
        let meta = self
            .client
            .groups()
            .fetch_metadata(&jid)
            .await
            .map_err(|e| e.to_string())?;
        Ok(meta
            .participant_count
            .unwrap_or(meta.participants.len() as u32)
            .max(meta.participants.len() as u32))
    }

    /// Contexto da citação: a citada guardada (mídia) ou o texto dela.
    fn quote_context(&self, chat: &Jid, q: &QuoteRef) -> Result<wa::ContextInfo, String> {
        let quoted = match &q.message {
            Some(raw) => wa::Message::decode_from_slice(raw)
                .map_err(|_| "mensagem citada ilegível".to_owned())?
                .get_base_message()
                .clone(),
            None => wa::Message::text(q.text.clone()),
        };
        let sender: Jid = if q.sender.is_empty() {
            self.me().ok_or("conta sem número")?
        } else {
            q.sender
                .parse()
                .map_err(|_| "remetente inválido".to_owned())?
        };
        Ok(build_quote_context_with_info(
            q.id.clone(),
            &sender,
            chat,
            chat,
            &quoted,
        ))
    }

    /// O número da própria conta, sem aparelho.
    fn me(&self) -> Option<Jid> {
        self.client
            .pn()
            .and_then(|j| j.to_non_ad_string().parse().ok())
    }

    /// Envia uma foto ou um documento (R20), citando ou não.
    pub async fn send_file(
        &self,
        chat: &str,
        file: Outgoing,
        quote: Option<&QuoteRef>,
        ephemeral: Option<u32>,
    ) -> Result<Sent, String> {
        let jid = chat_jid(chat)?;
        let media_type = if file.voice.is_some() {
            MediaType::Audio
        } else if file.photo {
            MediaType::Image
        } else {
            MediaType::Document
        };
        let up = self
            .client
            .upload(file.bytes, media_type, UploadOptions::new())
            .await
            .map_err(|e| e.to_string())?;
        let caption = (!file.caption.trim().is_empty()).then(|| file.caption.clone());
        let mut message = wa::Message::default();
        if let Some(seconds) = file.voice {
            let mut x = wa::message::AudioMessage::default();
            x.url = Some(up.url);
            x.direct_path = Some(up.direct_path);
            x.media_key = Some(up.media_key.to_vec());
            x.file_enc_sha256 = Some(up.file_enc_sha256.to_vec());
            x.file_sha256 = Some(up.file_sha256.to_vec());
            x.file_length = Some(up.file_length);
            x.media_key_timestamp = Some(up.media_key_timestamp);
            x.mimetype = Some(file.mime);
            x.seconds = Some(seconds);
            x.ptt = Some(true);
            message.audio_message = MessageField::some(x);
        } else if file.photo {
            let mut x = wa::message::ImageMessage::default();
            x.url = Some(up.url);
            x.direct_path = Some(up.direct_path);
            x.media_key = Some(up.media_key.to_vec());
            x.file_enc_sha256 = Some(up.file_enc_sha256.to_vec());
            x.file_sha256 = Some(up.file_sha256.to_vec());
            x.file_length = Some(up.file_length);
            x.media_key_timestamp = Some(up.media_key_timestamp);
            x.mimetype = Some(file.mime);
            x.caption = caption;
            message.image_message = MessageField::some(x);
        } else {
            let mut x = wa::message::DocumentMessage::default();
            x.url = Some(up.url);
            x.direct_path = Some(up.direct_path);
            x.media_key = Some(up.media_key.to_vec());
            x.file_enc_sha256 = Some(up.file_enc_sha256.to_vec());
            x.file_sha256 = Some(up.file_sha256.to_vec());
            x.file_length = Some(up.file_length);
            x.media_key_timestamp = Some(up.media_key_timestamp);
            x.mimetype = Some(file.mime);
            x.title = Some(file.file_name.clone());
            x.file_name = Some(file.file_name);
            x.caption = caption;
            message.document_message = MessageField::some(x);
        }
        if let Some(q) = quote {
            message.set_context_info(self.quote_context(&jid, q)?);
        }
        let encoded = message.encode_to_vec();
        let sent = self.deliver(jid, message, ephemeral).await?;
        Ok(Sent {
            id: sent.message_id.to_string(),
            message: encoded,
        })
    }

    /// Baixa e decifra a mídia de uma mensagem guardada (até `max` bytes).
    pub async fn download(&self, target: &MediaTarget<'_>, max: u64) -> Result<Downloaded, String> {
        let message = wa::Message::decode_from_slice(target.raw)
            .map_err(|_| "mensagem ilegível".to_owned())?
            .into_base_message();
        let first = match self.fetch(&message, max).await {
            Ok(bytes) => {
                return Ok(Downloaded {
                    bytes,
                    updated: None,
                })
            }
            Err(e) => e,
        };
        // Expirou no servidor (ou o caminho não vale mais): pede ao celular
        // de quem mandou para enviar de novo, como o WhatsApp Web.
        let Some(key) = media_key(&message) else {
            return Err(first);
        };
        let jid = chat_jid(target.chat)?;
        let author = author_of(target.sender, target.from_me).unwrap_or(None);
        let request = MediaReuploadRequest {
            target: msg_ref(&jid, author.as_ref(), target.id, target.from_me)?,
            media_key: &key,
        };
        let Ok(MediaRetryResult::Success { direct_path, .. }) =
            self.client.media_reupload().request(&request).await
        else {
            return Err(first);
        };
        let mut message = message;
        set_direct_path(&mut message, direct_path);
        let bytes = self.fetch(&message, max).await?;
        Ok(Downloaded {
            bytes,
            updated: Some(message.encode_to_vec()),
        })
    }

    async fn fetch(&self, m: &wa::Message, max: u64) -> Result<Vec<u8>, String> {
        let document = m.document_message.as_option().or_else(|| {
            m.document_with_caption_message
                .as_option()
                .and_then(|f| f.message.as_option())
                .and_then(|inner| inner.document_message.as_option())
        });
        // Cifrado: o tamanho no fio passa um pouco do conteúdo.
        let limits = DownloadLimits::new(max + 64 * 1024, max);
        let result = if let Some(x) = m.image_message.as_option() {
            self.client.download(x, limits).await
        } else if let Some(x) = m.video_message.as_option().or(m.ptv_message.as_option()) {
            self.client.download(x, limits).await
        } else if let Some(x) = m.audio_message.as_option() {
            self.client.download(x, limits).await
        } else if let Some(x) = document {
            self.client.download(x, limits).await
        } else if let Some(x) = m.sticker_message.as_option() {
            self.client.download(x, limits).await
        } else {
            return Err("mensagem sem mídia".into());
        };
        result.map_err(|e| e.to_string())
    }

    /// Reage a uma mensagem (R21); `emoji` vazio tira a reação. `sender`:
    /// quem enviou a mensagem em grupo (vazio na própria ou fora de grupo).
    pub async fn react(
        &self,
        chat: &str,
        id: &str,
        sender: &str,
        from_me: bool,
        emoji: &str,
    ) -> Result<(), String> {
        let jid = chat_jid(chat)?;
        let author = author_of(sender, from_me)?;
        let target = msg_ref(&jid, author.as_ref(), id, from_me)?;
        self.client
            .send_reaction(&target, emoji)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Organiza a conversa (R26–R31). `last` (a última mensagem guardada)
    /// deixa o celular resolver o conflito entre aparelhos.
    pub async fn chat_op(
        &self,
        chat: &str,
        op: ChatOp,
        last: Option<&MsgKey<'_>>,
    ) -> Result<(), String> {
        let jid = chat_jid(chat)?;
        let range = match last {
            Some(k) => {
                let author = author_of(k.sender, k.from_me)?;
                let r = msg_ref(&jid, author.as_ref(), k.id, k.from_me)?;
                Some(message_range(k.ts, None, [(r, k.ts)]))
            }
            None => None,
        };
        let a = self.client.chat_actions();
        let done = match op {
            ChatOp::Archive(true) => a.archive_chat(&jid, range).await,
            ChatOp::Archive(false) => a.unarchive_chat(&jid, range).await,
            ChatOp::Pin(true) => a.pin_chat(&jid).await,
            ChatOp::Pin(false) => a.unpin_chat(&jid).await,
            ChatOp::Lock(true) => a.lock_chat(&jid).await,
            ChatOp::Lock(false) => a.unlock_chat(&jid).await,
            ChatOp::Read(read) => a.mark_chat_as_read(&jid, read, range).await,
            ChatOp::Mute(None) => a.unmute_chat(&jid).await,
            ChatOp::Mute(Some(i64::MAX)) => a.mute_chat(&jid).await,
            ChatOp::Mute(Some(until)) => a.mute_chat_until(&jid, until.saturating_mul(1000)).await,
            ChatOp::Delete => a.delete_chat(&jid, true, range).await,
            ChatOp::Clear => {
                a.clear_chat_with_options(&jid, ClearChatOptions::default(), range)
                    .await
            }
        };
        done.map_err(|e| e.to_string())
    }

    /// Troca o texto de uma mensagem própria (R32).
    pub async fn edit_text(&self, key: &MsgKey<'_>, text: &str) -> Result<(), String> {
        let jid = chat_jid(key.chat)?;
        let target = msg_ref(&jid, None, key.id, true)?;
        self.client
            .edit_message(EditRequest::new(target, wa::Message::text(text)))
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Apaga para todos uma mensagem própria (R33).
    pub async fn revoke(&self, key: &MsgKey<'_>) -> Result<(), String> {
        let jid = chat_jid(key.chat)?;
        let target = msg_ref(&jid, None, key.id, true)?;
        self.client
            .revoke_message(&target)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Apaga só para mim (R33), em todos os aparelhos da conta.
    pub async fn delete_for_me(&self, key: &MsgKey<'_>) -> Result<(), String> {
        let jid = chat_jid(key.chat)?;
        let author = author_of(key.sender, key.from_me)?;
        let target = msg_ref(&jid, author.as_ref(), key.id, key.from_me)?;
        self.client
            .chat_actions()
            .delete_message_for_me(&target, true, Some(key.ts))
            .await
            .map_err(|e| e.to_string())
    }

    /// Favorita ou não (R35).
    pub async fn star(&self, key: &MsgKey<'_>, starred: bool) -> Result<(), String> {
        let jid = chat_jid(key.chat)?;
        let author = author_of(key.sender, key.from_me)?;
        let target = msg_ref(&jid, author.as_ref(), key.id, key.from_me)?;
        let a = self.client.chat_actions();
        let done = if starred {
            a.star_message(&target).await
        } else {
            a.unstar_message(&target).await
        };
        done.map_err(|e| e.to_string())
    }

    /// Pede ao celular as `count` mensagens anteriores a `before` (spec 54,
    /// R1). A resposta chega depois, como histórico sob demanda
    /// (`History.on_demand`); celular desligado não responde.
    pub async fn fetch_older(&self, before: &MsgKey<'_>, count: i32) -> Result<(), String> {
        let jid = chat_jid(before.chat)?;
        self.client
            .fetch_message_history(
                &jid,
                before.id,
                before.from_me,
                before.ts.saturating_mul(1000),
                count,
            )
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Encaminha (R34): a mídia guardada vai do mesmo arquivo do servidor,
    /// sem enviar de novo; texto vai como texto. Marca "Encaminhada".
    pub async fn forward(
        &self,
        to: &str,
        raw: Option<&[u8]>,
        text: &str,
        ephemeral: Option<u32>,
    ) -> Result<Sent, String> {
        let jid = chat_jid(to)?;
        let original = match raw {
            Some(bytes) => wa::Message::decode_from_slice(bytes)
                .map_err(|_| "mensagem ilegível".to_owned())?
                .into_base_message(),
            None => wa::Message::text(text),
        };
        let message = original.prepare_for_forward();
        let encoded = message.encode_to_vec();
        let sent = self.deliver(jid, message, ephemeral).await?;
        Ok(Sent {
            id: sent.message_id.to_string(),
            message: encoded,
        })
    }

    /// Endereço da conversa de um número (só dígitos), se tem WhatsApp
    /// (R38).
    pub async fn on_whatsapp(&self, digits: &str) -> Result<Option<String>, String> {
        let jid = Jid::pn(digits);
        let found = self
            .client
            .contacts()
            .is_on_whatsapp(&[jid])
            .await
            .map_err(|e| e.to_string())?;
        Ok(found
            .into_iter()
            .find(|r| r.is_registered)
            .map(|r| jid_text(r.pn_jid.as_ref().unwrap_or(&r.jid))))
    }

    /// Nomes dos grupos de que a conta participa: `(jid, nome)` (R22).
    pub async fn group_names(&self) -> Result<Vec<GroupBrief>, String> {
        let list = self
            .client
            .groups()
            .list_participating()
            .await
            .map_err(|e| e.to_string())?;
        Ok(list
            .into_iter()
            .map(|g| GroupBrief {
                chat: jid_text(&g.id),
                name: g.subject.filter(|s| !s.trim().is_empty()),
                size: g.participant_count.filter(|n| *n > 0),
            })
            .collect())
    }

    /// Prévia da foto de perfil de um contato ou grupo (R24): os bytes, ou
    /// `None` sem foto (ou sem permissão de ver).
    pub async fn picture(&self, chat: &str) -> Result<Option<Vec<u8>>, String> {
        let jid = chat_jid(chat)?;
        let target = if jid.server == Server::Group {
            ProfilePictureTarget::Group(&jid)
        } else {
            ProfilePictureTarget::Contact(&jid)
        };
        let lookup = self
            .client
            .pictures()
            .lookup(ProfilePictureRequest::new(
                target,
                ProfilePictureType::Preview,
            ))
            .await
            .map_err(|e| e.to_string())?;
        match lookup {
            ProfilePictureLookup::Found(p) => {
                self.http.get_small(&p.url, PICTURE_MAX).await.map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Confirma a leitura de mensagens de outras pessoas (`(id, quem
    /// enviou)`; quem enviou só em grupo). O WhatsApp aplica a configuração
    /// de confirmação de leitura da conta.
    pub async fn mark_read(&self, chat: &str, ids: &[(String, String)]) -> Result<(), String> {
        let jid = chat_jid(chat)?;
        // Em grupo, uma confirmação por participante.
        let mut by_sender: Vec<(Option<Jid>, Vec<&str>)> = Vec::new();
        for (id, sender) in ids {
            let who = if sender.is_empty() {
                None
            } else {
                Some(
                    sender
                        .parse::<Jid>()
                        .map_err(|_| "remetente inválido".to_owned())?,
                )
            };
            match by_sender.iter_mut().find(|(s, _)| *s == who) {
                Some((_, list)) => list.push(id),
                None => by_sender.push((who, vec![id])),
            }
        }
        for (who, list) in by_sender {
            self.client
                .mark_as_read(&jid, who.as_ref(), &list)
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Desvincula no WhatsApp (melhor esforço) e encerra.
    pub async fn logout(&self) {
        let _ = self.client.logout().await;
        self.stop().await;
    }

    /// Encerra a conexão (as chaves ficam).
    pub async fn stop(&self) {
        let handle = self.handle.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(h) = handle {
            let _ = h.shutdown().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_codes_and_people() {
        let code = Some("AbCd3fGh12".to_owned());
        assert_eq!(invite_code("https://chat.whatsapp.com/AbCd3fGh12"), code);
        assert_eq!(
            invite_code(" chat.whatsapp.com/invite/AbCd3fGh12/?x=1 "),
            code
        );
        assert_eq!(invite_code("AbCd3fGh12#frag"), code);
        assert_eq!(
            invite_code("HTTPS://www.Chat.WhatsApp.com/AbCd3fGh12"),
            code,
            "endereço em qualquer caixa"
        );
        assert_eq!(
            invite_code("https://chat.whatsapp.com/abcd3fgh12").as_deref(),
            Some("abcd3fgh12"),
            "o código fica como veio"
        );
        assert_eq!(invite_code("https://chat.whatsapp.com/../etc"), None);
        assert_eq!(invite_code("abc"), None);
        assert_eq!(invite_code("https://evil.example/AbCd3fGh12"), None);

        let pn = person_jid("5511987654321@s.whatsapp.net").unwrap();
        assert_eq!(pn.to_string(), "5511987654321@s.whatsapp.net");
        assert!(person_jid("123456789012345@lid").is_some());
        assert!(person_jid("120363000000000001@g.us").is_none(), "grupo não");
        assert!(person_jid("status@broadcast").is_none());
        assert!(
            person_jid("5511987654321:3@s.whatsapp.net").is_none(),
            "aparelho não"
        );
        assert!(person_jid("12@s.whatsapp.net").is_none(), "curto demais");
        assert!(person_jid("abc").is_none());
    }

    #[test]
    fn phone_numbers() {
        assert_eq!(
            phone_digits("+55 (11) 98765-4321").as_deref(),
            Some("5511987654321")
        );
        assert_eq!(phone_digits("1234567"), None, "curto demais");
        assert_eq!(phone_digits("1234567890123456"), None, "longo demais");
        assert_eq!(phone_digits("55 11 9a"), None, "letra");
    }

    #[test]
    fn chat_addresses() {
        assert!(chat_jid("5511987654321@s.whatsapp.net").is_ok());
        assert!(chat_jid("123456789@lid").is_ok());
        assert!(chat_jid("120363000000000000@g.us").is_ok());
        assert!(chat_jid("status@broadcast").is_err());
        assert!(
            chat_jid("5511987654321:3@s.whatsapp.net").is_err(),
            "aparelho"
        );
        assert!(chat_jid("../x@s.whatsapp.net").is_err());
        assert!(chat_jid("x").is_err());
    }
}
