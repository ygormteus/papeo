//! Eventos que a sessão entrega ao Papeo (spec 52, R1): sem tipos da
//! biblioteca, só o que o leitor usa.

use crate::content::{self, Parsed};
use whatsapp_rust::waproto::protobuf::Message as _;
use whatsapp_rust::waproto::whatsapp as wa;

/// Mensagem (recebida agora ou do histórico).
#[derive(Debug, Clone, PartialEq)]
pub struct Incoming {
    pub id: String,
    /// JID da conversa como veio (`…@s.whatsapp.net`, `…@lid`, `…@g.us`).
    pub chat: String,
    /// O outro endereço da conversa individual (número quando `chat` é LID,
    /// ou o contrário), quando o protocolo informa.
    pub chat_alt: Option<String>,
    /// Quem enviou (em grupo, o participante).
    pub sender: String,
    pub sender_alt: Option<String>,
    /// Nome de exibição de quem enviou (o que a pessoa pôs no WhatsApp).
    pub push_name: String,
    pub from_me: bool,
    pub is_group: bool,
    /// Segundos Unix.
    pub ts: i64,
    pub parsed: Parsed,
    /// A mensagem original codificada, só para mídia (baixar depois).
    pub media: Option<Vec<u8>>,
    /// Votos já abertos que o histórico traz com a enquete (R44): quem
    /// votou (vazio = a própria conta) e os hashes das opções.
    pub votes: Vec<(String, Vec<Vec<u8>>)>,
}

/// Conversa do histórico enviado pelo celular.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HistoryChat {
    pub id: String,
    /// Número e LID da conversa, quando o celular informa os dois.
    pub pn: Option<String>,
    pub lid: Option<String>,
    pub name: Option<String>,
    pub unread: u32,
    pub ts: i64,
    /// Silenciada até (segundos; `i64::MAX` = para sempre).
    pub muted_until: Option<i64>,
    pub archived: bool,
    /// Fixada: instante (segundos).
    pub pinned: Option<i64>,
    pub locked: bool,
    pub marked_unread: bool,
    /// Prazo das mensagens temporárias (segundos), se ligadas (R50).
    pub ephemeral: Option<u32>,
    /// O celular avisou que não tem nada mais antigo (spec 54, R4).
    pub no_more: bool,
    pub messages: Vec<Incoming>,
}

/// Fim do silêncio vindo do WhatsApp (milissegundos ou segundos; 0 ou
/// negativo = para sempre) em segundos.
pub fn mute_until(muted: bool, end: Option<i64>) -> Option<i64> {
    if !muted {
        return None;
    }
    Some(match end {
        Some(t) if t > 100_000_000_000 => t / 1000,
        Some(t) if t > 0 => t,
        _ => i64::MAX,
    })
}

