//! WhatsApp pelo leitor do Papeo (spec 52): cliente nativo do protocolo
//! multi-dispositivo do WhatsApp Web, pela biblioteca `whatsapp-rust`
//! (cliente não oficial). O Papeo vira mais um aparelho conectado da conta.
//!
//! Este crate não conhece o Tauri nem frases da interface: entrega eventos
//! e dados; o app traduz e mostra.

pub mod cache;
pub mod content;
pub mod event;
pub mod http;
pub mod ogg;
pub mod qr;
pub mod session;
pub mod store;

pub use content::{Body, Card, CardPhone, Geo, Kind, LinkPreview, Parsed, Poll, Quote, Vote};
pub use event::{Activity, History, HistoryChat, Incoming, WaEvent};
pub use session::{
    chat_jid, phone_digits, ChatInfo, ChatOp, Downloaded, MediaTarget, MsgKey, Options,
    Participant, Session, Sink,
};
pub use store::{Change, ChatView, Found, Msg, Status, Store};
