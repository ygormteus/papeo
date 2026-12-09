//! Status, canais e comunidades na sessão (spec 52, etapa 7, R60–R66).

use super::*;
use crate::audience::{AudienceMode, Person};
use crate::store::{Msg, Store, STATUS_JID};
use whatsapp_rust::download::DownloadParams;
use whatsapp_rust::features::{
    AppStateResyncMode, CommunityError, GroupHierarchy, NewsletterMessage, NewsletterMetadata,
    NewsletterRole, NewsletterVerification,
};
use whatsapp_rust::{NewsletterMessageRef, WAPatchName};

/// Publicação de canal (R63).
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelPost {
    pub server_id: u64,
    pub msg: Msg,
    /// Reações contadas, da mais usada para a menos.
    pub counts: Vec<(String, u64)>,
    pub my_reaction: Option<String>,
    /// Votos por opção, na ordem das opções da enquete.
    pub poll_counts: Option<Vec<u64>>,
}

/// Contagens novas de uma publicação (R63); os votos pelo hash da opção.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelCounts {
    pub server_id: u64,
    pub counts: Vec<(String, u64)>,
    pub votes: Vec<([u8; 32], u64)>,
}

/// Canal (R63, R65).
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelInfo {
    pub jid: String,
    pub name: String,
    pub description: Option<String>,
    pub subscribers: u64,
    pub verified: bool,
    pub muted: bool,
    pub role: Option<String>,
    /// Foto pequena (endereço do WhatsApp).
    pub picture: Option<String>,
}

/// Comunidade de que participo (R66) e os grupos dela de que participo.
#[derive(Debug, Clone, PartialEq)]
pub struct CommunityBrief {
    pub jid: String,
    pub name: String,
    pub joined: Vec<String>,
}

/// Grupo de uma comunidade (R66).
#[derive(Debug, Clone, PartialEq)]
pub struct CommunityGroup {
    pub jid: String,
    pub name: String,
    pub size: Option<u32>,
    pub announcement: bool,
    pub member: bool,
}

/// Status a publicar (R61).
pub enum StatusMedia {
    Text {
        text: String,
        argb: u32,
    },
    Image {
        bytes: Vec<u8>,
        thumb: Vec<u8>,
        caption: Option<String>,
    },
    Video {
        bytes: Vec<u8>,
        thumb: Vec<u8>,
        seconds: u32,
        caption: Option<String>,
    },
}

/// Código do link de canal (`https://whatsapp.com/channel/<código>` ou só o
/// código): só letras e números.
pub fn channel_code(input: &str) -> Option<String> {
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
    let s = strip(s, "whatsapp.com/channel/");
    let s = s.split(['?', '#']).next().unwrap_or_default();
    let s = s.trim_end_matches('/');
    let ok = (6..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric());
    ok.then(|| s.to_owned())
}

/// Canal: `<números>@newsletter`.
/// Endereço de canal válido (`<dígitos>@newsletter`).
pub fn channel_jid_ok(raw: &str) -> bool {
    channel_jid(raw).is_ok()
}

fn channel_jid(raw: &str) -> Result<Jid, String> {
    let jid: Jid = raw
        .trim()
        .parse()
        .map_err(|_| "canal inválido".to_owned())?;
    let digits = (5..=30).contains(&jid.user.len()) && jid.user.bytes().all(|b| b.is_ascii_digit());
    if jid.server != Server::Newsletter || !digits {
        return Err("canal inválido".to_owned());
    }
    Ok(jid)
}

/// `status@broadcast`.
pub(super) fn is_status(jid: &Jid) -> bool {
    jid.server == Server::Broadcast && jid.user == "status"
}

/// Pessoa (número ou LID) como autor de status.
fn person(raw: &str) -> Result<Jid, String> {
    person_jid(raw).ok_or_else(|| "participante inválido".to_owned())
}

