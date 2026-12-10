//! Transcrição local de áudio (specs 58 e 59).
//!
//! Do arquivo ao texto: [`audio::decode_any`] reconhece o formato pelo
//! conteúdo e devolve mono a 16 kHz (Opus em Ogg por [`ogg::read`] e
//! [`audio::decode`]; MP3, AAC e WAV pelo `symphonia`), [`chunks::split`] corta
//! em trechos de até 28 s no ponto mais quieto e [`whisper::Engine`]
//! transcreve cada trecho. O áudio é dado externo: o app chama isto num
//! processo separado, com teto de memória e prazo.

pub mod audio;
pub mod chunks;
pub mod models;
pub mod ogg;
pub mod resample;
pub mod whisper;

pub use models::{model, Model, ModelFile, MODELS};
pub use whisper::{Engine, Lang};

/// Amostras por segundo que o Whisper recebe.
pub const RATE: usize = 16_000;
/// Áudio mais longo aceito (R8).
pub const MAX_SECONDS: usize = 30 * 60;
/// Arquivo de áudio maior aceito (spec 59, R6): cabe um WAV de 16 kHz com
/// [`MAX_SECONDS`]. Quem chama pode ter um limite menor (o WhatsApp tem).
pub const MAX_BYTES: usize = 64 * 1024 * 1024;
/// Texto mais longo devolvido, em caracteres (R8).
pub const MAX_TEXT: usize = 20_000;

/// Por que não deu para transcrever.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Não é de um formato aceito: Opus em Ogg, MP3, AAC ou WAV (spec 59,
    /// R4).
    Unsupported,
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
            Error::Unsupported => "unsupported",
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
            Error::Unsupported => write!(f, "not an accepted audio format"),
            Error::TooLong => write!(f, "audio over the limit"),
            Error::Corrupt => write!(f, "damaged audio"),
            Error::Model(e) => write!(f, "model: {e}"),
            Error::Engine(e) => write!(f, "engine: {e}"),
        }
    }
}

impl std::error::Error for Error {}

/// O começo do arquivo parece de um formato aceito (spec 59, R3): Ogg,
/// WAV, MP3 (com ou sem ID3), AAC solto (ADTS) ou MP4. Só a triagem, para
/// quem chama recusar cedo; quem decide é [`audio::decode_any`].
pub fn looks_like_audio(bytes: &[u8]) -> bool {
    ogg::is_ogg(bytes)
        || (bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE")
        || bytes.starts_with(b"ID3")
        || (bytes.len() >= 12 && &bytes[4..8] == b"ftyp")
        || (bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] & 0xE0 == 0xE0)
}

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
    fn the_start_of_the_file_tells_what_may_be_audio() {
        for audio in [
            &b"OggS\x00\x02"[..],
            b"RIFF\x24\x00\x00\x00WAVEfmt ",
            b"ID3\x04\x00",
            b"\x00\x00\x00\x20ftypM4A \x00",
            b"\xFF\xFB\x90\x64",
            b"\xFF\xF1\x50\x80",
        ] {
            assert!(looks_like_audio(audio), "{audio:?}");
        }
        for other in [
            &b""[..],
            b"%PDF-1.7",
            b"PK\x03\x04",
            b"RIFF\x24\x00\x00\x00AVI LIST",
            b"\xFF\xD8\xFF\xE0",
            b"<html>",
        ] {
            assert!(!looks_like_audio(other), "{other:?}");
        }
    }

    #[test]
    fn clamp_text_keeps_whole_chars() {
        assert_eq!(clamp_text("  olá  "), "olá");
        let long = "ã".repeat(MAX_TEXT + 5);
        let cut = clamp_text(&long);
        assert_eq!(cut.chars().count(), MAX_TEXT);
    }
}
