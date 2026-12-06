//! Documentos do Papeo (spec 35). Rust puro, sem Tauri, para ser testado em
//! qualquer máquina.
//!
//! Etapa 1: abrir um `.xlsx`, expor as células num modelo compacto, aceitar
//! edições e gravar alterando só o que mudou. Tudo o que a pessoa não editou
//! (outras partes do pacote, células, gráficos, validação, filtros) sai byte a
//! byte igual.

mod calc;
mod csv;
pub mod docx;
mod error;
pub mod fonts;
pub mod formula;
mod grid;
pub mod numfmt;
mod package;
mod read;
mod sheet_layout;
mod structure;
mod styles;
mod ui;
mod workbook;
mod write;
mod xml;

pub use csv::{csv_separator, csv_to_xlsx, MAX_CSV_BYTES};
pub use error::{Blocked, Error};
pub use formula::Locale;
pub use grid::{CellValue, FormulaKind};
pub use sheet_layout::Area;
pub use ui::{blank_xlsx, offset_formula, parse_input, Shown, Typed};
pub use workbook::{
    CellStyle, CellView, FormatChange, HAlign, Input, SpillWhy, StructureWarning, VAlign, Workbook,
    MAX_CELLS, MAX_FORMAT_CELLS, MAX_FORMULA_CHARS, MAX_TEXT_CHARS, MAX_UNCOMPRESSED,
};
pub use xml::{col_name, parse_ref};
