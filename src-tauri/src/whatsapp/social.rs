//! Status, canais e comunidades no leitor (spec 52, etapa 7, R60–R66).
//!
//! Locks como no resto do módulo: registro, depois guarda; nunca o registro
//! com um guarda pego, nem guarda durante rede.

use super::*;
use papeo_whatsapp::session::{ChannelInfo, ChannelPost, StatusMedia};
use papeo_whatsapp::{AudienceMode, AudienceProblem, Story};

/// Status mudaram (`{ id }`): a tela pede `wa_statuses`.
pub const STATUS_EVENT: &str = "papeo://wa-status";
/// Canal aberto: publicação nova ou contagens (`{ id, channel, kind, … }`).
pub const CHANNEL_EVENT: &str = "papeo://wa-channel";

/// Texto e legenda de status (R61).
const STATUS_TEXT_MAX: usize = 700;
/// Vídeo de status (R61).
const STATUS_VIDEO_SECS: u32 = 60;
/// Miniatura enviada com foto e vídeo de status.
const STATUS_THUMB_MAX: usize = 64 * 1024;
/// Publicações de canal por vez (R63).
const CHANNEL_PAGE: u32 = 30;
/// Cores de fundo do status de texto, na ordem da tela (R61).
const STATUS_COLORS: [u32; 8] = [
    0x1e6e4f, 0x7e57c2, 0xc2185b, 0x00838f, 0xef6c00, 0x5d4037, 0x283593, 0x455a64,
];
/// Renovação da escuta do canal aberto: entre 30 s e 10 min.
const WATCH_MIN: u64 = 30;
const WATCH_MAX: u64 = 600;
/// Enquetes de canal lembradas para contar votos ao vivo.
const POLLS_MAX: usize = 2000;