/// Status que chegou (R60, R62): de `status@broadcast`.
pub(super) fn status_incoming(m: &InboundMessage) -> Option<Incoming> {
    let info = &m.info;
    let src = &info.source;
    if !info.is_status_stanza || !is_status(&src.chat) {
        return None;
    }
    if !src.is_from_me && !matches!(src.sender.server, Server::Pn | Server::Lid) {
        return None;
    }
    let parsed = content::parse(&m.message);
    if parsed == Parsed::Skip {
        return None;
    }
    Some(Incoming {
        id: info.id.to_string(),
        chat: STATUS_JID.to_owned(),
        chat_alt: None,
        sender: jid_text(&src.sender),
        sender_alt: src.sender_alt.as_ref().map(jid_text),
        push_name: info.push_name.to_string(),
        from_me: src.is_from_me,
        is_group: false,
        ts: info.timestamp.as_secs(),
        media: event::media_of(&m.message, &parsed),
        parsed,
        votes: Vec::new(),
    })
}

/// Publicação nova de canal (R63).
pub(super) fn channel_incoming(m: &InboundMessage) -> Option<(String, ChannelPost)> {
    let info = &m.info;
    if info.source.chat.server != Server::Newsletter {
        return None;
    }
    let server_id = info.newsletter_server_id?;
    let Parsed::Body(body) = content::parse(&m.message) else {
        return None;
    };
    Some((
        jid_text(&info.source.chat),
        ChannelPost {
            server_id,
            msg: Store::plain_msg(&info.id, info.timestamp.as_secs(), &body),
            counts: Vec::new(),
            my_reaction: None,
            poll_counts: body.poll.as_ref().map(|p| vec![0; p.options.len()]),
        },
    ))
}

/// Contagens que chegaram ao vivo (R63).
pub(super) fn channel_counts(
    u: &whatsapp_rust::wacore::types::events::NewsletterLiveUpdate,
) -> Vec<ChannelCounts> {
    u.messages
        .iter()
        .take(200)
        .map(|m| ChannelCounts {
            server_id: m.server_id,
            counts: sorted_counts(m.reactions.iter().map(|r| (r.code.clone(), r.count))),
            votes: m.votes.iter().map(|v| (v.option_hash, v.count)).collect(),
        })
        .collect()
}

