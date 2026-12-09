//! O que uma mensagem do protocolo diz, num formato do Papeo (spec 52, R4,
//! R21, R23, R43–R45, R50): texto (de qualquer formato de texto ou
//! legenda), tipo de mídia, citação, reação, apagada, editada, menções,
//! enquete, localização, contato, prévia de link e prazo das temporárias.
//! Sem frases para a pessoa: o app monta o resumo no idioma dela a partir
//! do `Kind`.

use base64::Engine as _;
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
    /// Tipo que o leitor não mostra (pagamento, botões, evento…) e tipo
    /// de uma versão mais nova.
    #[serde(other)]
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

/// Prévia de link que veio na mensagem (R50).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LinkPreview {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Miniatura JPEG em base64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
}

/// Localização (R45).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Geo {
    pub lat: f64,
    pub lng: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
}

/// Contato compartilhado (R45).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phones: Vec<CardPhone>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CardPhone {
    /// Como veio no cartão.
    pub number: String,
    /// Só os dígitos, quando o cartão diz que o número tem WhatsApp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wa: Option<String>,
}

/// Enquete (R44): opções e votos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Poll {
    pub options: Vec<String>,
    /// Quantas opções cada pessoa marca (0 = quantas quiser).
    #[serde(default)]
    pub selectable: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub votes: Vec<Vote>,
    /// Quem criou, como veio (vazio = a própria conta): endereça o voto.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub creator: String,
}

/// Voto de uma pessoa (`voter` vazio = a própria conta); sem opções = tirou.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Vote {
    pub voter: String,
    pub options: Vec<String>,
}

/// Teto de opções de uma enquete (o WhatsApp aceita 12).
pub const POLL_OPTIONS_MAX: usize = 12;
/// Teto de menções guardadas por mensagem.
const MENTIONS_MAX: usize = 64;
/// Teto de contatos num cartão com vários.
const CARDS_MAX: usize = 20;
/// Teto da miniatura da prévia de link.
const LINK_THUMB_MAX: usize = 32 * 1024;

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
    /// JIDs citados com "@" (R43).
    pub mentions: Vec<String>,
    pub link: Option<LinkPreview>,
    pub geo: Option<Geo>,
    pub cards: Vec<Card>,
    pub poll: Option<Poll>,
    /// Segredo da mensagem (enquete: decifrar os votos e votar).
    pub secret: Option<Vec<u8>>,
    /// Visualização única (R50): nem o texto nem a mídia ficam guardados.
    pub view_once: bool,
    /// Prazo das mensagens temporárias informado pela mensagem (segundos;
    /// 0 = desligadas).
    pub expiration: Option<u32>,
    /// Fundo do status de texto (`0xAARRGGBB`, R60).
    pub background: Option<u32>,
}

/// Leitura de uma mensagem. Vive pouco (uma por mensagem que chega): o
/// corpo maior que as outras variantes não pesa.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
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
    /// Voto cifrado na enquete `target` (R44).
    PollVote {
        target: String,
        enc_payload: Vec<u8>,
        enc_iv: Vec<u8>,
    },
    /// Mensagens temporárias ligadas (segundos) ou desligadas (0) (R50).
    Ephemeral {
        seconds: u32,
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
            let ctx = message.get_base_message().context_info();
            b.forwarded = ctx.and_then(|c| c.is_forwarded) == Some(true);
            b.mentions = ctx
                .map(|c| {
                    c.mentioned_jid
                        .iter()
                        .filter(|j| j.contains('@') && j.len() <= 128)
                        .take(MENTIONS_MAX)
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            b.expiration = ctx.and_then(|c| c.expiration);
            if message.is_view_once() {
                // R50: abre só no celular; nada do conteúdo fica aqui.
                b.view_once = true;
                b.text.clear();
                b.thumb = None;
                b.link = None;
                b.mentions.clear();
            }
            Parsed::Body(b)
        }
        other => other,
    }
}

/// Segredo da mensagem (no envelope ou na mensagem de dentro).
fn secret_of(message: &wa::Message) -> Option<Vec<u8>> {
    let pick = |m: &wa::Message| {
        m.message_context_info
            .as_option()
            .and_then(|c| c.message_secret.clone())
            .filter(|s| s.len() == 32)
    };
    pick(message).or_else(|| pick(message.get_base_message()))
}

fn short(s: &Option<String>, max: usize) -> Option<String> {
    s.as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().take(max).collect())
}

/// Prévia de link do texto estendido, se veio com título ou descrição.
fn link_of(x: &wa::message::ExtendedTextMessage) -> Option<LinkPreview> {
    let url =
        x.matched_text.as_deref().map(str::trim).filter(|u| {
            (u.starts_with("https://") || u.starts_with("http://")) && u.len() <= 2048
        })?;
    let link = LinkPreview {
        url: url.to_owned(),
        title: short(&x.title, 300),
        description: short(&x.description, 500),
        thumb: x
            .jpeg_thumbnail
            .as_ref()
            .filter(|t| !t.is_empty() && t.len() <= LINK_THUMB_MAX)
            .map(|t| base64::engine::general_purpose::STANDARD.encode(t)),
    };
    (link.title.is_some() || link.description.is_some()).then_some(link)
}

