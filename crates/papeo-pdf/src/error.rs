use std::fmt;

/// Motivo de uma falha. O texto para a pessoa fica no app (idioma, spec 20).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Não é um PDF (falta o cabeçalho `%PDF-`).
    NotPdf,
    /// Pede senha de abertura (spec 36: fica para uma próxima versão).
    Encrypted,
    /// Arquivo acima de `MAX_BYTES` (R14) ou imagem acima de `MAX_PIXELS`.
    TooLarge,
    /// PDF ilegível; o texto diz o que falhou.
    Corrupt(String),
    /// O documento não tem nenhuma página.
    NoPage,
    /// Página fora do documento (índice base 0).
    PageOutOfRange(usize),
    /// Escala que não é um número positivo e finito.
    BadScale,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotPdf => write!(f, "not a PDF file"),
            Error::Encrypted => write!(f, "password-protected file"),
            Error::TooLarge => write!(f, "size over the limit"),
            Error::Corrupt(why) => write!(f, "corrupt file: {why}"),
            Error::NoPage => write!(f, "document has no pages"),
            Error::PageOutOfRange(i) => write!(f, "page {i} out of range"),
            Error::BadScale => write!(f, "invalid scale"),
        }
    }
}

impl std::error::Error for Error {}
