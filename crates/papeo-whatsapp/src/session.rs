//! Uma sessão do WhatsApp (spec 52, R1–R3): abre a pasta da conta, liga o
//! cliente da biblioteca (SQLite, WebSocket, HTTP do Papeo, presença
//! manual, nome "Papeo") e entrega os eventos já no formato do Papeo.

use crate::content::{self, Parsed};
use crate::event::{self, Incoming, WaEvent};
use crate::http::ReqwestHttp;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use whatsapp_rust::pair_code::PairCodeOptions;
use whatsapp_rust::prelude::*;
use whatsapp_rust::transport::TokioWebSocketTransportFactory;
use whatsapp_rust::wacore::store::DevicePropsOverride;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::PresencePolicy;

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
    handle: Mutex<Option<BotHandle>>,
}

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
                }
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
        let mut builder = Bot::builder()
            .with_backend(store)
            .with_transport_factory(TokioWebSocketTransportFactory::new())
            .with_http_client(ReqwestHttp::new()?)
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
                translate(&event, per_chat, &events);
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
            handle: Mutex::new(Some(handle)),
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
        let jid = chat_jid(chat)?;
        let sent = self
            .client
            .send_text(jid, text)
            .await
            .map_err(|e| e.to_string())?;
        Ok(sent.message_id.to_string())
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
