//! Leitor de PDF do Papeo (spec 36). Rust puro, sem Tauri, para ser testado
//! em qualquer máquina.
//!
//! Abre o PDF (erros claros: não é PDF, pede senha, senha errada, proteção
//! não suportada, grande demais, corrompido), com a senha da spec 46,
//! desenha páginas pelo `hayro`, extrai o texto (palavras com retângulos, linhas
//! em ordem lógica com bidi), busca sem acento e sem caixa, e lê sumário e links.
//! A leitura nunca altera o arquivo; a edição (spec 37, módulo `edit`) monta
//! um arquivo novo a partir do original e de uma lista de operações. Páginas são lidas sob demanda e nada é
//! desenhado nem extraído de antemão, mas o hayro retém o conteúdo
//! decodificado das páginas já lidas: o `Document` cresce com elas. A busca em
//! todas as páginas usa um `Pdf` próprio, recriado a cada 50 páginas, para não
//! reter o documento inteiro (R17).

mod annots;
mod document;
pub mod edit;
mod error;
mod extract;
mod forms;
mod outline;
mod protection;
mod search;
mod text;

pub use annots::PageAnnotation;
pub use document::{Document, Rendered, MAX_BYTES, MAX_PIXELS};
pub use error::Error;
pub use forms::{FieldKind, FieldOption, FieldWidget, FormField};
pub use outline::{Link, LinkTarget, OutlineItem};
pub use protection::{Password, Perm, Permissions, Protection};
pub use search::{find_in_text, Hit, Query};
pub use text::{build_page_text, Glyph, Line, PageText, Word};