/// Lote do histórico.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct History {
    pub chats: Vec<HistoryChat>,
    /// Resposta a um pedido de mensagens antigas (spec 54): só acrescenta
    /// mensagens, sem mexer nas conversas.
    pub on_demand: bool,
    /// Nomes de exibição: (JID, nome).
    pub push_names: Vec<(String, String)>,
    /// Pares (LID, número).
    pub lid_pn: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WaEvent {
    /// Código para o QR (renovado de tempos em tempos até vincular).
    Qr(String),
    /// Código de 8 letras para vincular pelo número.
    PairCode(String),
    /// Os códigos acabaram sem vincular (a tentativa terminou).
    PairTimeout,
    /// Vinculou; `me` é o JID do número da conta.
    Paired {
        me: String,
    },
    Connected,
    Disconnected,
    /// O celular desvinculou o Papeo (ou a sessão foi recusada): as chaves
    /// não valem mais.
    LoggedOut,
    Message(Box<Incoming>),
    History(Box<History>),
    /// Recibo de leitura de outro aparelho da própria conta: conversa lida.
    ReadElsewhere {
        chat: String,
    },
    /// Nome de exibição de um contato mudou.
    PushName {
        jid: String,
        name: String,
    },
    /// Conversa silenciada (ou não) em outro aparelho.
    Muted {
        chat: String,
        until: Option<i64>,
    },
    /// Arquivada ou desarquivada em outro aparelho (R26).
    Archived {
        chat: String,
        archived: bool,
    },
    /// Fixada (com o instante, segundos) ou desafixada (R27).
    Pinned {
        chat: String,
        at: Option<i64>,
    },
    /// Trancada ou destrancada (R28).
    Locked {
        chat: String,
        locked: bool,
    },
    /// Marcada como lida ou não lida noutro aparelho (R29).
    MarkedRead {
        chat: String,
        read: bool,
    },
    /// Conversa apagada ou limpa noutro aparelho (R31).
    ChatDeleted {
        chat: String,
    },
    ChatCleared {
        chat: String,
    },
    /// Mensagem apagada só para mim noutro aparelho (R33).
    DeletedForMe {
        chat: String,
        id: String,
    },
    /// Mensagem favoritada ou não (R35).
    Starred {
        chat: String,
        id: String,
        starred: bool,
    },
    /// "Manter conversas arquivadas" (R26).
    KeepArchived(bool),
    /// Mensagens minhas entregues, lidas ou ouvidas (R41).
    Receipt {
        chat: String,
        chat_alt: Option<String>,
        /// Em grupo, o participante que recebeu ou leu (R52).
        from: Option<String>,
        ids: Vec<String>,
        status: crate::store::Status,
    },
    /// Alguém digitando, gravando áudio ou parando (R42); `sender` é quem
    /// (em grupo, o participante).
    Typing {
        chat: String,
        sender: String,
        state: Activity,
    },
    /// Online ou não, com o visto por último quando a pessoa permite (R42).
    Presence {
        jid: String,
        online: bool,
        last_seen: Option<i64>,
    },
    /// Grupo mudou (R59): nome novo, prazo das temporárias, entrou ou saiu
    /// gente; qualquer outra mudança vem só com `chat`.
    Group {
        chat: String,
        name: Option<String>,
        ephemeral: Option<u32>,
        members: bool,
    },
    /// Status de um contato, meu publicado pelo celular, ou o autor
    /// apagando um (R60, R62).
    Status(Box<Incoming>),
    /// Alguém viu status meus (R62).
    StatusViewed {
        ids: Vec<String>,
        who: String,
        at: i64,
    },
    /// Contato da agenda chegou ou mudou (`Some`) ou saiu (`None`) (R61).
    /// `full`: parte de uma cópia inteira da agenda (quem não vier nela
    /// saiu).
    Contact {
        jid: String,
        contact: Option<crate::store::Contact>,
        full: bool,
    },
    /// Publicação nova num canal (R63).
    ChannelPost {
        channel: String,
        post: Box<crate::session::ChannelPost>,
    },
    /// Contagens novas de publicações de um canal (R63).
    ChannelCounts {
        channel: String,
        updates: Vec<crate::session::ChannelCounts>,
    },
    /// Chamada recebida (spec 53): tocando, ou da fila de quando o leitor
    /// estava desconectado (`offline`, só vira perdida).
    CallRing(crate::session::CallOffer),
    /// Chamada recebida que parou de tocar sem ser atendida aqui.
    CallGone {
        offer: crate::session::CallOffer,
        outcome: crate::session::CallOutcome,
    },
    /// Situação da chamada em curso pelo leitor.
    CallState {
        id: String,
        state: crate::session::CallState,
    },
}

/// O que a pessoa está fazendo na conversa (R42).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Activity {
    Typing,
    Recording,
    Idle,
}

fn some_jid(s: Option<String>) -> Option<String> {
    s.filter(|s| s.contains('@'))
}

/// A mensagem codificada, só quando tem mídia para baixar depois (nunca a
/// de visualização única, R50).
pub(crate) fn media_of(message: &wa::Message, parsed: &Parsed) -> Option<Vec<u8>> {
    matches!(parsed, Parsed::Body(b) if b.kind.has_media() && !b.view_once)
        .then(|| message.encode_to_vec())
}

