use std::fmt;

/// Motivo de uma falha. O texto para a pessoa fica no app (idioma, spec 20).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Não é um pacote zip (nem `.xlsx`).
    NotXlsx,
    /// Arquivo do Office protegido por senha (contêiner OLE cifrado).
    Encrypted,
    /// Passa do limite descompactado (spec 35 R22).
    TooLarge,
    /// Pacote ou XML inválido; o texto diz onde.
    Corrupt(String),
    /// Aba inexistente.
    NoSheet,
    /// Célula fora dos limites do Excel (1 048 576 linhas × 16 384 colunas).
    OutOfRange,
    /// Texto acima de 32 767 caracteres ou fórmula acima de 8 192 (limites do
    /// Excel).
    TooLong,
    /// Fórmula vazia (`=` sozinho).
    EmptyFormula,
    /// Fórmula que o analisador não entende; `pos` em bytes no texto.
    BadFormula { pos: usize },
    /// A célula é a mestre de uma fórmula compartilhada do Excel; editá-la
    /// apagaria a fórmula das outras células (etapa 2 resolve).
    SharedFormulaMaster { row: u32, col: u32 },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotXlsx => write!(f, "not an xlsx package"),
            Error::Encrypted => write!(f, "password-protected file"),
            Error::TooLarge => write!(f, "uncompressed size over the limit"),
            Error::Corrupt(why) => write!(f, "corrupt file: {why}"),
            Error::NoSheet => write!(f, "sheet not found"),
            Error::OutOfRange => write!(f, "cell out of range"),
            Error::TooLong => write!(f, "cell content over the Excel limit"),
            Error::EmptyFormula => write!(f, "empty formula"),
            Error::BadFormula { pos } => write!(f, "invalid formula at {pos}"),
            Error::SharedFormulaMaster { row, col } => {
                write!(
                    f,
                    "{}{row} holds a shared formula",
                    crate::xml::col_name(*col)
                )
            }
        }
    }
}

impl std::error::Error for Error {}

pub(crate) fn corrupt(why: impl fmt::Display) -> Error {
    Error::Corrupt(why.to_string())
}
