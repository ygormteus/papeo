//! WhatsApp pelo leitor do Papeo (spec 52): cliente nativo do protocolo
//! multi-dispositivo do WhatsApp Web, pela biblioteca `whatsapp-rust`
//! (cliente não oficial). O Papeo vira mais um aparelho conectado da conta.
//!
//! Este crate não conhece o Tauri nem frases da interface: entrega eventos
//! e dados; o app traduz e mostra.

pub mod audience;
pub mod cache;
pub mod content;
pub mod event;
pub mod http;
pub mod ogg;
pub mod qr;
pub mod session;
pub mod store;

pub use audience::{recipients, AudienceMode, AudienceProblem, Person, RECIPIENTS_MAX};
pub use content::{Body, Card, CardPhone, Geo, Kind, LinkPreview, Parsed, Poll, Quote, Vote};
pub use event::{Activity, History, HistoryChat, Incoming, WaEvent};
pub use session::{
    chat_jid, invite_code, person_jid, phone_digits, ChatInfo, ChatOp, ChatSetting, CreatedPoll,
    Downloaded, GroupBrief, GroupPreview, GroupSettings, JoinRequest, MediaTarget, MemberFailure,
    MemberOp, MsgKey, NewGroup, Options, Participant, Profile, Session, Sink, EPHEMERAL_CHOICES,
};
pub use session::{
    CallAudio, CallOffer, CallOutcome, CallProblem, CallState, CALL_FRAME, RING_SECS,
};
pub use store::{
    CallLine, Change, ChatView, Contact, Found, Label, LabelError, LabelView, Msg, Status, Store,
    Story, StoryAuthor, Viewer, LABELS_MAX, LABEL_AUDIO_MAX, LABEL_NAME_MAX, LABEL_NOTE_MAX,
    STATUS_JID, STATUS_TTL, TRANSCRIPT_MAX,
};