/// Mensagem do histórico (`WebMessageInfo`), já na conversa `chat`.
pub(crate) fn from_web(
    info: &wa::WebMessageInfo,
    chat: &str,
    chat_alt: Option<String>,
) -> Option<Incoming> {
    let key = info.key.as_option()?;
    let id = key.id.clone().filter(|s| !s.is_empty())?;
    let message = info.message.as_option()?;
    let parsed = content::parse(message);
    if parsed == Parsed::Skip {
        return None;
    }
    let from_me = key.from_me.unwrap_or(false);
    let is_group = chat.ends_with("@g.us");
    let sender = if is_group {
        some_jid(key.participant.clone())
            .or_else(|| some_jid(info.participant.clone()))
            .unwrap_or_default()
    } else {
        chat.to_owned()
    };
    let media = media_of(message, &parsed);
    // Votos da enquete que o celular já abriu (R44).
    let votes = info
        .poll_updates
        .iter()
        .take(1024)
        .filter_map(|u| {
            let key = u.poll_update_message_key.as_option()?;
            let voter = if key.from_me == Some(true) {
                String::new()
            } else if is_group {
                some_jid(key.participant.clone())?
            } else {
                chat.to_owned()
            };
            let hashes = u.vote.as_option()?.selected_options.clone();
            Some((voter, hashes))
        })
        .collect();
    Some(Incoming {
        id,
        chat: chat.to_owned(),
        chat_alt,
        sender,
        sender_alt: None,
        push_name: info.push_name.clone().unwrap_or_default(),
        from_me,
        is_group,
        ts: info.message_timestamp.unwrap_or(0).min(i64::MAX as u64) as i64,
        parsed,
        media,
        votes,
    })
}