/// Um status para a tela.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusItemView {
    #[serde(flatten)]
    pub msg: Msg,
    pub background: Option<String>,
    pub seen: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub viewers: Vec<ViewerView>,
    pub deletable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerView {
    pub jid: String,
    pub name: Option<String>,
    pub at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusAuthorView {
    pub jid: String,
    pub name: Option<String>,
    pub phone: Option<String>,
    pub items: Vec<StatusItemView>,
    pub unseen: usize,
    pub last: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusFeedView {
    pub authors: Vec<StatusAuthorView>,
    pub mine: Vec<StatusItemView>,
}

/// Para quem vai o status (R61).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudienceView {
    pub mode: Option<AudienceMode>,
    pub count: Option<usize>,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelView {
    pub jid: String,
    pub name: String,
    pub description: Option<String>,
    pub subscribers: u64,
    pub verified: bool,
    pub muted: bool,
    pub role: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelPreviewView {
    #[serde(flatten)]
    pub channel: ChannelView,
    pub following: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CountView {
    pub emoji: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelPostView {
    #[serde(flatten)]
    pub msg: Msg,
    pub server_id: u64,
    pub counts: Vec<CountView>,
    pub my_reaction: Option<String>,
    pub poll_counts: Option<Vec<u64>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityView {
    pub jid: String,
    pub name: String,
    pub joined: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityGroupView {
    pub jid: String,
    pub name: String,
    pub size: Option<u32>,
    pub announcement: bool,
    pub member: bool,
}

/// Status a publicar, como a tela manda (R61).
#[derive(Debug, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum PostHead {
    Text {
        text: String,
        background: String,
    },
    Image {
        #[serde(default)]
        caption: Option<String>,
    },
    Video {
        #[serde(default)]
        caption: Option<String>,
        seconds: u32,
    },
}

/// Cabeçalho de `wa_status_post`: a conta, o status e o tamanho da
/// miniatura (os bytes vêm antes da mídia).
#[derive(Debug, Deserialize)]
struct StatusHead {
    id: String,
    post: PostHead,
    #[serde(default)]
    thumb: usize,
}

/// Ação num canal (R64, R65).
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ChannelAction {
    React {
        server_id: u64,
        emoji: String,
    },
    Vote {
        server_id: u64,
        options: Vec<String>,
    },
    Follow,
    Unfollow,
    Mute {
        on: bool,
    },
}

fn hex(argb: u32) -> String {
    format!("#{:06x}", argb & 0x00ff_ffff)
}

/// Um status para a tela; quem viu com conversa trancada só com "Trancadas"
/// aberta (R28).
fn item_view(s: &Store, open: bool, story: &Story) -> StatusItemView {
    StatusItemView {
        msg: story.msg.clone(),
        background: story.background.map(hex),
        seen: story.seen || story.msg.from_me,
        viewers: story
            .viewers
            .iter()
            .filter(|v| !hidden(s, open, &v.jid))
            .map(|v| ViewerView {
                name: s.person_name(&v.jid),
                jid: v.jid.clone(),
                at: v.at,
            })
            .collect(),
        deletable: story.deletable(),
    }
}

fn post_view(p: ChannelPost) -> ChannelPostView {
    ChannelPostView {
        msg: p.msg,
        server_id: p.server_id,
        counts: p
            .counts
            .into_iter()
            .map(|(emoji, count)| CountView { emoji, count })
            .collect(),
        my_reaction: p.my_reaction,
        poll_counts: p.poll_counts,
    }
}

fn channel_view(c: &ChannelInfo) -> ChannelView {
    ChannelView {
        jid: c.jid.clone(),
        name: c.name.clone(),
        description: c.description.clone(),
        subscribers: c.subscribers,
        verified: c.verified,
        muted: c.muted,
        role: c.role.clone(),
    }
}

/// Pessoa ou grupo com conversa trancada, por qualquer endereço, e
/// "Trancadas" fechada (R28, R60).
fn hidden(s: &Store, open: bool, jid: &str) -> bool {
    !open && s.person_locked(jid)
}

/// Recusa o que é de pessoa com conversa trancada e "Trancadas" fechada.
fn ensure_person(app: &AppHandle, id: &str, store: &Mutex<Store>, jid: &str) -> Result<(), String> {
    let locked = lock_store(store).person_locked(jid);
    if locked && !locked_open(app, id) {
        return Err(tr("Conversa trancada. Abra \"Trancadas\" para ver.").into());
    }
    Ok(())
}

// ---- Eventos da sessão

/// Status que chegou (R60, R62).
pub(super) fn on_status(app: &AppHandle, id: &str, store: &Mutex<Store>, inc: &Incoming) {
    if lock_store(store).add_status(inc, now()) {
        emit_ui(app, id, STATUS_EVENT, &serde_json::json!({ "id": id }));
    }
}

/// Alguém viu status meus (R62).
pub(super) fn on_status_viewed(
    app: &AppHandle,
    id: &str,
    store: &Mutex<Store>,
    ids: &[String],
    who: &str,
    at: i64,
) {
    let changed = {
        let mut s = lock_store(store);
        let mut changed = false;
        for i in ids {
            changed |= s.status_viewed(i, who, at);
        }
        changed
    };
    if changed {
        emit_ui(app, id, STATUS_EVENT, &serde_json::json!({ "id": id }));
    }
}

/// O canal que a tela tem aberto.
fn watched(app: &AppHandle, id: &str) -> Option<String> {
    let w = registry(app)?;
    let accounts = lock_accounts(&w);
    accounts.get(id).and_then(|a| a.watch.clone())
}

/// Publicação nova no canal aberto (R63).
pub(super) fn on_channel_post(app: &AppHandle, id: &str, channel: &str, post: ChannelPost) {
    if watched(app, id).as_deref() != Some(channel) || ensure_reader(app, id).is_err() {
        return;
    }
    if let (Some(poll), Some(w)) = (&post.msg.poll, registry(app)) {
        if let Some(acc) = lock_accounts(&w).get_mut(id) {
            remember_poll(acc, channel, post.server_id, &poll.options);
        };
    }
    emit_ui(
        app,
        id,
        CHANNEL_EVENT,
        &serde_json::json!({ "id": id, "channel": channel, "kind": "post", "post": post_view(post) }),
    );
}

/// Contagens novas no canal aberto (R63).
pub(super) fn on_channel_counts(
    app: &AppHandle,
    id: &str,
    channel: &str,
    updates: Vec<papeo_whatsapp::session::ChannelCounts>,
) {
    if watched(app, id).as_deref() != Some(channel) || ensure_reader(app, id).is_err() {
        return;
    }
    let polls: HashMap<u64, Vec<String>> = {
        let Some(w) = registry(app) else {
            return;
        };
        let accounts = lock_accounts(&w);
        let Some(acc) = accounts.get(id) else {
            return;
        };
        updates
            .iter()
            .filter_map(|u| {
                acc.channel_polls
                    .get(&(channel.to_owned(), u.server_id))
                    .map(|o| (u.server_id, o.clone()))
            })
            .collect()
    };
    for u in updates {
        let poll_counts = polls
            .get(&u.server_id)
            .map(|options| papeo_whatsapp::session::poll_counts(options, &u.votes));
        let counts: Vec<CountView> = u
            .counts
            .into_iter()
            .map(|(emoji, count)| CountView { emoji, count })
            .collect();
        emit_ui(
            app,
            id,
            CHANNEL_EVENT,
            &serde_json::json!({
                "id": id,
                "channel": channel,
                "kind": "counts",
                "serverId": u.server_id,
                "counts": counts,
                "pollCounts": poll_counts,
            }),
        );
    }
}

/// Opções das enquetes vistas nos canais, para contar os votos que chegam
/// pelo hash (até `POLLS_MAX`; passou disso, recomeça).
fn remember_poll(acc: &mut Account, channel: &str, server_id: u64, options: &[String]) {
    let key = (channel.to_owned(), server_id);
    if acc.channel_polls.len() >= POLLS_MAX && !acc.channel_polls.contains_key(&key) {
        acc.channel_polls.clear();
    }
    acc.channel_polls.insert(key, options.to_vec());
}

// ---- Status (R60–R62)

/// Status dos contatos e os meus (R60, R62).
pub fn statuses(app: &AppHandle, id: &str) -> Result<StatusFeedView, String> {
    ensure_reader(app, id)?;
    let open = locked_open(app, id);
    let store = store_of(app, id)?;
    let mut s = lock_store(&store);
    let (authors, mine) = s.statuses(now());
    let authors = authors
        .into_iter()
        .filter(|a| !hidden(&s, open, &a.jid))
        .map(|a| StatusAuthorView {
            items: a.items.iter().map(|i| item_view(&s, open, i)).collect(),
            jid: a.jid,
            name: a.name,
            phone: a.phone,
            unseen: a.unseen,
            last: a.last,
        })
        .collect();
    let mine = mine.iter().map(|i| item_view(&s, open, i)).collect();
    Ok(StatusFeedView { authors, mine })
}

/// Vi um status (R60): avisa quem postou, uma vez.
pub async fn status_seen(
    app: &AppHandle,
    id: &str,
    author: &str,
    status: &str,
) -> Result<(), String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    ensure_person(app, id, &store, author)?;
    let first = lock_store(&store).status_seen(author, status);
    if !first {
        return Ok(());
    }
    if let Ok(session) = session_of(app, id) {
        let _ = tokio::time::timeout(LIGHT_TIMEOUT, session.status_seen(author, status)).await;
    }
    Ok(())
}

/// Foto ou vídeo de um status como `data:` (R60).
pub async fn status_media(app: &AppHandle, id: &str, status: &str) -> Result<String, String> {
    ensure_reader(app, id)?;
    let wipes = crate::lock::wipes();
    let store = store_of(app, id)?;
    let story = lock_store(&store)
        .status(status)
        .cloned()
        .ok_or(tr("Status não encontrado."))?;
    if !story.msg.from_me {
        ensure_person(app, id, &store, &story.author)?;
    }
    if !matches!(story.msg.kind, Kind::Image | Kind::Video) {
        return Err(tr("Esta mensagem não tem arquivo para baixar.").into());
    }
    if story.msg.size.is_some_and(|n| n > DATA_MAX) {
        return Err(tr("Arquivo grande demais para abrir pelo Papeo.").into());
    }
    let raw = story
        .msg
        .media
        .as_deref()
        .and_then(|b| B64.decode(b).ok())
        .ok_or(tr("Esta mensagem não tem arquivo para baixar."))?;
    let session = session_of(app, id)?;
    let bytes = tokio::time::timeout(MEDIA_TIMEOUT, session.status_media(&raw, DATA_MAX))
        .await
        .map_err(|_| tr("O WhatsApp demorou demais para entregar o arquivo."))?
        .map_err(|e| trf("Não deu para baixar o arquivo: {erro}", &[("erro", &e)]))?;
    if crate::lock::wipes() != wipes || ensure_reader(app, id).is_err() {
        return Err(tr("A conta mudou durante o download. Tente de novo.").into());
    }
    let mime = safe_mime(story.msg.kind, story.msg.mime.as_deref());
    Ok(format!("data:{mime};base64,{}", B64.encode(&bytes)))
}

/// Destinatários do próximo status (R61), ou o modo e por que não dá.
async fn audience(
    app: &AppHandle,
    id: &str,
) -> Result<(AudienceMode, Vec<String>), (Option<AudienceMode>, String)> {
    let fail = |mode: Option<AudienceMode>, msg: &str| Err((mode, msg.to_owned()));
    let Ok(session) = session_of(app, id) else {
        return fail(None, tr("Sem conexão com o WhatsApp."));
    };
    let Some((mode, list)) = session.status_privacy() else {
        return fail(
            None,
            tr("A privacidade do status ainda não chegou do celular. Abra o WhatsApp no celular e tente de novo."),
        );
    };
    if matches!(mode, AudienceMode::CloseFriends | AudienceMode::Custom) {
        return fail(
            Some(mode),
            tr("O status está para \"Amigos próximos\" ou uma lista personalizada: publique pelo celular."),
        );
    }
    let Ok(store) = store_of(app, id) else {
        return fail(Some(mode), tr("Conta não encontrada."));
    };
    // Bloqueados nunca recebem; sem a lista, não publica.
    let Ok(Ok(blocked)) = tokio::time::timeout(LIGHT_TIMEOUT, session.blocked()).await else {
        return fail(
            Some(mode),
            tr("Não deu para conferir os contatos bloqueados. Tente de novo."),
        );
    };
    let (contacts, list, blocked) = {
        let s = lock_store(&store);
        let contacts = if mode == AudienceMode::Only {
            Vec::new()
        } else {
            s.contact_addresses()
        };
        let list: Vec<Vec<String>> = list.iter().map(|j| s.addresses_of(j)).collect();
        let blocked: Vec<Vec<String>> = blocked.iter().map(|j| s.addresses_of(j)).collect();
        (contacts, list, blocked)
    };
    if mode != AudienceMode::Only && contacts.is_empty() {
        ask_contacts(app, id, &session);
        return fail(
            Some(mode),
            tr("A agenda do celular ainda não chegou. Tente de novo em instantes."),
        );
    }
    let resolve = async {
        let contacts = session.people_lids(contacts).await;
        let list = session.people_lids(list).await;
        let blocked = session.people_lids(blocked).await;
        (contacts, list, blocked)
    };
    let Ok((contacts, list, blocked)) =
        tokio::time::timeout(Duration::from_secs(60), resolve).await
    else {
        return fail(Some(mode), tr("O WhatsApp não confirmou a tempo."));
    };
    match papeo_whatsapp::recipients(mode, &contacts, &list, &blocked) {
        Ok(to) => Ok((mode, to)),
        Err(AudienceProblem::Unknown) => fail(Some(mode), tr("A privacidade do status ainda não chegou do celular.")),
        Err(AudienceProblem::Unsupported) => fail(
            Some(mode),
            tr("O status está para \"Amigos próximos\" ou uma lista personalizada: publique pelo celular."),
        ),
        Err(AudienceProblem::NoContacts) => fail(
            Some(mode),
            tr("A agenda do celular ainda não chegou. Tente de novo em instantes."),
        ),
        Err(AudienceProblem::Unresolved) => fail(
            Some(mode),
            tr("Não deu para conferir quem fica de fora do status: publique pelo celular."),
        ),
        Err(AudienceProblem::Empty) => fail(Some(mode), tr("Ninguém recebe o status com a privacidade escolhida.")),
        Err(AudienceProblem::TooMany(_)) => fail(
            Some(mode),
            tr("Gente demais para receber o status pelo Papeo: publique pelo celular."),
        ),
    }
}

/// Pede a agenda ao celular, uma vez por sessão.
fn ask_contacts(app: &AppHandle, id: &str, session: &Arc<Session>) {
    let first = registry(app).is_some_and(|w| {
        lock_accounts(&w)
            .get_mut(id)
            .is_some_and(|a| !std::mem::replace(&mut a.contacts_asked, true))
    });
    if first {
        let session = session.clone();
        tauri::async_runtime::spawn(async move {
            let _ = tokio::time::timeout(Duration::from_secs(120), session.resync_contacts()).await;
        });
    }
}

/// Para quem vai o próximo status (R61).
pub async fn status_audience(app: &AppHandle, id: &str) -> Result<AudienceView, String> {
    ensure_reader(app, id)?;
    Ok(match audience(app, id).await {
        Ok((mode, to)) => AudienceView {
            mode: Some(mode),
            count: Some(to.len()),
            problem: None,
        },
        Err((mode, problem)) => AudienceView {
            mode,
            count: None,
            problem: Some(problem),
        },
    })
}

/// JPEG pelos primeiros bytes.
fn is_jpeg(b: &[u8]) -> bool {
    b.starts_with(&[0xFF, 0xD8, 0xFF])
}

/// MP4 pelos primeiros bytes (`ftyp`).
fn is_mp4(b: &[u8]) -> bool {
    b.get(4..8) == Some(b"ftyp")
}

/// Legenda conferida (até 700 caracteres), ou nada.
fn caption_of(raw: Option<String>) -> Result<Option<String>, String> {
    match raw.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) if c.chars().count() > STATUS_TEXT_MAX => {
            Err(tr("A legenda pode ter até 700 caracteres.").into())
        }
        Some(c) => clean_text(c).map(Some),
        None => Ok(None),
    }
}

/// Publica um status (R61): o corpo traz o cabeçalho, a miniatura e a mídia.
pub async fn status_post(app: &AppHandle, body: &[u8]) -> Result<StatusItemView, String> {
    let (head, data): (StatusHead, _) = split_upload(body).ok_or(tr("Arquivo não encontrado."))?;
    let id = head.id.as_str();
    ensure_reader(app, id)?;
    if head.thumb > data.len() || head.thumb > STATUS_THUMB_MAX {
        return Err(tr("Arquivo não encontrado.").into());
    }
    let (thumb, bytes) = data.split_at(head.thumb);
    let (media, background) = match head.post {
        PostHead::Text { text, background } => {
            let text = text.trim();
            if text.is_empty() || text.chars().count() > STATUS_TEXT_MAX {
                return Err(tr("O status de texto precisa ter de 1 a 700 caracteres.").into());
            }
            let rgb = STATUS_COLORS
                .iter()
                .copied()
                .find(|c| hex(*c).eq_ignore_ascii_case(background.trim()))
                .ok_or(tr("Cor de fundo inválida."))?;
            let argb = 0xFF00_0000 | rgb;
            (
                StatusMedia::Text {
                    text: clean_text(text)?,
                    argb,
                },
                Some(argb),
            )
        }
        PostHead::Image { caption } => {
            if !is_jpeg(bytes) || !is_jpeg(thumb) {
                return Err(tr("A foto do status precisa ser JPEG.").into());
            }
            if bytes.len() as u64 > DATA_MAX {
                return Err(tr("A foto ou o vídeo do status pode ter até 16 MB.").into());
            }
            (
                StatusMedia::Image {
                    bytes: bytes.to_vec(),
                    thumb: thumb.to_vec(),
                    caption: caption_of(caption)?,
                },
                None,
            )
        }
        PostHead::Video { caption, seconds } => {
            if !is_mp4(bytes) || !is_jpeg(thumb) {
                return Err(tr("O vídeo do status precisa ser MP4.").into());
            }
            if bytes.len() as u64 > DATA_MAX {
                return Err(tr("A foto ou o vídeo do status pode ter até 16 MB.").into());
            }
            if seconds == 0 || seconds > STATUS_VIDEO_SECS {
                return Err(tr("O vídeo do status pode ter até 60 segundos.").into());
            }
            (
                StatusMedia::Video {
                    bytes: bytes.to_vec(),
                    thumb: thumb.to_vec(),
                    seconds,
                    caption: caption_of(caption)?,
                },
                None,
            )
        }
    };
    let store = store_of(app, id)?;
    let before = epoch(app, id);
    let session = session_of(app, id)?;
    // Primeiro o arquivo (o que demora); quem recebe é decidido depois,
    // logo antes de enviar, com a privacidade de agora (R61).
    let ready = tokio::time::timeout(MEDIA_TIMEOUT, session.status_upload(media))
        .await
        .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
        .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    ensure_reader(app, id)?;
    let (mode, to) = audience(app, id).await.map_err(|(_, problem)| problem)?;
    let (msg_id, raw, parsed) =
        tokio::time::timeout(MEDIA_TIMEOUT, session.status_send(ready, &to, mode))
            .await
            .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
            .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    if epoch(app, id) != before {
        return Err(tr("A conta mudou durante o envio.").into());
    }
    let ts = now();
    let mut msg = match &parsed {
        Some(body) => Store::plain_msg(&msg_id, ts, body),
        None => Msg {
            id: msg_id.clone(),
            ts,
            ..Msg::default()
        },
    };
    msg.from_me = true;
    if msg.has_media {
        msg.media = Some(B64.encode(&raw));
    }
    let story = Story {
        msg,
        background,
        seen: true,
        recipients: to,
        ..Story::default()
    };
    // Publicado: guarda já (para poder apagar), mesmo se a tela não puder
    // mais receber a resposta.
    lock_store(&store).add_my_status(story.clone(), ts);
    emit_ui(app, id, STATUS_EVENT, &serde_json::json!({ "id": id }));
    ensure_reader(app, id)?;
    let open = locked_open(app, id);
    let view = item_view(&lock_store(&store), open, &story.for_ui());
    Ok(view)
}

/// Apaga um status meu publicado pelo Papeo (R62).
pub async fn status_delete(app: &AppHandle, id: &str, status: &str) -> Result<(), String> {
    ensure_reader(app, id)?;
    let store = store_of(app, id)?;
    let story = lock_store(&store)
        .status(status)
        .filter(|s| s.msg.from_me)
        .cloned()
        .ok_or(tr("Status não encontrado."))?;
    if !story.deletable() {
        return Err(tr("Este status foi publicado pelo celular: apague por lá.").into());
    }
    let session = session_of(app, id)?;
    let before = epoch(app, id);
    let done = tokio::time::timeout(
        SEND_TIMEOUT,
        session.status_revoke(status, &story.recipients),
    )
    .await;
    refused(done)?;
    if epoch(app, id) == before {
        lock_store(&store).remove_my_status(status);
    }
    emit_ui(app, id, STATUS_EVENT, &serde_json::json!({ "id": id }));
    Ok(())
}

// ---- Canais (R63–R65)

/// Guarda os endereços das fotos dos canais (para `wa_channel_picture`).
fn remember_pictures(app: &AppHandle, id: &str, list: &[ChannelInfo]) {
    if let Some(w) = registry(app) {
        if let Some(acc) = lock_accounts(&w).get_mut(id) {
            for c in list {
                if let Some(url) = &c.picture {
                    if acc.channel_pics.len() < 2000 || acc.channel_pics.contains_key(&c.jid) {
                        acc.channel_pics.insert(c.jid.clone(), url.clone());
                    }
                }
            }
        };
    }
}

/// Canais que sigo (R63).
pub async fn channels(app: &AppHandle, id: &str) -> Result<Vec<ChannelView>, String> {
    ensure_reader(app, id)?;
    let session = session_of(app, id)?;
    let list = tokio::time::timeout(Duration::from_secs(30), session.channels())
        .await
        .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
        .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    ensure_reader(app, id)?;
    remember_pictures(app, id, &list);
    let mut out: Vec<ChannelView> = list.iter().map(channel_view).collect();
    out.sort_by_key(|c| c.name.to_lowercase());
    Ok(out)
}

/// Publicações do canal (R63): as 30 antes de `before` ou as mais novas.
pub async fn channel_messages(
    app: &AppHandle,
    id: &str,
    channel: &str,
    before: Option<u64>,
) -> Result<Vec<ChannelPostView>, String> {
    ensure_reader(app, id)?;
    let session = session_of(app, id)?;
    let posts = tokio::time::timeout(
        Duration::from_secs(30),
        session.channel_posts(channel, CHANNEL_PAGE, before),
    )
    .await
    .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
    .map_err(|e| trf("Não deu para abrir o canal: {erro}", &[("erro", &e)]))?;
    ensure_reader(app, id)?;
    if let Some(w) = registry(app) {
        if let Some(acc) = lock_accounts(&w).get_mut(id) {
            for p in &posts {
                if let Some(poll) = &p.msg.poll {
                    remember_poll(acc, channel, p.server_id, &poll.options);
                }
            }
        };
    }
    Ok(posts.into_iter().map(post_view).collect())
}

/// Canal aberto (`on`) ou fechado na tela (R63): escuta as novidades ao
/// vivo, renovando antes de vencer, até a tela trocar ou fechar. Fechar só
/// vale para o canal escutado (um "fechar" atrasado não desliga o canal
/// aberto depois).
pub fn channel_watch(app: &AppHandle, id: &str, channel: String, on: bool) -> Result<(), String> {
    if on {
        ensure_reader(app, id)?;
        papeo_whatsapp::session::channel_jid_ok(&channel)
            .then_some(())
            .ok_or(tr("Canal não encontrado."))?;
    }
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    let (seq, generation) = {
        let mut accounts = lock_accounts(&w);
        let acc = accounts.get_mut(id).ok_or(tr("Conta não encontrada."))?;
        let current = acc.watch.as_deref() == Some(channel.as_str());
        if on == current {
            return Ok(());
        }
        if !on {
            acc.watch = None;
            acc.watch_seq = acc.watch_seq.wrapping_add(1);
            return Ok(());
        }
        acc.watch = Some(channel.clone());
        acc.watch_seq = acc.watch_seq.wrapping_add(1);
        (acc.watch_seq, acc.generation)
    };
    let (app, id) = (app.clone(), id.to_owned());
    tauri::async_runtime::spawn(async move {
        let mine = |a: &Account| a.watch_seq == seq && a.generation == generation;
        loop {
            let still =
                registry(&app).is_some_and(|w| lock_accounts(&w).get(&id).is_some_and(mine));
            if !still {
                return;
            }
            if ensure_reader(&app, &id).is_err() {
                // App bloqueado ou conta fora do leitor: espera, sem
                // escutar; volta sozinho ao desbloquear (a tela não pede de
                // novo).
                tokio::time::sleep(Duration::from_secs(WATCH_MIN)).await;
                continue;
            }
            let secs = match session_of(&app, &id) {
                Ok(session) => {
                    match tokio::time::timeout(LIGHT_TIMEOUT, session.channel_watch(&channel)).await
                    {
                        Ok(Ok(secs)) => (secs * 4 / 5).clamp(WATCH_MIN, WATCH_MAX),
                        _ => WATCH_MIN,
                    }
                }
                Err(_) => WATCH_MIN,
            };
            tokio::time::sleep(Duration::from_secs(secs)).await;
        }
    });
    Ok(())
}

/// Emoji de reação conferido (vazio = tira).
fn reaction_ok(emoji: &str) -> bool {
    valid_emoji(emoji)
}

/// Reagir, votar, seguir, deixar de seguir ou silenciar (R64, R65).
pub async fn channel_act(
    app: &AppHandle,
    id: &str,
    channel: &str,
    action: ChannelAction,
) -> Result<(), String> {
    ensure_reader(app, id)?;
    let session = session_of(app, id)?;
    let done = match action {
        ChannelAction::React { server_id, emoji } => {
            if !reaction_ok(&emoji) {
                return Err(tr("Reação inválida.").into());
            }
            tokio::time::timeout(
                SEND_TIMEOUT,
                session.channel_react(channel, server_id, &emoji),
            )
            .await
        }
        ChannelAction::Vote { server_id, options } => {
            let mut seen = std::collections::HashSet::new();
            let ok = options.len() <= POLL_OPTIONS_MAX
                && options.iter().all(|o| {
                    !o.trim().is_empty() && o.chars().count() <= POLL_OPTION_MAX && seen.insert(o)
                });
            if !ok {
                return Err(tr("Voto inválido.").into());
            }
            tokio::time::timeout(
                SEND_TIMEOUT,
                session.channel_vote(channel, server_id, &options),
            )
            .await
        }
        ChannelAction::Follow => {
            tokio::time::timeout(SEND_TIMEOUT, session.channel_follow(channel, true)).await
        }
        ChannelAction::Unfollow => {
            tokio::time::timeout(SEND_TIMEOUT, session.channel_follow(channel, false)).await
        }
        ChannelAction::Mute { on } => {
            tokio::time::timeout(SEND_TIMEOUT, session.channel_mute(channel, on)).await
        }
    };
    refused(done)
}

/// Prévia do canal pelo link (R65).
pub async fn channel_preview(
    app: &AppHandle,
    id: &str,
    link: &str,
) -> Result<ChannelPreviewView, String> {
    ensure_reader(app, id)?;
    let code = papeo_whatsapp::session::channel_code(link).ok_or(tr("Link de canal inválido."))?;
    let session = session_of(app, id)?;
    let info = tokio::time::timeout(LIGHT_TIMEOUT, session.channel_preview(&code))
        .await
        .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
        .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    ensure_reader(app, id)?;
    remember_pictures(app, id, std::slice::from_ref(&info));
    let following = matches!(info.role.as_deref(), Some("subscriber" | "admin" | "owner"));
    Ok(ChannelPreviewView {
        channel: channel_view(&info),
        following,
    })
}

/// Foto ou vídeo de uma publicação de canal como `data:` (R63).
pub async fn channel_media(
    app: &AppHandle,
    id: &str,
    channel: &str,
    server_id: u64,
) -> Result<String, String> {
    ensure_reader(app, id)?;
    let wipes = crate::lock::wipes();
    let session = session_of(app, id)?;
    let bytes = tokio::time::timeout(
        MEDIA_TIMEOUT,
        session.channel_media(channel, server_id, DATA_MAX),
    )
    .await
    .map_err(|_| tr("O WhatsApp demorou demais para entregar o arquivo."))?
    .map_err(|e| trf("Não deu para baixar o arquivo: {erro}", &[("erro", &e)]))?;
    if crate::lock::wipes() != wipes || ensure_reader(app, id).is_err() {
        return Err(tr("A conta mudou durante o download. Tente de novo.").into());
    }
    let mime = image_mime(&bytes)
        .or_else(|| is_mp4(&bytes).then_some("video/mp4"))
        .ok_or(tr("Esta mensagem não tem arquivo para baixar."))?;
    Ok(format!("data:{mime};base64,{}", B64.encode(&bytes)))
}

/// Foto do canal como `data:`, ou nada (R63); cache como as fotos de
/// conversa.
pub async fn channel_picture(
    app: &AppHandle,
    id: &str,
    channel: &str,
) -> Result<Option<String>, String> {
    ensure_reader(app, id)?;
    if !papeo_whatsapp::session::channel_jid_ok(channel) {
        return Ok(None);
    }
    let w = registry(app).ok_or(tr("WhatsApp não iniciado."))?;
    let (url, generation) = {
        let accounts = lock_accounts(&w);
        let acc = accounts.get(id).ok_or(tr("Conta não encontrada."))?;
        if let Some((data, at)) = acc.avatars.get(channel) {
            if data.is_some() || at.elapsed() < AVATAR_RETRY {
                return Ok(data.clone());
            }
        }
        (acc.channel_pics.get(channel).cloned(), acc.generation)
    };
    let Some(url) = url else {
        return Ok(None);
    };
    let Ok(session) = session_of(app, id) else {
        return Ok(None);
    };
    let data =
        match tokio::time::timeout(Duration::from_secs(30), session.channel_picture(&url)).await {
            Ok(Ok(bytes)) => {
                image_mime(&bytes).map(|m| format!("data:{m};base64,{}", B64.encode(&bytes)))
            }
            _ => return Ok(None),
        };
    let mut accounts = lock_accounts(&w);
    if let Some(acc) = accounts.get_mut(id).filter(|a| a.generation == generation) {
        let size = data.as_ref().map_or(0, String::len);
        if acc.avatar_bytes + size > AVATARS_MAX {
            acc.avatars.clear();
            acc.avatar_bytes = 0;
        }
        acc.avatar_bytes += size;
        if let Some((old, _)) = acc
            .avatars
            .insert(channel.to_owned(), (data.clone(), Instant::now()))
        {
            acc.avatar_bytes = acc
                .avatar_bytes
                .saturating_sub(old.as_ref().map_or(0, String::len));
        }
    }
    Ok(data)
}

// ---- Comunidades (R66)

/// Comunidades de que participo (R66).
pub async fn communities(app: &AppHandle, id: &str) -> Result<Vec<CommunityView>, String> {
    ensure_reader(app, id)?;
    let session = session_of(app, id)?;
    let list = tokio::time::timeout(Duration::from_secs(30), session.communities())
        .await
        .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
        .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    ensure_reader(app, id)?;
    let open = locked_open(app, id);
    let store = store_of(app, id)?;
    let s = lock_store(&store);
    // Grupos trancados não contam com "Trancadas" fechada (R28).
    let mut out: Vec<CommunityView> = list
        .into_iter()
        .map(|c| CommunityView {
            joined: c.joined.iter().filter(|g| !hidden(&s, open, g)).count(),
            jid: c.jid,
            name: c.name,
        })
        .collect();
    drop(s);
    out.sort_by_key(|c| c.name.to_lowercase());
    Ok(out)
}

/// Grupos da comunidade (R66); grupo com conversa trancada só com
/// "Trancadas" aberta.
pub async fn community_groups(
    app: &AppHandle,
    id: &str,
    community: &str,
) -> Result<Vec<CommunityGroupView>, String> {
    ensure_reader(app, id)?;
    ensure_group(community)?;
    let session = session_of(app, id)?;
    let list = tokio::time::timeout(Duration::from_secs(30), session.community_groups(community))
        .await
        .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
        .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    ensure_reader(app, id)?;
    let open = locked_open(app, id);
    let store = store_of(app, id)?;
    let s = lock_store(&store);
    Ok(list
        .into_iter()
        .filter(|g| !hidden(&s, open, &g.jid))
        .map(|g| CommunityGroupView {
            jid: g.jid,
            name: g.name,
            size: g.size,
            announcement: g.announcement,
            member: g.member,
        })
        .collect())
}

/// Entra num grupo da comunidade (R66): a conversa, ou nada se ficou
/// esperando aprovação (ou se a conversa está trancada).
pub async fn community_join(
    app: &AppHandle,
    id: &str,
    community: &str,
    group: &str,
) -> Result<Option<String>, String> {
    ensure_reader(app, id)?;
    ensure_group(community)?;
    ensure_group(group)?;
    let store = store_of(app, id)?;
    let session = session_of(app, id)?;
    let before = epoch(app, id);
    let joined = tokio::time::timeout(SEND_TIMEOUT, session.community_join(community, group))
        .await
        .map_err(|_| tr("O WhatsApp não confirmou a tempo."))?
        .map_err(|e| trf("O WhatsApp recusou: {erro}", &[("erro", &e)]))?;
    let Some(chat) = joined else {
        return Ok(None);
    };
    if epoch(app, id) != before {
        return Err(tr("A conta mudou durante o envio.").into());
    }
    ensure_reader(app, id)?;
    papeo_whatsapp::chat_jid(&chat).map_err(|_| tr("Conversa não encontrada."))?;
    let open = locked_open(app, id);
    let visible = {
        let mut s = lock_store(&store);
        s.open_chat(&chat, now());
        !hidden(&s, open, &chat)
    };
    emit_chats(app, id);
    refresh_groups(app, id, true);
    Ok(visible.then_some(chat))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_colors_and_files() {
        assert_eq!(hex(0xFF1E_6E4F), "#1e6e4f");
        assert_eq!(STATUS_COLORS.len(), 8);
        assert!(is_jpeg(&[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(!is_jpeg(b"\x89PNG"));
        assert!(is_mp4(b"\0\0\0\x18ftypmp42"));
        assert!(!is_mp4(b"RIFF....WEBP"));
        let head: StatusHead = serde_json::from_str(
            r##"{"id":"svc","post":{"kind":"text","text":"oi","background":"#1e6e4f"},"thumb":0}"##,
        )
        .unwrap();
        assert!(matches!(head.post, PostHead::Text { .. }));
        let act: ChannelAction =
            serde_json::from_str(r#"{"op":"vote","serverId":7,"options":["A"]}"#).unwrap();
        assert!(matches!(act, ChannelAction::Vote { server_id: 7, .. }));
    }
}
