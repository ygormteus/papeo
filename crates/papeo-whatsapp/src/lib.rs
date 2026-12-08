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
pub mod qr;
pub mod session;
pub mod store;

pub use content::{Body, Kind, Parsed, Quote};
pub use event::{History, HistoryChat, Incoming, WaEvent};
pub use session::{
    chat_jid, phone_digits, ChatOp, Downloaded, MediaTarget, MsgKey, Options, Session, Sink,
};
pub use store::{Change, ChatView, Msg, Store};
