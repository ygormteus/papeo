//! Transcrição local de áudio (spec 58).
//!
//! Do arquivo ao texto: [`ogg::read`] tira os pacotes Opus do contêiner,
//! [`audio::decode`] os transforma em mono a 16 kHz, [`chunks::split`] corta
//! em trechos de até 28 s no ponto mais quieto e [`whisper::Engine`]
//! transcreve cada trecho. O áudio é dado externo: o app chama isto num
//! processo separado, com teto de memória e prazo.

pub mod audio;
pub mod chunks;
pub mod models;
pub mod ogg;
pub mod whisper;

pub use models::{model, Model, ModelFile, MODELS};
pub use whisper::{Engine, Lang};

/// Amostras por segundo que o Whisper recebe.
pub const RATE: usize = 16_000;
/// Áudio mais longo aceito (R8).
pub const MAX_SECONDS: usize = 30 * 60;
/// Arquivo de áudio maior aceito (R8).
pub const MAX_BYTES: usize = 16 * 1024 * 1024;
/// Texto mais longo devolvido, em caracteres (R8).
pub const MAX_TEXT: usize = 20_000;

/// Por que não deu para transcrever.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Não é Opus em Ogg (R8).
    NotOpus,
    /// Passa de [`MAX_SECONDS`] ou de [`MAX_BYTES`] (R8).
    TooLong,
    /// Ogg ou Opus danificado.
    Corrupt,
    /// O modelo não abriu (arquivo faltando, de outro tamanho ou ilegível).
    Model(String),
    /// O motor falhou no meio.
    Engine(String),
}

impl Error {
    /// Código curto para o app (vira a frase na tela).
    pub fn code(&self) -> &'static str {
        match self {
            Error::NotOpus => "notOpus",
            Error::TooLong => "tooLong",
            Error::Corrupt => "corrupt",
            Error::Model(_) => "model",
            Error::Engine(_) => "engine",
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotOpus => write!(f, "not Ogg/Opus audio"),
            Error::TooLong => write!(f, "audio over the limit"),
            Error::Corrupt => write!(f, "damaged audio"),
            Error::Model(e) => write!(f, "model: {e}"),
            Error::Engine(e) => write!(f, "engine: {e}"),
        }
    }
}

impl std::error::Error for Error {}

/// Corta o texto em [`MAX_TEXT`] caracteres, sem partir um caractere.
pub fn clamp_text(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(MAX_TEXT) {
        Some((at, _)) => text[..at].trim_end().to_string(),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_text_keeps_whole_chars() {
        assert_eq!(clamp_text("  olá  "), "olá");
        let long = "ã".repeat(MAX_TEXT + 5);
        let cut = clamp_text(&long);
        assert_eq!(cut.chars().count(), MAX_TEXT);
    }
}
