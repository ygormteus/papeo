//! Núcleo do Papeo: modelo dos serviços, configurações, persistência e regras
//! puras (não perturbe, nomes de arquivo, não lidas). Não depende do Tauri,
//! para ser testado em qualquer máquina.

pub mod address_book;
pub mod assistant;
pub mod auto_backup;
pub mod cloud_files;
pub mod communication;
pub mod diagnostic;
#[cfg(any(test, feature = "fake"))]
pub mod fake_imap;
pub mod i18n;
pub mod invitation;
pub mod mail;
pub mod mail_cache;
pub mod mail_offline;
mod mail_parts;
pub mod mail_rules;
pub mod mail_schedule;
pub mod mail_search;
pub mod mailbox;
mod organizer;
mod pin;
pub mod prefetch;
mod privacy;
pub mod probes;
mod service;
mod settings;
pub mod signature;
pub mod silence;
pub mod social;
mod store;
pub mod sync;
pub mod talk;
pub mod talk_labels;
pub mod update;
pub mod usage;
mod util;

pub use i18n::{tr, trf, Lang, Language};
pub use organizer::{
    clean_chat, encode_organizer, is_date, is_item_id, load_organizer, new_item_id, save_organizer,
    Contact, ContactRef, Organizer, Repeat, Task, TaskInput, CHAT_MAX, NOTE_MAX, TASK_TEXT_MAX,
};
pub use pin::{check_pin, pin_wait_secs, LockPin, PIN_MAX, PIN_MIN};
pub use privacy::{
    is_microsoft_login, is_session_id, new_session, notification_text, recent_text, same_site,
    session_from_bytes, NotificationPreview,
};
pub use service::{
    clamp_zoom, normalize_color, normalize_emoji, normalize_name, unique_name, MediaPolicy,
    MemoryPolicy, Service, ServiceContext, ServiceKind, SLACK_TEAMS_MEASURED, ZOOM_MAX, ZOOM_MIN,
};
pub use settings::{
    clean_author, should_notify, AppLock, Appearance, AttachmentMode, ComposeMode, LinkTarget,
    MemoryProfile, Mode, ModeChoice, ModeOverride, QuickReply, QuietHours, Settings, UpdatePrefs,
    VoiceCapture, WorkHours, ANNOTATION_AUTHOR_MAX, DND_FOREVER, LOCK_MAX_MINUTES,
    MAIL_UNDO_CHOICES, MAIL_UNDO_DEFAULT,
};
pub use silence::{SilenceLog, SilenceSummary, SilencedAccount};
pub use store::{
    encode_config, export_backup, load, load_guarded, read_backup, save, write_atomic, Backup,
    Config, STORE_VERSION,
};
pub use util::{
    attachment_view, clip, create_unique, create_unique_dir, parse_unread, safe_file_name,
    unique_path, AttachmentView,
};
