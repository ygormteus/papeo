//! O que uma mensagem do protocolo diz, num formato do Papeo (spec 52, R4,
//! R21, R23): texto (de qualquer formato de texto ou legenda), tipo de
//! mídia, citação, reação, apagada e editada. Sem frases para a pessoa: o
//! app monta o resumo no idioma dela a partir do `Kind`.

use serde::{Deserialize, Serialize};
use whatsapp_rust::prelude::MessageExt;
use whatsapp_rust::waproto::whatsapp as wa;

/// Tipo do conteúdo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Text,
    Image,
    Video,
    /// Áudio enviado como arquivo.
    Audio,
    /// Mensagem de voz (gravada no WhatsApp, `ptt`).
    Voice,
    Document,
    Sticker,
    Location,
    Contact,
    Poll,
    /// Tipo que o leitor não mostra (pagamento, botões, evento…).
    Other,
}

impl Kind {
    /// Tem arquivo para baixar.
    pub fn has_media(self) -> bool {
        matches!(
            self,
            Kind::Image | Kind::Video | Kind::Audio | Kind::Voice | Kind::Document | Kind::Sticker
        )
    }
}

/// Mensagem citada numa resposta.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Quote {
    /// Id da mensagem citada.
    pub id: String,
    /// Quem a enviou (JID), quando o protocolo informa (grupos).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    /// Texto da citada (ou vazio, com `kind` dizendo o tipo).
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub kind: Kind,
}

/// Conteúdo mostrável.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Body {
    pub kind: Kind,
    /// Texto ou legenda (vazio numa mídia sem legenda).
    pub text: String,
    pub file_name: Option<String>,
    pub mime: Option<String>,
    pub size: Option<u64>,
    /// Duração (áudio e vídeo).
    pub seconds: Option<u32>,
    /// Miniatura JPEG que vem na própria mensagem (foto, vídeo, documento).
    pub thumb: Option<Vec<u8>>,
    /// Largura e altura (foto, vídeo, figurinha), para reservar o espaço
    /// certo enquanto a imagem baixa.
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub quote: Option<Quote>,
    /// Chegou com "Encaminhada" (R34).
    pub forwarded: bool,
}

/// Leitura de uma mensagem.
#[derive(Debug, Clone, PartialEq)]
pub enum Parsed {
    Body(Body),
    /// Reação a `target` (`emoji` vazio = tirou a reação).
    Reaction {
        target: String,
        emoji: String,
    },
    /// Apagada para todos.
    Revoke {
        target: String,
    },
    /// Editada: o texto novo de `target`.
    Edit {
        target: String,
        text: String,
    },
    /// Nada para mostrar (chaves, sincronização, recibos embutidos…).
    Skip,
}

/// Teto do texto guardado de uma mensagem (o WhatsApp aceita até 65.536
/// caracteres; acima disso é abuso).
pub const TEXT_MAX: usize = 65_536;
/// Teto da miniatura embutida guardada.
const THUMB_MAX: usize = 64 * 1024;

