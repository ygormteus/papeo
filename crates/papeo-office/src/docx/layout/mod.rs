//! Motor de páginas do `.docx` (spec 50 R18): o modelo em páginas e as
//! páginas em PDF, sem Tauri. As fontes vêm das pastas que o app passa (as
//! do sistema; nos testes, fontes livres fixas) e uma fonte de reserva.
//! O mesmo documento com as mesmas fontes dá o mesmo PDF.

mod font;
mod image;
mod page;
mod pdf;
mod text;

use super::{Document, KeptKind};
use font::Pick;

pub use font::{BadFallback, FontBook};

/// Cor RGB (preto por padrão).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Rgb(pub(crate) u8, pub(crate) u8, pub(crate) u8);

/// Glifo posicionado (pontos). `text` é o texto do aglomerado no primeiro
/// glifo dele (vazio nos outros), para o PDF devolver o texto.
#[derive(Clone)]
pub(crate) struct Glyph {
    pub(crate) id: u16,
    pub(crate) adv: f32,
    pub(crate) dx: f32,
    pub(crate) dy: f32,
    pub(crate) text: String,
    pub(crate) space: bool,
}

/// Desenho, com a origem no canto de cima à esquerda.
#[derive(Clone)]
pub(crate) enum Op {
    Text {
        x: f32,
        /// Linha de base.
        y: f32,
        pick: Pick,
        size: f32,
        color: Rgb,
        glyphs: Vec<Glyph>,
    },
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Rgb,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        w: f32,
        color: Rgb,
    },
    Image {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        part: String,
    },
    Link {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        /// Endereço externo ou `#nome` de um marcador do documento.
        url: String,
    },
    /// Posição de um marcador, alvo dos links `#nome`.
    Dest { x: f32, y: f32, name: String },
}

impl Op {
    pub(crate) fn shift(&mut self, dx: f32, dy: f32) {
        match self {
            Op::Text { x, y, .. }
            | Op::Rect { x, y, .. }
            | Op::Image { x, y, .. }
            | Op::Link { x, y, .. }
            | Op::Dest { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Op::Line { x1, y1, x2, y2, .. } => {
                *x1 += dx;
                *x2 += dx;
                *y1 += dy;
                *y2 += dy;
            }
        }
    }
}

/// Opções da exportação.
pub struct PdfOptions<'a> {
    /// Título (o nome do arquivo, sem extensão).
    pub title: &'a str,
    /// Idioma do documento (`pt-BR`).
    pub lang: &'a str,
    /// Nome mostrado no lugar de conteúdo travado sem resultado gravado
    /// (spec 50 R12), no idioma do app.
    pub label: &'a dyn Fn(&KeptKind) -> String,
}

/// Erro da exportação: uma fonte não pôde ir em subconjunto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfError {
    pub font: String,
}

/// O documento em PDF paginado (spec 50 R18).
pub fn to_pdf(doc: &Document, book: &FontBook, opts: &PdfOptions) -> Result<Vec<u8>, PdfError> {
    let ctx = text::Ctx {
        book,
        doc,
        tab: doc.default_tab() as f32 * text::PT_PER_TWIP,
        fields: text::Fields::default(),
        label: opts.label,
    };
    let pages = page::paginate(&ctx);
    pdf::write(doc, &pages, opts.title, opts.lang).map_err(|e| PdfError { font: e.0 })
}
