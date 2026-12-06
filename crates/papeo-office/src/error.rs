use std::fmt;

/// Motivo de uma falha. O texto para a pessoa fica no app (idioma, spec 20).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Não é um pacote zip (nem `.xlsx`).
    NotXlsx,
    /// Arquivo do Office protegido por senha (contêiner OLE cifrado).
    Encrypted,
    /// Não é um documento do Word `.docx` (spec 50 R20).
    NotDocx,
    /// Documento do Word no formato antigo (`.doc`, binário).
    OldWord,
    /// Documento com macros (`.docm`, `.dotm` ou `vbaProject.bin`).
    MacroEnabled,
    /// Passa do limite descompactado (spec 35 R22).
    TooLarge,
    /// Edição de documento de texto que não bate com o documento aberto
    /// (spec 50); o texto diz o quê. Nada é gravado.
    BadEdit(String),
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
    /// Operação de estrutura que o Excel também recusa (ou que o Papeo não
    /// sabe fazer sem perda).
    Blocked(Blocked),
    /// Nome de aba que o Excel não aceita (vazio, mais de 31 caracteres,
    /// `[]:*?/\`, apóstrofo nas pontas, "History").
    BadSheetName,
    /// Já existe aba com esse nome (sem diferença de caixa).
    SheetNameTaken,
}

/// Por que a inserção/exclusão foi recusada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    /// Atingiria só parte de uma fórmula de matriz.
    ArrayFormula,
    /// Colunas no meio de uma tabela, a linha de cabeçalho ou todas as linhas
    /// de dados dela.
    Table,
    /// Empurraria células com dados para fora da planilha.
    DataAtEdge,
    /// Mescla sobre outra mescla.
    Merge,
    /// A pasta precisa de ao menos uma aba de planilha.
    LastSheet,
    /// Célula derramada de uma matriz dinâmica: só a origem se edita
    /// (spec 45, R11).
    Spill,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotXlsx => write!(f, "not an xlsx package"),
            Error::Encrypted => write!(f, "password-protected file"),
            Error::NotDocx => write!(f, "not a docx package"),
            Error::OldWord => write!(f, "old binary Word document (.doc)"),
            Error::MacroEnabled => write!(f, "document with macros"),
            Error::TooLarge => write!(f, "uncompressed size over the limit"),
            Error::Corrupt(why) => write!(f, "corrupt file: {why}"),
            Error::BadEdit(why) => write!(f, "invalid edit: {why}"),
            Error::NoSheet => write!(f, "sheet not found"),
            Error::OutOfRange => write!(f, "cell out of range"),
            Error::TooLong => write!(f, "cell content over the Excel limit"),
            Error::EmptyFormula => write!(f, "empty formula"),
            Error::BadFormula { pos } => write!(f, "invalid formula at {pos}"),
            Error::BadSheetName => write!(f, "invalid sheet name"),
            Error::SheetNameTaken => write!(f, "sheet name already used"),
            Error::Blocked(b) => write!(f, "structure change blocked: {b:?}"),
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