fn cap(mut s: String) -> String {
    if s.len() > TEXT_MAX {
        let mut end = TEXT_MAX;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
    s
}

fn text_of(s: &Option<String>) -> String {
    cap(s.clone().unwrap_or_default())
}

/// Dimensão plausível (o protocolo às vezes manda 0).
fn dim(v: Option<u32>) -> Option<u32> {
    v.filter(|n| (1..=20_000).contains(n))
}

fn thumb(t: &Option<Vec<u8>>) -> Option<Vec<u8>> {
    t.as_ref()
        .filter(|b| !b.is_empty() && b.len() <= THUMB_MAX)
        .cloned()
}

fn quote_of(ctx: Option<&wa::ContextInfo>) -> Option<Quote> {
    let ctx = ctx?;
    let id = ctx.stanza_id.clone().filter(|s| !s.is_empty())?;
    let quoted = ctx.quoted_message.as_option();
    let (kind, text) = match quoted.map(parse) {
        Some(Parsed::Body(b)) => (b.kind, b.text),
        _ => (Kind::Text, String::new()),
    };
    // Citação: só um trecho (a original pode ser enorme).
    let text: String = text.chars().take(300).collect();
    Some(Quote {
        id,
        sender: ctx.participant.clone().filter(|s| !s.is_empty()),
        text,
        kind,
    })
}

/// Lê a mensagem (já sem os embrulhos de efêmera e visualização única).
pub fn parse(message: &wa::Message) -> Parsed {
    match parse_inner(message) {
        Parsed::Body(mut b) => {
            b.forwarded = message
                .get_base_message()
                .context_info()
                .and_then(|c| c.is_forwarded)
                == Some(true);
            Parsed::Body(b)
        }
        other => other,
    }
}

fn parse_inner(message: &wa::Message) -> Parsed {
    let m = message.get_base_message();
    if let Some(p) = m.protocol_message.as_option() {
        let target = p
            .key
            .as_option()
            .and_then(|k| k.id.clone())
            .unwrap_or_default();
        if target.is_empty() {
            return Parsed::Skip;
        }
        if p.r#type == Some(wa::message::protocol_message::Type::REVOKE) {
            return Parsed::Revoke { target };
        }
        if let Some(edited) = p.edited_message.as_option() {
            let text = match parse(edited) {
                Parsed::Body(b) => b.text,
                _ => return Parsed::Skip,
            };
            return Parsed::Edit { target, text };
        }
        return Parsed::Skip;
    }
    if let Some(edited) = m.edited_message.as_option() {
        if let Some(inner) = edited.message.as_option() {
            return parse(inner);
        }
    }
    if let Some(r) = m.reaction_message.as_option() {
        let target = r
            .key
            .as_option()
            .and_then(|k| k.id.clone())
            .unwrap_or_default();
        if target.is_empty() {
            return Parsed::Skip;
        }
        return Parsed::Reaction {
            target,
            emoji: r.text.clone().unwrap_or_default(),
        };
    }
    if let Some(text) = m.conversation.as_ref().filter(|t| !t.is_empty()) {
        return Parsed::Body(Body {
            text: cap(text.clone()),
            ..Body::default()
        });
    }
    if let Some(x) = m.extended_text_message.as_option() {
        return Parsed::Body(Body {
            text: text_of(&x.text),
            quote: quote_of(x.context_info.as_option()),
            ..Body::default()
        });
    }
    if let Some(x) = m.image_message.as_option() {
        return Parsed::Body(Body {
            kind: Kind::Image,
            text: text_of(&x.caption),
            mime: x.mimetype.clone(),
            size: x.file_length,
            thumb: thumb(&x.jpeg_thumbnail),
            width: dim(x.width),
            height: dim(x.height),
            quote: quote_of(x.context_info.as_option()),
            ..Body::default()
        });
    }
    if let Some(x) = m.video_message.as_option().or(m.ptv_message.as_option()) {
        return Parsed::Body(Body {
            kind: Kind::Video,
            text: text_of(&x.caption),
            mime: x.mimetype.clone(),
            size: x.file_length,
            seconds: x.seconds,
            thumb: thumb(&x.jpeg_thumbnail),
            width: dim(x.width),
            height: dim(x.height),
            quote: quote_of(x.context_info.as_option()),
            ..Body::default()
        });
    }
    if let Some(x) = m.audio_message.as_option() {
        return Parsed::Body(Body {
            kind: if x.ptt == Some(true) {
                Kind::Voice
            } else {
                Kind::Audio
            },
            mime: x.mimetype.clone(),
            size: x.file_length,
            seconds: x.seconds,
            quote: quote_of(x.context_info.as_option()),
            ..Body::default()
        });
    }
    let document = m.document_message.as_option().or_else(|| {
        m.document_with_caption_message
            .as_option()
            .and_then(|f| f.message.as_option())
            .and_then(|inner| inner.document_message.as_option())
    });
    if let Some(x) = document {
        return Parsed::Body(Body {
            kind: Kind::Document,
            text: text_of(&x.caption),
            file_name: x
                .file_name
                .clone()
                .or_else(|| x.title.clone())
                .filter(|n| !n.is_empty()),
            mime: x.mimetype.clone(),
            size: x.file_length,
            thumb: thumb(&x.jpeg_thumbnail),
            quote: quote_of(x.context_info.as_option()),
            ..Body::default()
        });
    }
    if let Some(x) = m.sticker_message.as_option() {
        return Parsed::Body(Body {
            kind: Kind::Sticker,
            mime: x.mimetype.clone(),
            size: x.file_length,
            width: dim(x.width),
            height: dim(x.height),
            quote: quote_of(x.context_info.as_option()),
            ..Body::default()
        });
    }
    if let Some(x) = m.location_message.as_option() {
        let name = x
            .name
            .clone()
            .or_else(|| x.address.clone())
            .unwrap_or_default();
        return Parsed::Body(Body {
            kind: Kind::Location,
            text: cap(name),
            ..Body::default()
        });
    }
    if let Some(x) = m.contact_message.as_option() {
        return Parsed::Body(Body {
            kind: Kind::Contact,
            text: text_of(&x.display_name),
            ..Body::default()
        });
    }
    let poll = m
        .poll_creation_message
        .as_option()
        .or(m.poll_creation_message_v2.as_option())
        .or(m.poll_creation_message_v3.as_option());
    if let Some(x) = poll {
        return Parsed::Body(Body {
            kind: Kind::Poll,
            text: text_of(&x.name),
            ..Body::default()
        });
    }
    // Só chaves, recibos e afins: nada para mostrar. Qualquer outro tipo
    // aparece como "mensagem não suportada" (melhor que sumir).
    if m.sender_key_distribution_message.is_set()
        || m.message_context_info.is_set() && is_empty_payload(m)
        || m.poll_update_message.is_set()
        || m.keep_in_chat_message.is_set()
        || m.pin_in_chat_message.is_set()
        || m.enc_reaction_message.is_set()
    {
        return Parsed::Skip;
    }
    if let Some(text) = message.text_content().filter(|t| !t.is_empty()) {
        return Parsed::Body(Body {
            text: cap(text.to_owned()),
            ..Body::default()
        });
    }
    Parsed::Body(Body {
        kind: Kind::Other,
        ..Body::default()
    })
}