/// Lote do histórico no formato do Papeo; `per_chat` limita as mensagens
/// guardadas de cada conversa (as mais recentes).
pub(crate) fn history(sync: &wa::HistorySync, per_chat: usize) -> History {
    let mut out = History {
        on_demand: sync.sync_type == wa::history_sync::HistorySyncType::ON_DEMAND,
        ..History::default()
    };
    for c in &sync.conversations {
        let id = c.id.clone();
        if id.is_empty() || id.ends_with("@broadcast") || id.ends_with("@newsletter") {
            continue;
        }
        let pn = some_jid(c.pn_jid.clone());
        let lid = some_jid(c.lid_jid.clone());
        let alt = if id.ends_with("@lid") {
            pn.clone()
        } else {
            lid.clone()
        };
        let mut messages: Vec<Incoming> = c
            .messages
            .iter()
            .filter_map(|m| m.message.as_option())
            .filter_map(|w| from_web(w, &id, alt.clone()))
            .collect();
        messages.sort_by_key(|m| m.ts);
        if messages.len() > per_chat {
            messages.drain(..messages.len() - per_chat);
        }
        let ts = c
            .conversation_timestamp
            .or(c.last_msg_timestamp)
            .unwrap_or(0)
            .min(i64::MAX as u64) as i64;
        out.chats.push(HistoryChat {
            id,
            pn,
            lid,
            name: c
                .name
                .clone()
                .or_else(|| c.display_name.clone())
                .filter(|n| !n.trim().is_empty()),
            unread: c.unread_count.unwrap_or(0),
            ts: ts.max(messages.last().map_or(0, |m| m.ts)),
            muted_until: c
                .mute_end_time
                .filter(|t| *t > 0)
                .and_then(|t| mute_until(true, Some(t.min(i64::MAX as u64) as i64))),
            archived: c.archived == Some(true),
            pinned: c.pinned.filter(|t| *t > 0).map(i64::from),
            locked: c.locked == Some(true),
            marked_unread: c.marked_as_unread == Some(true),
            ephemeral: c.ephemeral_expiration.filter(|s| *s > 0),
            no_more: c.end_of_history_transfer_type
                == Some(wa::conversation::EndOfHistoryTransferType::COMPLETE_AND_NO_MORE_MESSAGE_REMAIN_ON_PRIMARY),
            messages,
        });
    }
    for p in &sync.pushnames {
        if let (Some(jid), Some(name)) = (some_jid(p.id.clone()), p.pushname.clone()) {
            if !name.trim().is_empty() {
                out.push_names.push((jid, name));
            }
        }
    }
    for m in &sync.phone_number_to_lid_mappings {
        if let (Some(pn), Some(lid)) = (some_jid(m.pn_jid.clone()), some_jid(m.lid_jid.clone())) {
            out.lid_pn.push((lid, pn));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use whatsapp_rust::waproto::protobuf::MessageField;

    fn web(id: &str, ts: u64, text: &str, from_me: bool) -> wa::HistorySyncMsg {
        let mut key = wa::MessageKey::default();
        key.id = Some(id.into());
        key.from_me = Some(from_me);
        let mut info = wa::WebMessageInfo::default();
        info.key = MessageField::some(key);
        info.message_timestamp = Some(ts);
        info.message = MessageField::some(crate::content::tests::msg(|m| {
            m.conversation = Some(text.into())
        }));
        let mut m = wa::HistorySyncMsg::default();
        m.message = MessageField::some(info);
        m
    }

    #[test]
    fn history_keeps_the_newest_and_the_addresses() {
        let mut c = wa::Conversation::default();
        c.id = "123@lid".into();
        c.pn_jid = Some("5511999@s.whatsapp.net".into());
        c.name = Some("Ana".into());
        c.unread_count = Some(2);
        c.messages = vec![
            web("a", 10, "um", false),
            web("c", 30, "três", true),
            web("b", 20, "dois", false),
        ];
        let mut skip = wa::Conversation::default();
        skip.id = "status@broadcast".into();
        let mut sync = wa::HistorySync::default();
        sync.conversations = vec![c, skip];
        let mut p = wa::Pushname::default();
        p.id = Some("5511999@s.whatsapp.net".into());
        p.pushname = Some("Ana S.".into());
        sync.pushnames = vec![p];
        let h = history(&sync, 2);
        assert_eq!(h.chats.len(), 1);
        let chat = &h.chats[0];
        assert_eq!(chat.name.as_deref(), Some("Ana"));
        assert_eq!(chat.pn.as_deref(), Some("5511999@s.whatsapp.net"));
        assert_eq!(chat.unread, 2);
        assert_eq!(chat.ts, 30);
        let ids: Vec<&str> = chat.messages.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["b", "c"], "as duas mais recentes, em ordem");
        assert!(chat.messages[1].from_me);
        assert_eq!(
            chat.messages[0].chat_alt.as_deref(),
            Some("5511999@s.whatsapp.net")
        );
        assert_eq!(
            h.push_names,
            [("5511999@s.whatsapp.net".into(), "Ana S.".into())]
        );
    }

    #[test]
    fn mute_end_in_seconds() {
        assert_eq!(mute_until(false, Some(5)), None);
        assert_eq!(mute_until(true, None), Some(i64::MAX), "sem fim");
        assert_eq!(mute_until(true, Some(-1)), Some(i64::MAX));
        assert_eq!(
            mute_until(true, Some(1_789_834_000_000)),
            Some(1_789_834_000),
            "ms"
        );
        assert_eq!(
            mute_until(true, Some(1_789_834_000)),
            Some(1_789_834_000),
            "s"
        );
    }

    #[test]
    fn media_is_kept_only_for_media() {
        let text = crate::content::tests::msg(|m| m.conversation = Some("oi".into()));
        assert!(media_of(&text, &content::parse(&text)).is_none());
        let img = crate::content::tests::msg(|m| {
            m.image_message = MessageField::some(Default::default())
        });
        let raw = media_of(&img, &content::parse(&img)).unwrap();
        let back = wa::Message::decode_from_slice(&raw).unwrap();
        assert!(back.image_message.is_set());
    }

    #[test]
    fn on_demand_history_is_marked_and_says_when_nothing_is_left() {
        let mut c = wa::Conversation::default();
        c.id = "5511999@s.whatsapp.net".into();
        c.messages = vec![web("a", 10, "antiga", false)];
        c.end_of_history_transfer_type =
            Some(wa::conversation::EndOfHistoryTransferType::COMPLETE_AND_NO_MORE_MESSAGE_REMAIN_ON_PRIMARY);
        let mut sync = wa::HistorySync::default();
        sync.sync_type = wa::history_sync::HistorySyncType::ON_DEMAND;
        sync.conversations = vec![c];
        let h = history(&sync, 50);
        assert!(h.on_demand);
        assert!(h.chats[0].no_more);
        assert_eq!(h.chats[0].messages.len(), 1);
        // O histórico comum não é sob demanda.
        sync.sync_type = wa::history_sync::HistorySyncType::RECENT;
        sync.conversations[0].end_of_history_transfer_type = None;
        let h = history(&sync, 50);
        assert!(!h.on_demand && !h.chats[0].no_more);
    }
}