/// Reações da mais usada para a menos, sem as zeradas nem emoji vazio.
fn sorted_counts(it: impl Iterator<Item = (String, u64)>) -> Vec<(String, u64)> {
    let mut v: Vec<(String, u64)> = it
        .filter(|(e, n)| *n > 0 && !e.is_empty() && e.chars().count() <= 16)
        .take(32)
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

/// Votos por opção, na ordem das opções.
pub fn poll_counts(options: &[String], votes: &[([u8; 32], u64)]) -> Vec<u64> {
    options
        .iter()
        .map(|o| {
            let h = whatsapp_rust::wacore::poll::compute_option_hash(o);
            votes.iter().filter(|(v, _)| *v == h).map(|(_, n)| *n).sum()
        })
        .collect()
}

fn channel_info(m: &NewsletterMetadata) -> ChannelInfo {
    ChannelInfo {
        jid: jid_text(&m.jid),
        name: m.name.chars().take(100).collect(),
        description: m
            .description
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(|d| d.chars().take(2048).collect()),
        subscribers: m.subscriber_count,
        verified: matches!(m.verification, NewsletterVerification::Verified),
        muted: m.muted.unwrap_or(false),
        role: m.role.as_ref().map(|r| {
            match r {
                NewsletterRole::Owner => "owner",
                NewsletterRole::Admin => "admin",
                NewsletterRole::Subscriber => "subscriber",
                _ => "guest",
            }
            .to_owned()
        }),
        picture: m.preview_url.clone().or_else(|| m.picture_url.clone()),
    }
}

/// Endereço de foto do WhatsApp (só `https` nos servidores dele). O
/// servidor só tem letras, números, `-` e `.`, e o endereço não tem `\`
/// nem espaços (que um leitor de URL trataria como outro servidor).
fn whatsapp_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if !url.is_ascii()
        || url.contains('\\')
        || url
            .chars()
            .any(|c| c.is_ascii_whitespace() || c.is_ascii_control())
    {
        return false;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.to_ascii_lowercase();
    host.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        && (host.ends_with(".whatsapp.net") || host.ends_with(".cdninstagram.com"))
}

/// Status pronto para enviar (a mídia já no servidor), para decidir quem
/// recebe só depois do envio do arquivo (R61).
pub struct StatusReady(Ready);

enum Ready {
    Text {
        text: String,
        argb: u32,
    },
    Image {
        up: whatsapp_rust::upload::UploadResponse,
        thumb: Vec<u8>,
        caption: Option<String>,
    },
    Video {
        up: whatsapp_rust::upload::UploadResponse,
        thumb: Vec<u8>,
        seconds: u32,
        caption: Option<String>,
    },
}

impl Session {
    // ---- Status (R60–R62)

    /// Vi um status: avisa quem postou (a biblioteca faz como o WhatsApp
    /// Web).
    pub async fn status_seen(&self, author: &str, id: &str) -> Result<(), String> {
        let who = person(author)?;
        self.client
            .mark_as_read(&Jid::status_broadcast(), Some(&who), &[id])
            .await
            .map_err(|e| e.to_string())
    }

    /// Privacidade de status sincronizada do celular: o modo e a lista
    /// ("exceto" ou "só com"). `None`: ainda não chegou.
    pub fn status_privacy(&self) -> Option<(AudienceMode, Vec<String>)> {
        use wa::sync_action_value::status_privacy_action::StatusDistributionMode as M;
        let a = self.client.status().audience()?;
        let as_mode = |m: M| match m {
            M::CONTACTS => AudienceMode::Contacts,
            M::DENY_LIST => AudienceMode::Except,
            M::ALLOW_LIST => AudienceMode::Only,
            M::CLOSE_FRIENDS => AudienceMode::CloseFriends,
            _ => AudienceMode::Custom,
        };
        let single = a
            .mode
            .as_ref()
            .map(|m| m.as_known().map_or(AudienceMode::Custom, as_mode));
        // Vários modos ao mesmo tempo (listas novas do WhatsApp): não é um
        // dos três que publicamos daqui.
        let many: Vec<AudienceMode> = a
            .modes
            .iter()
            .map(|m| m.as_known().map_or(AudienceMode::Custom, as_mode))
            .collect();
        let mode = match (single, many.as_slice()) {
            (None, []) => return None,
            (Some(m), []) => m,
            (None, [m]) => *m,
            (Some(m), [n]) if m == *n => m,
            _ => AudienceMode::Custom,
        };
        // Lista personalizada escolhida: não é um dos três modos.
        if a.custom_lists.iter().any(|l| l.is_selected == Some(true)) {
            return Some((AudienceMode::Custom, Vec::new()));
        }
        // A lista inteira: cortar deixaria excluídos de fora da exclusão.
        Some((mode, a.user_jid.clone()))
    }

    /// Contatos bloqueados (R61: nunca recebem status).
    pub async fn blocked(&self) -> Result<Vec<String>, String> {
        let list = self
            .client
            .blocking()
            .get_blocklist()
            .await
            .map_err(|e| e.to_string())?;
        Ok(list.iter().map(|b| jid_text(&b.jid.to_non_ad())).collect())
    }

    /// LID de um endereço (número ou LID), pelo mapa da biblioteca.
    async fn lid_of(&self, address: &str) -> Option<String> {
        let jid = person_jid(address)?;
        if jid.server == Server::Lid {
            return Some(jid_text(&jid));
        }
        let entry = self.client.get_lid_pn_entry(&jid).await.ok()??;
        Some(format!("{}@lid", entry.lid))
    }

    /// Pessoas com o LID de cada uma (o primeiro endereço que o tiver).
    pub async fn people_lids(&self, groups: Vec<Vec<String>>) -> Vec<Person> {
        let mut out = Vec::with_capacity(groups.len());
        for addresses in groups {
            let mut lid = None;
            for a in &addresses {
                if let Some(l) = self.lid_of(a).await {
                    lid = Some(l);
                    break;
                }
            }
            out.push(Person { addresses, lid });
        }
        out
    }

    /// Pede ao celular a agenda de novo (coleção de contatos, inteira).
    pub async fn resync_contacts(&self) -> Result<(), String> {
        self.client
            .resync_app_state(
                [WAPatchName::CriticalUnblockLow],
                AppStateResyncMode::Snapshot,
            )
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Envia a mídia do status ao servidor (o que demora), antes de decidir
    /// quem recebe.
    pub async fn status_upload(&self, media: StatusMedia) -> Result<StatusReady, String> {
        let ready = match media {
            StatusMedia::Text { text, argb } => Ready::Text { text, argb },
            StatusMedia::Image {
                bytes,
                thumb,
                caption,
            } => Ready::Image {
                up: self
                    .client
                    .upload(bytes, MediaType::Image, UploadOptions::new())
                    .await
                    .map_err(|e| e.to_string())?,
                thumb,
                caption,
            },
            StatusMedia::Video {
                bytes,
                thumb,
                seconds,
                caption,
            } => Ready::Video {
                up: self
                    .client
                    .upload(bytes, MediaType::Video, UploadOptions::new())
                    .await
                    .map_err(|e| e.to_string())?,
                thumb,
                seconds,
                caption,
            },
        };
        Ok(StatusReady(ready))
    }

    /// Publica o status para `recipients` (LID), declarando a privacidade
    /// usada; devolve o id, a mensagem codificada (mídia) e o conteúdo.
    pub async fn status_send(
        &self,
        ready: StatusReady,
        recipients: &[String],
        mode: AudienceMode,
    ) -> Result<(String, Vec<u8>, Option<crate::content::Body>), String> {
        use whatsapp_rust::features::{StatusPrivacySetting, StatusSendOptions};
        let to: Vec<Jid> = recipients.iter().filter_map(|r| person_jid(r)).collect();
        if to.is_empty() {
            return Err("ninguém para receber".to_owned());
        }
        let privacy = match mode {
            AudienceMode::Except => StatusPrivacySetting::DenyList,
            AudienceMode::Only => StatusPrivacySetting::AllowList,
            AudienceMode::Contacts => StatusPrivacySetting::Contacts,
            AudienceMode::CloseFriends | AudienceMode::Custom => {
                return Err("privacidade sem suporte".to_owned());
            }
        };
        let options = StatusSendOptions::default().with_privacy(privacy);
        let status = self.client.status();
        let sent = match ready.0 {
            Ready::Text { text, argb } => {
                let font = wa::message::extended_text_message::FontType::SYSTEM;
                status.send_text(&text, argb, font, &to, options).await
            }
            Ready::Image { up, thumb, caption } => {
                status
                    .send_image(up, thumb, caption.as_deref(), &to, options)
                    .await
            }
            Ready::Video {
                up,
                thumb,
                seconds,
                caption,
            } => {
                status
                    .send_video(up, thumb, seconds, caption.as_deref(), &to, options)
                    .await
            }
        }
        .map_err(|e| e.to_string())?;
        let body = match crate::content::parse(&sent.message) {
            Parsed::Body(body) => Some(body),
            _ => None,
        };
        Ok((
            sent.message_id.to_string(),
            sent.message.encode_to_vec(),
            body,
        ))
    }

    /// Apaga um status meu para quem recebeu (R62).
    pub async fn status_revoke(&self, id: &str, recipients: &[String]) -> Result<(), String> {
        let to: Vec<Jid> = recipients.iter().filter_map(|r| person_jid(r)).collect();
        let id = MessageId::try_from(id.to_owned()).map_err(|e| e.to_string())?;
        self.client
            .status()
            .revoke(
                id,
                &to,
                whatsapp_rust::features::StatusSendOptions::default(),
            )
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Mídia de um status guardado (mensagem codificada).
    pub async fn status_media(&self, raw: &[u8], max: u64) -> Result<Vec<u8>, String> {
        let message = wa::Message::decode_from_slice(raw)
            .map_err(|_| "mensagem ilegível".to_owned())?
            .into_base_message();
        self.fetch(&message, max).await
    }

    // ---- Canais (R63–R65)

    /// Canais que sigo.
    pub async fn channels(&self) -> Result<Vec<ChannelInfo>, String> {
        let list = self
            .client
            .newsletter()
            .list_subscribed()
            .await
            .map_err(|e| e.to_string())?;
        Ok(list.iter().take(1000).map(channel_info).collect())
    }

    /// Publicações do canal (as `count` antes de `before`, ou as mais
    /// novas), da mais antiga para a mais nova, com a minha reação e o meu
    /// voto.
    pub async fn channel_posts(
        &self,
        channel: &str,
        count: u32,
        before: Option<u64>,
    ) -> Result<Vec<ChannelPost>, String> {
        let jid = channel_jid(channel)?;
        let news = self.client.newsletter();
        let list = news
            .get_messages(jid.clone(), count, before)
            .await
            .map_err(|e| e.to_string())?;
        // Minha reação e meu voto: melhor esforço.
        let mine = news
            .get_my_addons(&jid, count.max(1))
            .await
            .unwrap_or_default();
        let mut posts: Vec<ChannelPost> = list
            .iter()
            .filter_map(|m| {
                let addon = mine.iter().find(|a| a.server_id == m.server_id);
                post_of(m, addon)
            })
            .collect();
        posts.sort_by_key(|p| p.server_id);
        Ok(posts)
    }

    /// A publicação codificada (mídia).
    async fn channel_message(
        &self,
        jid: &Jid,
        server_id: u64,
    ) -> Result<NewsletterMessage, String> {
        let list = self
            .client
            .newsletter()
            .get_messages(jid.clone(), 1, Some(server_id.saturating_add(1)))
            .await
            .map_err(|e| e.to_string())?;
        list.into_iter()
            .find(|m| m.server_id == server_id)
            .ok_or_else(|| "publicação não encontrada".to_owned())
    }

    /// Mídia de uma publicação de canal (não é cifrada).
    pub async fn channel_media(
        &self,
        channel: &str,
        server_id: u64,
        max: u64,
    ) -> Result<Vec<u8>, String> {
        let jid = channel_jid(channel)?;
        let m = self.channel_message(&jid, server_id).await?;
        let msg = m.message.as_ref().ok_or("publicação apagada")?;
        let (path, sha, len, kind) = if let Some(x) = msg.image_message.as_option() {
            (
                &x.direct_path,
                &x.file_sha256,
                x.file_length,
                MediaType::Image,
            )
        } else if let Some(x) = msg.video_message.as_option() {
            (
                &x.direct_path,
                &x.file_sha256,
                x.file_length,
                MediaType::Video,
            )
        } else {
            return Err("publicação sem mídia".into());
        };
        let (Some(path), Some(sha), Some(len)) = (path, sha, len) else {
            return Err("publicação sem mídia".into());
        };
        if len > max {
            return Err("arquivo maior que o limite".into());
        }
        let params =
            DownloadParams::plaintext(path.clone(), sha, len, kind).map_err(|e| e.to_string())?;
        self.client
            .download(&params, DownloadLimits::new(max + 64 * 1024, max))
            .await
            .map_err(|e| e.to_string())
    }

    /// Reage (vazio = tira a minha reação).
    pub async fn channel_react(
        &self,
        channel: &str,
        server_id: u64,
        emoji: &str,
    ) -> Result<(), String> {
        let jid = channel_jid(channel)?;
        let target = NewsletterMessageRef::new(&jid, None, Some(server_id.into()))
            .map_err(|e| e.to_string())?;
        self.client
            .newsletter()
            .send_reaction(&target, emoji)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Vota (sem opções = tira o voto).
    pub async fn channel_vote(
        &self,
        channel: &str,
        server_id: u64,
        options: &[String],
    ) -> Result<(), String> {
        let jid = channel_jid(channel)?;
        let target = NewsletterMessageRef::new(&jid, None, Some(server_id.into()))
            .map_err(|e| e.to_string())?;
        let hashes: Vec<[u8; 32]> = options
            .iter()
            .map(|o| whatsapp_rust::wacore::poll::compute_option_hash(o))
            .collect();
        self.client
            .newsletter()
            .send_poll_vote(&target, &hashes)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Segue ou deixa de seguir.
    pub async fn channel_follow(&self, channel: &str, on: bool) -> Result<(), String> {
        let jid = channel_jid(channel)?;
        let news = self.client.newsletter();
        if on {
            news.join(&jid).await.map(|_| ())
        } else {
            news.leave(&jid).await
        }
        .map_err(|e| e.to_string())
    }

    /// Silencia ou reativa.
    pub async fn channel_mute(&self, channel: &str, on: bool) -> Result<(), String> {
        let jid = channel_jid(channel)?;
        self.client
            .newsletter()
            .set_admin_mute(&jid, on)
            .await
            .map_err(|e| e.to_string())
    }

    /// Canal pelo código do link.
    pub async fn channel_preview(&self, code: &str) -> Result<ChannelInfo, String> {
        let m = self
            .client
            .newsletter()
            .get_metadata_by_invite(code)
            .await
            .map_err(|e| e.to_string())?;
        Ok(channel_info(&m))
    }

    /// Recebe novidades do canal ao vivo; devolve por quantos segundos.
    pub async fn channel_watch(&self, channel: &str) -> Result<u64, String> {
        let jid = channel_jid(channel)?;
        self.client
            .newsletter()
            .subscribe_live_updates(jid)
            .await
            .map_err(|e| e.to_string())
    }

    /// Foto do canal (endereço do WhatsApp).
    pub async fn channel_picture(&self, url: &str) -> Result<Vec<u8>, String> {
        if !whatsapp_url(url) {
            return Err("endereço de foto inválido".into());
        }
        self.http.get_small(url, PICTURE_MAX).await
    }

    // ---- Comunidades (R66)

    /// Comunidades de que participo e os grupos delas de que participo.
    pub async fn communities(&self) -> Result<Vec<CommunityBrief>, String> {
        let list = self
            .client
            .groups()
            .list_participating()
            .await
            .map_err(|e| e.to_string())?;
        let mut out: Vec<CommunityBrief> = list
            .iter()
            .filter(|g| matches!(g.hierarchy, GroupHierarchy::Community))
            .take(500)
            .map(|g| CommunityBrief {
                jid: jid_text(&g.id),
                name: g
                    .subject
                    .as_deref()
                    .unwrap_or_default()
                    .chars()
                    .take(100)
                    .collect(),
                joined: Vec::new(),
            })
            .collect();
        for g in &list {
            if let GroupHierarchy::Subgroup { parent, .. } = &g.hierarchy {
                let parent = jid_text(parent);
                if let Some(c) = out.iter_mut().find(|c| c.jid == parent) {
                    c.joined.push(jid_text(&g.id));
                }
            }
        }
        Ok(out)
    }

    /// Grupos da comunidade, avisos primeiro.
    pub async fn community_groups(&self, community: &str) -> Result<Vec<CommunityGroup>, String> {
        let jid = group_jid(community)?;
        let joined: Vec<String> = self
            .communities()
            .await?
            .into_iter()
            .find(|c| c.jid == community)
            .map(|c| c.joined)
            .unwrap_or_default();
        let list = self
            .client
            .community()
            .get_subgroups(&jid)
            .await
            .map_err(|e| e.to_string())?;
        let mut out: Vec<CommunityGroup> = list
            .iter()
            .take(1000)
            .map(|g| {
                let id = jid_text(&g.id);
                CommunityGroup {
                    member: joined.contains(&id),
                    name: g.subject.chars().take(100).collect(),
                    size: g.participant_count,
                    announcement: g.is_default_sub_group,
                    jid: id,
                }
            })
            .collect();
        out.sort_by(|a, b| {
            b.announcement
                .cmp(&a.announcement)
                .then(b.member.cmp(&a.member))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(out)
    }

    /// Entra num grupo da comunidade: a conversa, ou nada se ficou
    /// esperando aprovação.
    pub async fn community_join(
        &self,
        community: &str,
        group: &str,
    ) -> Result<Option<String>, String> {
        let parent = group_jid(community)?;
        let sub = group_jid(group)?;
        match self
            .client
            .community()
            .join_subgroup(parent, sub.clone())
            .await
        {
            Ok(meta) => Ok(Some(jid_text(&meta.id))),
            Err(CommunityError::MembershipApprovalRequired(_)) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// Publicação de canal para a tela.
fn post_of(
    m: &NewsletterMessage,
    mine: Option<&whatsapp_rust::features::NewsletterMyAddOns>,
) -> Option<ChannelPost> {
    let id = m
        .message_id
        .as_ref()
        .map(|i| i.to_string())
        .unwrap_or_else(|| format!("srv-{}", m.server_id));
    let ts = i64::try_from(m.timestamp).unwrap_or_default();
    let mut msg = match m.message.as_ref().map(content::parse) {
        Some(Parsed::Body(body)) => Store::plain_msg(&id, ts, &body),
        Some(_) => return None,
        None => Msg {
            id: id.clone(),
            ts,
            revoked: true,
            ..Msg::default()
        },
    };
    let votes: Vec<([u8; 32], u64)> = m.votes.iter().map(|v| (v.option_hash, v.count)).collect();
    let poll_counts = msg.poll.as_ref().map(|p| poll_counts(&p.options, &votes));
    // Meu voto: as opções cujo hash marquei.
    if let (Some(poll), Some(vote)) = (msg.poll.as_mut(), mine.and_then(|a| a.poll_vote.as_ref())) {
        let chosen: Vec<String> = poll
            .options
            .iter()
            .filter(|o| {
                vote.option_hashes
                    .contains(&whatsapp_rust::wacore::poll::compute_option_hash(o))
            })
            .cloned()
            .collect();
        if !chosen.is_empty() {
            poll.votes = vec![crate::content::Vote {
                voter: String::new(),
                options: chosen,
            }];
        }
    }
    msg.edited = m.last_edit_timestamp_ms.is_some();
    Some(ChannelPost {
        server_id: m.server_id,
        msg,
        counts: sorted_counts(m.reactions.iter().map(|r| (r.code.clone(), r.count))),
        my_reaction: mine
            .and_then(|a| a.reaction.as_ref())
            .map(|r| r.code.clone())
            .filter(|c| !c.is_empty()),
        poll_counts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_links_and_votes() {
        let code = Some("0029VaAbCd12".to_owned());
        assert_eq!(
            channel_code("https://whatsapp.com/channel/0029VaAbCd12"),
            code
        );
        assert_eq!(
            channel_code("HTTPS://WWW.WhatsApp.com/channel/0029VaAbCd12/?x=1"),
            code
        );
        assert_eq!(channel_code("0029VaAbCd12"), code);
        assert_eq!(channel_code("https://whatsapp.com/channel/../x"), None);
        assert_eq!(
            channel_code("https://evil.example/channel/0029VaAbCd12"),
            None
        );
        assert!(channel_jid("120363000000000001@newsletter").is_ok());
        assert!(channel_jid("120363000000000001@g.us").is_err());

        let options = vec!["Sim".to_owned(), "Não".to_owned()];
        let h = whatsapp_rust::wacore::poll::compute_option_hash("Não");
        assert_eq!(poll_counts(&options, &[(h, 3)]), vec![0, 3]);

        assert!(whatsapp_url("https://pps.whatsapp.net/v/t61/x.jpg?oh=1"));
        assert!(!whatsapp_url("http://pps.whatsapp.net/x.jpg"));
        assert!(!whatsapp_url("https://pps.whatsapp.net.evil.com/x.jpg"));
        assert!(!whatsapp_url("https://user@pps.whatsapp.net/x.jpg"));
        assert_eq!(
            sorted_counts(
                [
                    ("❤️".to_owned(), 2),
                    ("👍".to_owned(), 5),
                    ("".to_owned(), 9)
                ]
                .into_iter()
            ),
            vec![("👍".to_owned(), 5), ("❤️".to_owned(), 2)]
        );
    }
}