/// Só `message_context_info` (e nada que se mostre).
fn is_empty_payload(m: &wa::Message) -> bool {
    m.conversation.is_none()
        && !m.extended_text_message.is_set()
        && !m.image_message.is_set()
        && !m.video_message.is_set()
        && !m.audio_message.is_set()
        && !m.document_message.is_set()
        && !m.sticker_message.is_set()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use whatsapp_rust::waproto::protobuf::MessageField;

    pub(crate) fn msg(f: impl FnOnce(&mut wa::Message)) -> wa::Message {
        let mut m = wa::Message::default();
        f(&mut m);
        m
    }

    fn text(t: &str) -> wa::Message {
        msg(|m| m.conversation = Some(t.into()))
    }

    #[test]
    fn plain_and_extended_text() {
        assert_eq!(
            parse(&text("oi")),
            Parsed::Body(Body {
                text: "oi".into(),
                ..Body::default()
            })
        );
        let mut ctx = wa::ContextInfo::default();
        ctx.stanza_id = Some("ABC".into());
        ctx.participant = Some("5511@s.whatsapp.net".into());
        ctx.quoted_message = MessageField::some(text("pergunta"));
        let mut x = wa::message::ExtendedTextMessage::default();
        x.text = Some("resposta".into());
        x.context_info = MessageField::some(ctx);
        let m = msg(|m| m.extended_text_message = MessageField::some(x));
        let Parsed::Body(b) = parse(&m) else {
            panic!("corpo")
        };
        assert_eq!(b.text, "resposta");
        let q = b.quote.unwrap();
        assert_eq!(q.id, "ABC");
        assert_eq!(q.text, "pergunta");
        assert_eq!(q.sender.as_deref(), Some("5511@s.whatsapp.net"));
    }

    #[test]
    fn media_kinds_and_captions() {
        let mut img = wa::message::ImageMessage::default();
        img.caption = Some("praia".into());
        img.mimetype = Some("image/jpeg".into());
        img.jpeg_thumbnail = Some(vec![1, 2, 3]);
        let m = msg(|m| m.image_message = MessageField::some(img));
        let Parsed::Body(b) = parse(&m) else { panic!() };
        assert_eq!((b.kind, b.text.as_str()), (Kind::Image, "praia"));
        assert_eq!(b.thumb, Some(vec![1, 2, 3]));

        let mut voice = wa::message::AudioMessage::default();
        voice.ptt = Some(true);
        voice.seconds = Some(7);
        let m = msg(|m| m.audio_message = MessageField::some(voice));
        let Parsed::Body(b) = parse(&m) else { panic!() };
        assert_eq!((b.kind, b.seconds), (Kind::Voice, Some(7)));

        let mut doc = wa::message::DocumentMessage::default();
        doc.file_name = Some("contrato.pdf".into());
        let m = msg(|m| m.document_message = MessageField::some(doc));
        let Parsed::Body(b) = parse(&m) else { panic!() };
        assert_eq!(b.kind, Kind::Document);
        assert_eq!(b.file_name.as_deref(), Some("contrato.pdf"));
        assert!(b.kind.has_media());
    }

    #[test]
    fn wrapped_messages_are_unwrapped() {
        // Efêmera embrulhando um texto.
        let mut fp = wa::message::FutureProofMessage::default();
        fp.message = MessageField::some(text("some em 24 h"));
        let m = msg(|m| m.ephemeral_message = MessageField::some(fp));
        let Parsed::Body(b) = parse(&m) else { panic!() };
        assert_eq!(b.text, "some em 24 h");
    }

    #[test]
    fn reaction_revoke_and_edit() {
        let mut key = wa::MessageKey::default();
        key.id = Some("M1".into());
        let mut r = wa::message::ReactionMessage::default();
        r.key = MessageField::some(key.clone());
        r.text = Some("👍".into());
        let m = msg(|m| m.reaction_message = MessageField::some(r));
        assert_eq!(
            parse(&m),
            Parsed::Reaction {
                target: "M1".into(),
                emoji: "👍".into()
            }
        );

        let mut p = wa::message::ProtocolMessage::default();
        p.key = MessageField::some(key.clone());
        p.r#type = Some(wa::message::protocol_message::Type::REVOKE);
        let m = msg(|m| m.protocol_message = MessageField::some(p));
        assert_eq!(
            parse(&m),
            Parsed::Revoke {
                target: "M1".into()
            }
        );

        let mut p = wa::message::ProtocolMessage::default();
        p.key = MessageField::some(key);
        p.r#type = Some(wa::message::protocol_message::Type::MESSAGE_EDIT);
        p.edited_message = MessageField::some(text("corrigido"));
        let m = msg(|m| m.protocol_message = MessageField::some(p));
        assert_eq!(
            parse(&m),
            Parsed::Edit {
                target: "M1".into(),
                text: "corrigido".into()
            }
        );
    }

    #[test]
    fn keys_only_are_skipped_and_unknown_is_other() {
        let m = msg(|m| m.sender_key_distribution_message = MessageField::some(Default::default()));
        assert_eq!(parse(&m), Parsed::Skip);
        let m = msg(|m| m.send_payment_message = MessageField::some(Default::default()));
        let Parsed::Body(b) = parse(&m) else { panic!() };
        assert_eq!(b.kind, Kind::Other);
    }

    #[test]
    fn huge_text_is_capped_on_a_char_boundary() {
        let s = "é".repeat(TEXT_MAX);
        let Parsed::Body(b) = parse(&text(&s)) else {
            panic!()
        };
        assert!(b.text.len() <= TEXT_MAX);
        assert!(b.text.chars().all(|c| c == 'é'));
    }
}