/// Cartão de contato a partir do nome e do vCard (R45).
pub fn card_of(name: Option<&str>, vcard: Option<&str>) -> Card {
    let mut card = Card {
        name: name.unwrap_or("").trim().chars().take(100).collect(),
        phones: Vec::new(),
    };
    for line in vcard.unwrap_or("").lines().take(200) {
        let Some((head, value)) = line.trim().split_once(':') else {
            continue;
        };
        let lower = head.to_ascii_lowercase();
        let key = lower.split(';').next().unwrap_or("");
        // `item1.TEL` também vale.
        let key = key.rsplit('.').next().unwrap_or(key);
        if key == "fn" && card.name.is_empty() {
            card.name = value.trim().chars().take(100).collect();
        }
        if key == "tel" && card.phones.len() < 10 {
            let wa = lower
                .split(';')
                .find_map(|p| p.trim().strip_prefix("waid="))
                .map(|d| d.chars().filter(char::is_ascii_digit).collect::<String>())
                .filter(|d| (8..=15).contains(&d.len()));
            let number: String = value.trim().chars().take(40).collect();
            if !number.is_empty() {
                card.phones.push(CardPhone { number, wa });
            }
        }
    }
    card
}

fn parse_inner(message: &wa::Message) -> Parsed {
    let m = message.get_base_message();
    if let Some(p) = m.protocol_message.as_option() {
        let target = p
            .key
            .as_option()
            .and_then(|k| k.id.clone())
            .unwrap_or_default();
        if p.r#type == Some(wa::message::protocol_message::Type::EPHEMERAL_SETTING) {
            return Parsed::Ephemeral {
                seconds: p.ephemeral_expiration.unwrap_or(0),
            };
        }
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
    if let Some(u) = m.poll_update_message.as_option() {
        let target = u
            .poll_creation_message_key
            .as_option()
            .and_then(|k| k.id.clone())
            .unwrap_or_default();
        let vote = u.vote.as_option();
        let payload = vote.and_then(|v| v.enc_payload.clone());
        let iv = vote.and_then(|v| v.enc_iv.clone());
        return match (payload, iv) {
            (Some(enc_payload), Some(enc_iv))
                if !target.is_empty() && enc_payload.len() <= 4096 =>
            {
                Parsed::PollVote {
                    target,
                    enc_payload,
                    enc_iv,
                }
            }
            _ => Parsed::Skip,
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
            link: link_of(x),
            background: x.background_argb,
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
        let geo = Geo {
            lat: x.degrees_latitude.unwrap_or(0.0),
            lng: x.degrees_longitude.unwrap_or(0.0),
            name: short(&x.name, 300),
            address: short(&x.address, 500),
        };
        return Parsed::Body(Body {
            kind: Kind::Location,
            text: geo
                .name
                .clone()
                .or_else(|| geo.address.clone())
                .unwrap_or_default(),
            geo: valid_geo(geo),
            thumb: thumb(&x.jpeg_thumbnail),
            quote: quote_of(x.context_info.as_option()),
            ..Body::default()
        });
    }
    if let Some(x) = m.live_location_message.as_option() {
        let geo = Geo {
            lat: x.degrees_latitude.unwrap_or(0.0),
            lng: x.degrees_longitude.unwrap_or(0.0),
            ..Geo::default()
        };
        return Parsed::Body(Body {
            kind: Kind::Location,
            text: text_of(&x.caption),
            geo: valid_geo(geo),
            quote: quote_of(x.context_info.as_option()),
            ..Body::default()
        });
    }
    if let Some(x) = m.contact_message.as_option() {
        let card = card_of(x.display_name.as_deref(), x.vcard.as_deref());
        return Parsed::Body(Body {
            kind: Kind::Contact,
            text: card.name.clone(),
            cards: vec![card],
            quote: quote_of(x.context_info.as_option()),
            ..Body::default()
        });
    }
    if let Some(x) = m.contacts_array_message.as_option() {
        let cards: Vec<Card> = x
            .contacts
            .iter()
            .take(CARDS_MAX)
            .map(|c| card_of(c.display_name.as_deref(), c.vcard.as_deref()))
            .collect();
        let text = short(&x.display_name, 200).unwrap_or_else(|| {
            cards
                .iter()
                .map(|c| c.name.as_str())
                .filter(|n| !n.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        });
        return Parsed::Body(Body {
            kind: Kind::Contact,
            text: cap(text),
            cards,
            quote: quote_of(x.context_info.as_option()),
            ..Body::default()
        });
    }
    let poll = m
        .poll_creation_message
        .as_option()
        .or(m.poll_creation_message_v2.as_option())
        .or(m.poll_creation_message_v3.as_option());
    if let Some(x) = poll {
        let mut options: Vec<String> = Vec::new();
        for o in &x.options {
            let name = o.option_name.clone().unwrap_or_default();
            // Nomes repetidos têm o mesmo hash: o voto não diria qual.
            if !name.is_empty() && name.len() <= 1024 && !options.contains(&name) {
                options.push(name);
            }
            if options.len() == POLL_OPTIONS_MAX {
                break;
            }
        }
        return Parsed::Body(Body {
            kind: Kind::Poll,
            text: text_of(&x.name),
            poll: Some(Poll {
                options,
                selectable: x.selectable_options_count.unwrap_or(0),
                ..Poll::default()
            }),
            secret: secret_of(message),
            quote: quote_of(x.context_info.as_option()),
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

/// Coordenadas plausíveis (o protocolo às vezes manda 0,0 ou nada).
fn valid_geo(g: Geo) -> Option<Geo> {
    let ok = g.lat.is_finite()
        && g.lng.is_finite()
        && (-90.0..=90.0).contains(&g.lat)
        && (-180.0..=180.0).contains(&g.lng)
        && (g.lat != 0.0 || g.lng != 0.0);
    ok.then_some(g)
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
    fn mentions_links_and_view_once() {
        let mut ctx = wa::ContextInfo::default();
        ctx.mentioned_jid = vec!["5511999@s.whatsapp.net".into(), "lixo".into()];
        ctx.expiration = Some(86_400);
        let mut x = wa::message::ExtendedTextMessage::default();
        x.text = Some("oi @5511999 veja https://exemplo.com".into());
        x.matched_text = Some("https://exemplo.com".into());
        x.title = Some("Exemplo".into());
        x.context_info = MessageField::some(ctx);
        let m = msg(|m| m.extended_text_message = MessageField::some(x));
        let Parsed::Body(b) = parse(&m) else { panic!() };
        assert_eq!(b.mentions, ["5511999@s.whatsapp.net"]);
        assert_eq!(b.expiration, Some(86_400));
        let link = b.link.unwrap();
        assert_eq!(
            (link.url.as_str(), link.title.as_deref()),
            ("https://exemplo.com", Some("Exemplo"))
        );

        // Visualização única: nada do conteúdo.
        let mut img = wa::message::ImageMessage::default();
        img.caption = Some("segredo".into());
        img.jpeg_thumbnail = Some(vec![1, 2, 3]);
        img.view_once = Some(true);
        let m = msg(|m| m.image_message = MessageField::some(img));
        let Parsed::Body(b) = parse(&m) else { panic!() };
        assert!(b.view_once && b.text.is_empty() && b.thumb.is_none());
        assert_eq!(b.kind, Kind::Image);
    }

    #[test]
    fn location_contact_and_poll() {
        let mut loc = wa::message::LocationMessage::default();
        loc.degrees_latitude = Some(-23.55);
        loc.degrees_longitude = Some(-46.63);
        loc.name = Some("Praça".into());
        let m = msg(|m| m.location_message = MessageField::some(loc));
        let Parsed::Body(b) = parse(&m) else { panic!() };
        let g = b.geo.unwrap();
        assert_eq!((g.lat, g.lng, b.text.as_str()), (-23.55, -46.63, "Praça"));

        let card = card_of(
            Some("Ana"),
            Some("BEGIN:VCARD\nFN:Ana Souza\nitem1.TEL;waid=5511988887777:+55 11 98888-7777\nTEL;TYPE=HOME:+55 11 3333-4444\nEND:VCARD"),
        );
        assert_eq!(card.name, "Ana");
        assert_eq!(card.phones.len(), 2);
        assert_eq!(card.phones[0].wa.as_deref(), Some("5511988887777"));
        assert_eq!(card.phones[1].wa, None);

        let mut poll = wa::message::PollCreationMessage::default();
        poll.name = Some("Almoço?".into());
        for n in ["Sim", "Não", "Sim"] {
            let mut o = wa::message::poll_creation_message::Option::default();
            o.option_name = Some(n.into());
            poll.options.push(o);
        }
        poll.selectable_options_count = Some(1);
        let mut info = wa::MessageContextInfo::default();
        info.message_secret = Some(vec![7; 32]);
        let m = msg(|m| {
            m.poll_creation_message = MessageField::some(poll);
            m.message_context_info = MessageField::some(info);
        });
        let Parsed::Body(b) = parse(&m) else { panic!() };
        let p = b.poll.unwrap();
        assert_eq!(p.options, ["Sim", "Não"], "sem repetidas");
        assert_eq!(p.selectable, 1);
        assert_eq!(b.secret, Some(vec![7; 32]));

        let mut eph = wa::message::ProtocolMessage::default();
        eph.r#type = Some(wa::message::protocol_message::Type::EPHEMERAL_SETTING);
        eph.ephemeral_expiration = Some(604_800);
        let m = msg(|m| m.protocol_message = MessageField::some(eph));
        assert_eq!(parse(&m), Parsed::Ephemeral { seconds: 604_800 });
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
