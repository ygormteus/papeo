//! Edição de PDF (spec 37). A janela não altera o arquivo a cada ação: guarda
//! uma lista de operações, e `build` monta o arquivo inteiro a partir do
//! original e da lista (prévia e gravação usam o mesmo caminho; desfazer é
//! tirar operações da lista).
//!
//! A gravação é por atualização incremental (R3): os bytes originais ficam
//! iguais e as mudanças vão no fim do arquivo. O `hayro` continua sendo o
//! porteiro: `build` parte de um `Document` que ele já abriu, o `lopdf` só
//! lê esse mesmo arquivo, e o resultado é reaberto pelo `hayro` antes de ser
//! devolvido (R28).
//!
//! Coordenadas: pontos no espaço da página como ela aparece na tela (origem
//! no topo, já com `/Rotate` e a caixa de recorte), o mesmo da camada de
//! texto.

mod annot;
mod embed;
mod field;
mod font;
mod geom;
mod pages;
mod protect;
mod retext;
mod stamp;

pub use embed::sans_font;
pub use pages::{extract, merge, MAX_PAGES, MAX_SIDE};
pub use protect::{apply as protect, Protect, MAX_PASSWORD};
pub use retext::{backgrounds, TextRun, MAX_REPLACE};
pub use stamp::{MAX_IMAGE_B64, MAX_TYPED};

use crate::document::Document;
use geom::{bbox, PageSpace};
use lopdf::{dictionary, Dictionary, IncrementalDocument, Object, ObjectId, Stream};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fmt;

/// Operações acima disso numa lista são recusadas.
pub const MAX_OPS: usize = 10_000;
/// Caracteres de um texto (nota, caixa, texto adicionado, autor).
pub const MAX_TEXT: usize = 10_000;
/// Caracteres somados de todos os textos da lista.
pub const MAX_TOTAL_TEXT: usize = 200_000;
/// Retângulos de uma marcação.
pub const MAX_RECTS: usize = 2_000;
/// Orçamento de desenho da lista inteira: cada ponto de tinta conta 1, cada
/// retângulo de marcação conta 4 e o de ondulado `SQUIGGLY_COST`.
pub const MAX_POINTS: usize = 200_000;
/// Custo de um retângulo de ondulado (até 200 segmentos).
pub(crate) const SQUIGGLY_COST: usize = 200;
/// Quanto um ponto pode passar da borda da página, em pontos.
const PAGE_MARGIN: f32 = 72.0;
/// Corpo do texto, em pontos.
pub(crate) const SIZE_RANGE: std::ops::RangeInclusive<f32> = 1.0..=200.0;
/// Espessura de traço, em pontos.
pub(crate) const WIDTH_RANGE: std::ops::RangeInclusive<f32> = 0.1..=100.0;
/// Prefixo dos recursos de fonte que o Papeo põe na página.
const FONT_KEY: &str = "PapeoHelv";

/// Cor RGB com componentes de 0 a 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rgb {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

/// Ponto na tela da página (pontos, origem no topo).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// Retângulo na tela da página: canto superior esquerdo, largura e altura.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MarkupKind {
    Highlight,
    Underline,
    StrikeOut,
    Squiggly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShapeKind {
    Rectangle,
    Ellipse,
}

/// O que a anotação desenha (R9, R10).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AnnotKind {
    /// Destacar, sublinhar, riscar, ondulado: um retângulo por trecho de
    /// linha selecionado.
    Markup { kind: MarkupKind, rects: Vec<Rect> },
    /// Ícone de nota com o canto superior esquerdo em `at`.
    Note { at: Point, text: String },
    /// Texto visível na página, quebrado na largura da caixa.
    TextBox {
        rect: Rect,
        text: String,
        size: f32,
        border: Option<f32>,
    },
    /// Desenho à mão livre.
    Ink {
        strokes: Vec<Vec<Point>>,
        width: f32,
    },
    Shape {
        kind: ShapeKind,
        rect: Rect,
        width: f32,
        fill: Option<Rgb>,
    },
    Line {
        from: Point,
        to: Point,
        width: f32,
        arrow: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub kind: AnnotKind,
    pub color: Rgb,
    /// Autor (R12); vazio fica sem `/T`.
    #[serde(default)]
    pub author: Option<String>,
}

/// O que a assinatura visual desenha (R17). Pontos do traço de 0 a 1 no
/// retângulo do carimbo (origem no topo).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Mark {
    Ink {
        strokes: Vec<Vec<Point>>,
        width: f32,
    },
    /// Nome na fonte manuscrita embutida.
    Typed { text: String },
    /// PNG em base64.
    Image { png: String },
}

/// Valor de um campo de formulário (R15).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum FieldValue {
    /// Campo de texto (`\n` quebra a linha no campo de várias linhas).
    Text { text: String },
    /// Caixa ou botão de opção: o nome do estado ligado; `None` desliga.
    State { state: Option<String> },
    /// Suspensa ou lista: valores de exportação (vazio limpa).
    Choice { values: Vec<String> },
}

/// Uma alteração. `page` é o índice base 0; `index` é a posição na lista de
/// anotações da página como ela está quando a operação se aplica.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Op {
    AddAnnotation {
        page: usize,
        annotation: Annotation,
    },
    ReplaceAnnotation {
        page: usize,
        index: usize,
        annotation: Annotation,
    },
    DeleteAnnotation {
        page: usize,
        index: usize,
    },
    /// Texto como conteúdo da página (R20); `at` é o canto superior
    /// esquerdo da primeira linha; `\n` quebra a linha.
    AddText {
        page: usize,
        at: Point,
        text: String,
        size: f32,
        color: Rgb,
    },
    /// Retângulo opaco por cima da página (R23). O conteúdo por baixo
    /// continua no arquivo.
    Cover {
        page: usize,
        rect: Rect,
        color: Rgb,
    },
    /// Valor de todos os campos com o nome completo `name` (R15); a
    /// aparência é refeita.
    SetField {
        name: String,
        value: FieldValue,
    },
    /// Assinatura visual como conteúdo da página (R17, R19).
    Stamp {
        page: usize,
        rect: Rect,
        color: Rgb,
        mark: Mark,
    },
    /// Troca o texto do trecho `run` (o `index` de [`TextRun`], lido com as
    /// trocas anteriores da lista) por `text`, na mesma fonte (R21).
    ReplaceText {
        page: usize,
        run: usize,
        text: String,
    },
    /// Gira as páginas (posições como estão) `quarters` quartos de volta no
    /// sentido horário, de 1 a 3 (R24).
    RotatePages {
        pages: Vec<usize>,
        quarters: u8,
    },
    /// Exclui as páginas; pelo menos uma fica.
    DeletePages {
        pages: Vec<usize>,
    },
    /// Tira as páginas (na ordem do documento) e põe todas juntas na
    /// posição `to` da lista que sobra.
    MovePages {
        pages: Vec<usize>,
        to: usize,
    },
    /// Cada página ganha uma cópia logo depois dela.
    DuplicatePages {
        pages: Vec<usize>,
    },
    /// Página em branco de `width` × `height` pontos na posição `at`.
    InsertBlank {
        at: usize,
        width: f32,
        height: f32,
    },
    /// Todas as páginas do documento `source` (lista de documentos que o
    /// trabalhador recebeu) a partir da posição `at` (R25).
    InsertPages {
        at: usize,
        source: usize,
    },
}

impl Op {
    /// Página da operação; `None` nas que valem para o documento.
    fn page(&self) -> Option<usize> {
        match self {
            Op::AddAnnotation { page, .. }
            | Op::ReplaceAnnotation { page, .. }
            | Op::DeleteAnnotation { page, .. }
            | Op::AddText { page, .. }
            | Op::Cover { page, .. }
            | Op::Stamp { page, .. }
            | Op::ReplaceText { page, .. } => Some(*page),
            Op::SetField { .. }
            | Op::RotatePages { .. }
            | Op::DeletePages { .. }
            | Op::MovePages { .. }
            | Op::DuplicatePages { .. }
            | Op::InsertBlank { .. }
            | Op::InsertPages { .. } => None,
        }
    }
}

/// Por que a edição não foi feita. O texto para a pessoa fica no app.
#[derive(Debug, Clone, PartialEq)]
pub enum EditError {
    /// O `/P` do PDF aberto só como usuário não permite a operação (spec
    /// 46 R8).
    Permission(crate::Perm),
    /// Tirar ou trocar a proteção pede o documento liberado com a senha de
    /// dono (spec 46 R18).
    OwnerRequired,
    /// O `lopdf` não lê o arquivo ou não vê as mesmas páginas que o `hayro`.
    Unsupported,
    /// "Atualizar para AES-256" não dá neste arquivo (spec 46): `password`
    /// (a senha de abertura não se refaz igual) ou `samePassword` (dono igual
    /// à de abertura, com restrições). A proteção original fica.
    UpgradeBlocked(&'static str),
    /// Caractere que a fonte padrão não tem.
    Charset(char),
    PageOutOfRange(usize),
    AnnotationOutOfRange {
        page: usize,
        index: usize,
    },
    /// Campo de formulário: não se exclui nem troca como anotação.
    FormField {
        page: usize,
        index: usize,
    },
    /// Nenhum campo de formulário com esse nome.
    FieldNotFound,
    /// Campo somente leitura.
    ReadOnly,
    /// Operação com valores fora dos limites (o texto diz qual).
    Invalid(&'static str),
    /// O arquivo montado não reabriu igual (o texto diz o motivo).
    Verify(String),
    /// O trecho de texto não pode ser trocado (R22): `fontNotEmbedded`,
    /// `type3`, `encoding`, `noUnicode`, `invisible`.
    TextLocked(&'static str),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::Permission(p) => write!(f, "not permitted by the document: {}", p.code()),
            EditError::OwnerRequired => write!(f, "owner password required"),
            EditError::Unsupported => write!(f, "document structure not supported for editing"),
            EditError::UpgradeBlocked(why) => write!(f, "cannot upgrade the protection: {why}"),
            EditError::Charset(c) => write!(f, "character {c:?} not available in the font"),
            EditError::PageOutOfRange(p) => write!(f, "page {p} out of range"),
            EditError::AnnotationOutOfRange { page, index } => {
                write!(f, "annotation {index} out of range on page {page}")
            }
            EditError::FormField { page, index } => {
                write!(f, "annotation {index} on page {page} is a form field")
            }
            EditError::FieldNotFound => write!(f, "form field not found"),
            EditError::ReadOnly => write!(f, "read-only form field"),
            EditError::Invalid(what) => write!(f, "invalid edit: {what}"),
            EditError::Verify(why) => write!(f, "edited file did not reopen: {why}"),
            EditError::TextLocked(why) => write!(f, "text cannot be replaced: {why}"),
        }
    }
}

impl std::error::Error for EditError {}

/// Área aceita para pontos e retângulos: a página na tela com uma margem.
#[derive(Clone, Copy)]
struct Bounds {
    w: f32,
    h: f32,
}

impl Bounds {
    fn x(&self, v: f32) -> bool {
        v.is_finite() && (-PAGE_MARGIN..=self.w + PAGE_MARGIN).contains(&v)
    }

    fn y(&self, v: f32) -> bool {
        v.is_finite() && (-PAGE_MARGIN..=self.h + PAGE_MARGIN).contains(&v)
    }

    fn point(&self, p: Point) -> Result<(), EditError> {
        if self.x(p.x) && self.y(p.y) {
            Ok(())
        } else {
            Err(EditError::Invalid("point"))
        }
    }

    fn rect(&self, r: Rect) -> Result<(), EditError> {
        let ok = self.x(r.x)
            && self.y(r.y)
            && r.w.is_finite()
            && r.h.is_finite()
            && r.w > 0.0
            && r.h > 0.0
            && self.x(r.x + r.w)
            && self.y(r.y + r.h);
        if ok {
            Ok(())
        } else {
            Err(EditError::Invalid("rectangle"))
        }
    }
}

fn check_color(c: Rgb) -> Result<(), EditError> {
    if [c.r, c.g, c.b].iter().all(|v| (0.0..=1.0).contains(v)) {
        Ok(())
    } else {
        Err(EditError::Invalid("color"))
    }
}

fn check_size(v: f32) -> Result<(), EditError> {
    if SIZE_RANGE.contains(&v) {
        Ok(())
    } else {
        Err(EditError::Invalid("font size"))
    }
}

fn check_width(v: f32) -> Result<(), EditError> {
    if WIDTH_RANGE.contains(&v) {
        Ok(())
    } else {
        Err(EditError::Invalid("stroke width"))
    }
}

/// Texto adicionado: na Helvetica padrão ou, fora do WinAnsi, na fonte
/// embutida (R20).
fn writable(text: &str) -> Result<(), EditError> {
    encodable(text).or_else(|_| embed::Face::Sans.covers(text).map_err(EditError::Charset))
}

/// Cada linha cabe na Helvetica padrão (WinAnsi).
fn encodable(text: &str) -> Result<(), EditError> {
    text.split('\n')
        .try_for_each(|l| font::encode(l.trim_end_matches('\r')).map(|_| ()))
        .map_err(EditError::Charset)
}

/// Orçamentos da lista inteira.
#[derive(Default)]
struct Budget {
    points: usize,
    text: usize,
    image: usize,
    /// Imagens já contadas (a mesma imagem em vários carimbos vira um objeto
    /// só e conta uma vez).
    seen: std::collections::HashSet<u64>,
}

/// Bytes (base64) de imagens distintas de assinatura somados na lista.
const MAX_TOTAL_IMAGE: usize = 32_000_000;

impl Budget {
    fn points(&mut self, n: usize) -> Result<(), EditError> {
        self.points = self.points.saturating_add(n);
        if self.points > MAX_POINTS {
            return Err(EditError::Invalid("too many points"));
        }
        Ok(())
    }

    fn image(&mut self, png: &str) -> Result<(), EditError> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        png.hash(&mut h);
        if !self.seen.insert(h.finish()) {
            return Ok(());
        }
        self.image = self.image.saturating_add(png.len());
        if self.image > MAX_TOTAL_IMAGE {
            return Err(EditError::Invalid("too many images"));
        }
        Ok(())
    }

    fn text(&mut self, s: &str) -> Result<(), EditError> {
        let n = s.chars().count();
        if n > MAX_TEXT {
            return Err(EditError::Invalid("text too long"));
        }
        self.text = self.text.saturating_add(n);
        if self.text > MAX_TOTAL_TEXT {
            return Err(EditError::Invalid("too much text"));
        }
        Ok(())
    }
}

fn check_annotation(a: &Annotation, b: Bounds, budget: &mut Budget) -> Result<(), EditError> {
    check_color(a.color)?;
    if let Some(author) = &a.author {
        budget.text(author)?;
    }
    match &a.kind {
        AnnotKind::Markup { kind, rects } => {
            if rects.is_empty() || rects.len() > MAX_RECTS {
                return Err(EditError::Invalid("markup rectangles"));
            }
            let cost = if *kind == MarkupKind::Squiggly {
                SQUIGGLY_COST
            } else {
                4
            };
            budget.points(rects.len() * cost)?;
            rects.iter().try_for_each(|r| b.rect(*r))
        }
        AnnotKind::Note { at, text } => {
            b.point(*at)?;
            budget.text(text)
        }
        AnnotKind::TextBox {
            rect,
            text,
            size,
            border,
        } => {
            b.rect(*rect)?;
            budget.text(text)?;
            check_size(*size)?;
            if let Some(w) = border {
                check_width(*w)?;
            }
            encodable(text)
        }
        AnnotKind::Ink { strokes, width } => {
            check_width(*width)?;
            if strokes.is_empty() || strokes.iter().any(Vec::is_empty) {
                return Err(EditError::Invalid("ink strokes"));
            }
            budget.points(strokes.iter().map(Vec::len).sum())?;
            strokes.iter().flatten().try_for_each(|p| b.point(*p))
        }
        AnnotKind::Shape {
            rect, width, fill, ..
        } => {
            b.rect(*rect)?;
            check_width(*width)?;
            fill.map_or(Ok(()), check_color)
        }
        AnnotKind::Line {
            from, to, width, ..
        } => {
            b.point(*from)?;
            b.point(*to)?;
            check_width(*width)
        }
    }
}

/// Confere a lista inteira antes de tocar no arquivo: páginas, limites da
/// página, cores, corpos, espessuras, caracteres e orçamentos.
pub fn validate(doc: &Document, ops: &[Op]) -> Result<(), EditError> {
    validate_with(doc, &[], ops)
}

/// [`validate`] com os documentos que `InsertPages` cita.
pub fn validate_with(doc: &Document, sources: &[Document], ops: &[Op]) -> Result<(), EditError> {
    check_permissions(doc, ops)?;
    check_sources(sources, ops)?;
    let sizes = page_sizes(doc);
    if !ops.iter().any(Op::is_page_op) {
        return validate_sizes(ops, &|_, p| sizes.get(p).copied());
    }
    let plan = pages::plan(ops, &sizes, sources)?;
    let (content, quarters) = split_plan(&plan);
    validate_planned(&plan, &content, &quarters)
}

fn page_sizes(doc: &Document) -> Vec<(f32, f32)> {
    doc.page_geometry().iter().map(|g| g.size).collect()
}

/// Operações de conteúdo do plano (com a base no lugar da posição) e o giro
/// de cada uma.
fn split_plan(plan: &pages::Plan) -> (Vec<Op>, Vec<u8>) {
    plan.ops.iter().cloned().unzip()
}

/// Limites de cada operação na página como ela estava (girada) quando a
/// operação se aplica.
fn validate_planned(plan: &pages::Plan, content: &[Op], quarters: &[u8]) -> Result<(), EditError> {
    validate_sizes(content, &|i, p| {
        plan.sizes
            .get(p)
            .map(|s| pages::turned(*s, quarters.get(i).copied().unwrap_or(0)))
    })
}

/// `size(i, page)`: tamanho na tela da página `page` para a operação `i`.
fn validate_sizes(
    ops: &[Op],
    size: &dyn Fn(usize, usize) -> Option<(f32, f32)>,
) -> Result<(), EditError> {
    if ops.len() > MAX_OPS {
        return Err(EditError::Invalid("too many operations"));
    }
    let mut budget = Budget::default();
    for (i, op) in ops.iter().enumerate() {
        let Some(page) = op.page() else {
            if let Op::SetField { name, value } = op {
                check_field(name, value, &mut budget)?;
            }
            continue;
        };
        let Some((w, h)) = size(i, page) else {
            return Err(EditError::PageOutOfRange(page));
        };
        let b = Bounds { w, h };
        match op {
            Op::AddAnnotation { annotation, .. } | Op::ReplaceAnnotation { annotation, .. } => {
                check_annotation(annotation, b, &mut budget)?
            }
            Op::DeleteAnnotation { .. } => {}
            Op::AddText {
                at,
                text,
                size,
                color,
                ..
            } => {
                b.point(*at)?;
                budget.text(text)?;
                check_size(*size)?;
                check_color(*color)?;
                writable(text)?;
            }
            Op::Stamp {
                rect, color, mark, ..
            } => {
                b.rect(*rect)?;
                check_color(*color)?;
                check_mark(mark, &mut budget)?;
            }
            Op::Cover { rect, color, .. } => {
                b.rect(*rect)?;
                check_color(*color)?;
            }
            Op::ReplaceText { text, .. } => {
                if text.chars().count() > MAX_REPLACE || text.contains(['\n', '\r']) {
                    return Err(EditError::Invalid("replacement text"));
                }
                budget.text(text)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Uma assinatura guardada para reuso (R18) vale: os tetos de um carimbo e,
/// na imagem, um PNG que abre dentro dos limites de pixels.
pub fn check_signature(mark: &Mark) -> Result<(), EditError> {
    check_mark(mark, &mut Budget::default())?;
    if let Mark::Image { png } = mark {
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(png)
            .map_err(|_| EditError::Invalid("signature image"))?;
        stamp::decode_png(&bytes).ok_or(EditError::Invalid("signature image"))?;
    }
    Ok(())
}

/// Tetos da assinatura: pontos de 0 a 1, nome curto na fonte manuscrita,
/// imagem dentro do tamanho (os pixels são conferidos ao montar).
fn check_mark(mark: &Mark, budget: &mut Budget) -> Result<(), EditError> {
    match mark {
        Mark::Ink { strokes, width } => {
            check_width(*width)?;
            if strokes.is_empty() || strokes.iter().any(Vec::is_empty) {
                return Err(EditError::Invalid("ink strokes"));
            }
            budget.points(strokes.iter().map(Vec::len).sum())?;
            let unit = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
            if strokes.iter().flatten().all(|p| unit(p.x) && unit(p.y)) {
                Ok(())
            } else {
                Err(EditError::Invalid("point"))
            }
        }
        Mark::Typed { text } => {
            let n = text.chars().count();
            if n == 0 || n > MAX_TYPED || text.contains(['\n', '\r']) {
                return Err(EditError::Invalid("signature text"));
            }
            budget.text(text)?;
            embed::Face::Script.covers(text).map_err(EditError::Charset)
        }
        Mark::Image { png } => {
            if png.is_empty() || png.len() > MAX_IMAGE_B64 {
                return Err(EditError::Invalid("signature image"));
            }
            budget.image(png)
        }
    }
}

/// Tetos de uma operação de campo (o resto depende do campo e é conferido
/// na montagem).
fn check_field(name: &str, value: &FieldValue, budget: &mut Budget) -> Result<(), EditError> {
    if name.is_empty() {
        return Err(EditError::Invalid("field name"));
    }
    budget.text(name)?;
    match value {
        FieldValue::Text { text } => budget.text(text),
        FieldValue::State { state } => state.as_deref().map_or(Ok(()), |s| budget.text(s)),
        FieldValue::Choice { values } => {
            if values.len() > field::MAX_OPTIONS {
                return Err(EditError::Invalid("too many choices"));
            }
            values.iter().try_for_each(|v| budget.text(v))
        }
    }
}

/// O que muda numa página.
#[derive(Default)]
struct PageEdit {
    /// Lista de anotações, se mudou.
    annots: Option<Vec<Object>>,
    /// Tamanho da lista bruta do original, lida junto com `annots`.
    raw_before: usize,
    /// Conteúdo acrescentado (texto, coberturas, campos achatados).
    content: String,
    /// Recursos da página, se mudaram (Helvetica do Papeo, aparências
    /// achatadas).
    resources: Option<Dictionary>,
    /// Nome da Helvetica do Papeo nos recursos.
    font: Option<String>,
    /// Nomes das fontes embutidas nos recursos.
    embedded: BTreeMap<ObjectId, String>,
    /// `/Contents` do original com as trocas de texto (R21).
    replaced: Option<Vec<Object>>,
}

/// Monta o arquivo editado: original + atualização incremental com as
/// operações, conferido pelo `hayro`. Lista vazia devolve o original.
///
/// `index` das operações sobre anotações é a posição na lista `/Annots`
/// bruta da página (todas as entradas, balões inclusive), como ela está
/// depois das operações anteriores da lista, a mesma que
/// `Document::annotations` lê no resultado: `DeleteAnnotation` tira a
/// anotação e o balão dela na hora (desloca as posições seguintes);
/// `ReplaceAnnotation` mantém a posição e passa o balão para a nova.
///
/// Com operações de páginas (R24–R27), o arquivo é reescrito por inteiro
/// (veja `pages`).
pub fn build(doc: &Document, ops: &[Op]) -> Result<Vec<u8>, EditError> {
    build_with(doc, &[], ops)
}

/// [`build`] com os documentos que `InsertPages` cita (já abertos pelo
/// `hayro`).
pub fn build_with(doc: &Document, sources: &[Document], ops: &[Op]) -> Result<Vec<u8>, EditError> {
    check_permissions(doc, ops)?;
    check_sources(sources, ops)?;
    if !ops.iter().any(Op::is_page_op) {
        return build_content(doc, ops, &[]);
    }
    let plan = pages::plan(ops, &page_sizes(doc), sources)?;
    let (content, quarters) = split_plan(&plan);
    validate_planned(&plan, &content, &quarters)?;
    let combined;
    let base = if plan.extras.is_empty() {
        doc
    } else {
        combined = reopen(doc, pages::combine(doc, sources, &plan)?)?;
        &combined
    };
    if content.is_empty() {
        return pages::arrange(base, &plan.order);
    }
    let built = reopen(base, build_content(base, &content, &quarters)?)?;
    pages::arrange(&built, &plan.order)
}

/// Reabre um arquivo montado a partir de `doc` com a mesma senha (a
/// proteção vem junto, spec 46 R13).
fn reopen(doc: &Document, bytes: Vec<u8>) -> Result<Document, EditError> {
    doc.reopen(bytes)
        .map_err(|e| EditError::Verify(e.to_string()))
}

/// O `lopdf` com o arquivo de `doc`, decifrado com a senha dele. O estado da
/// cifra fica no documento (`encryption_state`): a gravação re-cifra com
/// ele (spec 46 R11).
pub(crate) fn load_lopdf(doc: &Document) -> Result<lopdf::Document, EditError> {
    let options = if doc.password().is_empty() {
        lopdf::LoadOptions::default()
    } else {
        lopdf::LoadOptions::with_password(doc.password().as_str())
    };
    let d = lopdf::Document::load_mem_with_options(doc.bytes(), options)
        .map_err(|_| EditError::Unsupported)?;
    // Cifrado que o `lopdf` não decifrou: gravar sairia sem a proteção ou
    // com lixo.
    if d.trailer.has(b"Encrypt") || (doc.protection().is_some() && d.encryption_state.is_none()) {
        return Err(EditError::Unsupported);
    }
    Ok(d)
}

/// Permissão que a operação pede do `/P` (spec 46 R8).
fn needs(op: &Op) -> crate::Perm {
    use crate::Perm;
    match op {
        Op::AddAnnotation { .. } | Op::ReplaceAnnotation { .. } | Op::DeleteAnnotation { .. } => {
            Perm::Annotate
        }
        Op::SetField { .. } => Perm::Fill,
        Op::AddText { .. } | Op::Cover { .. } | Op::Stamp { .. } | Op::ReplaceText { .. } => {
            Perm::Modify
        }
        _ => Perm::Assemble,
    }
}

/// Recusa a lista se o documento, aberto só como usuário, não permite
/// alguma operação.
pub(crate) fn check_permissions(doc: &Document, ops: &[Op]) -> Result<(), EditError> {
    match ops.iter().map(needs).find(|p| !doc.allows(*p)) {
        Some(p) => Err(EditError::Permission(p)),
        None => Ok(()),
    }
}

/// Um PDF protegido só cede páginas a outro documento se o `/P` deixa
/// copiar e montar (ou se foi liberado como dono; spec 46 R20).
pub(crate) fn require_source(doc: &Document) -> Result<(), EditError> {
    require(doc, crate::Perm::Copy)?;
    require(doc, crate::Perm::Assemble)
}

/// As fontes que `InsertPages` cita permitem ceder páginas.
fn check_sources(sources: &[Document], ops: &[Op]) -> Result<(), EditError> {
    for op in ops {
        if let Op::InsertPages { source, .. } = op {
            if let Some(doc) = sources.get(*source) {
                require_source(doc)?;
            }
        }
    }
    Ok(())
}

/// Recusa se o documento não permite `perm`.
pub(crate) fn require(doc: &Document, perm: crate::Perm) -> Result<(), EditError> {
    if doc.allows(perm) {
        Ok(())
    } else {
        Err(EditError::Permission(perm))
    }
}

/// Montagem incremental das operações de conteúdo e de campo; `quarters[i]`
/// é o giro (da lista) da página da operação `i` quando ela se aplica.
fn build_content(doc: &Document, ops: &[Op], quarters: &[u8]) -> Result<Vec<u8>, EditError> {
    let sizes = page_sizes(doc);
    let turn = |i: usize| quarters.get(i).copied().unwrap_or(0);
    validate_sizes(ops, &|i, p| {
        sizes.get(p).map(|s| pages::turned(*s, turn(i)))
    })?;
    if ops.is_empty() {
        return Ok(doc.bytes().to_vec());
    }
    let Start {
        mut inc,
        pages,
        spaces,
    } = start(doc, ops.len())?;
    let mut edits: BTreeMap<usize, PageEdit> = BTreeMap::new();
    let mut forms = field::Forms::default();
    let mut fonts = embed::Fonts::default();
    // Imagem de assinatura repetida: um XObject só, decodificado uma vez.
    let mut images: HashMap<&str, ObjectId> = HashMap::new();
    // Só o último valor de cada campo é montado: os anteriores criariam
    // aparências que ninguém usa (cada um foi conferido ao entrar na lista).
    let mut last: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for (i, op) in ops.iter().enumerate() {
        if let Op::SetField { name, .. } = op {
            last.insert(name.as_str(), i);
        }
    }
    for (i, op) in ops.iter().enumerate() {
        let Some(page) = op.page() else {
            if let Op::SetField { name, value } = op {
                if last.get(name.as_str()) == Some(&i) {
                    field::set(&mut inc, &mut forms, name, value)?;
                }
            }
            continue;
        };
        let space = match turn(i) {
            0 => spaces[page],
            q => spaces[page]
                .turned(sizes[page], q)
                .ok_or(EditError::Unsupported)?,
        };
        let (page_id, space) = (pages[page], &space);
        let edit = edits.entry(page).or_default();
        match op {
            Op::AddAnnotation { annotation, .. } => {
                let id = add_annotation(&mut inc, annotation, space, page_id)?;
                annots(&inc, page_id, edit).push(id.into());
            }
            Op::ReplaceAnnotation {
                index, annotation, ..
            } => {
                check_existing(&inc, page_id, edit, page, *index)?;
                let id = add_annotation(&mut inc, annotation, space, page_id)?;
                let old = std::mem::replace(&mut annots(&inc, page_id, edit)[*index], id.into());
                if let Some(p) = popup(&inc, &old) {
                    relink_popup(&mut inc, p, id)?;
                }
            }
            Op::DeleteAnnotation { index, .. } => {
                check_existing(&inc, page_id, edit, page, *index)?;
                let list = annots(&inc, page_id, edit);
                let old = list.remove(*index);
                if let Some(p) = popup(&inc, &old) {
                    let list = annots(&inc, page_id, edit);
                    list.retain(|o| o.as_reference().map_or(true, |id| id != p));
                }
            }
            Op::AddText {
                at,
                text,
                size,
                color,
                ..
            } => {
                if encodable(text).is_ok() {
                    let key = font_key(&mut inc, page_id, edit)?;
                    add_text(&mut edit.content, &key, space, *at, text, *size, *color);
                } else {
                    add_text_embedded(
                        &mut inc, &mut fonts, page_id, edit, space, *at, text, *size, *color,
                    )?;
                }
            }
            Op::Cover { rect, color, .. } => add_cover(&mut edit.content, space, *rect, *color),
            Op::Stamp {
                rect, color, mark, ..
            } => {
                let mut content = std::mem::take(&mut edit.content);
                let mut key = |inc: &mut IncrementalDocument, need: stamp::Needs| match need {
                    stamp::Needs::Font(id) => embedded_key(inc, page_id, edit, id),
                    stamp::Needs::Image(id) => {
                        resource_key(inc, page_id, edit, "XObject", "PapeoIm", id)
                    }
                };
                let r = stamp::draw(
                    &mut inc,
                    &mut fonts,
                    &mut images,
                    &mut content,
                    space,
                    *rect,
                    *color,
                    mark,
                    &mut key,
                );
                edit.content = content;
                r?;
            }
            // Trocas de texto: montadas juntas, por página, depois do laço.
            _ => {}
        }
    }
    for (page, edit) in edits.iter_mut() {
        let replaces = replaces_of(ops, *page);
        if !replaces.is_empty() {
            edit.replaced = Some(retext::rewrite(&mut inc, pages[*page], &replaces)?);
        }
    }
    fonts.finish(&mut inc)?;
    finish(doc, inc, &pages, edits)
}

/// Trocas de texto da página, na ordem da lista.
fn replaces_of(ops: &[Op], page: usize) -> Vec<(usize, &str)> {
    ops.iter()
        .filter_map(|op| match op {
            Op::ReplaceText {
                page: p, run, text, ..
            } if *p == page => Some((*run, text.as_str())),
            _ => None,
        })
        .collect()
}

/// Trechos de texto da página `page` como ela fica com as trocas de texto
/// de `ops` (R21, R22); as outras operações não mudam os trechos. As cores
/// de fundo ficam para quem chama ([`backgrounds`]).
pub fn text_runs(doc: &Document, ops: &[Op], page: usize) -> Result<Vec<TextRun>, EditError> {
    text_runs_with(doc, &[], ops, page)
}

/// [`text_runs`] com os documentos que `InsertPages` cita; `page` é a
/// posição depois de todas as operações.
pub fn text_runs_with(
    doc: &Document,
    sources: &[Document],
    ops: &[Op],
    page: usize,
) -> Result<Vec<TextRun>, EditError> {
    if ops.iter().any(Op::is_page_op) {
        let plan = pages::plan(ops, &page_sizes(doc), sources)?;
        let &(b, q) = plan
            .order
            .get(page)
            .ok_or(EditError::PageOutOfRange(page))?;
        let (content, _) = split_plan(&plan);
        let combined;
        let base = if plan.extras.is_empty() {
            doc
        } else {
            combined = reopen(doc, pages::combine(doc, sources, &plan)?)?;
            &combined
        };
        let Start { inc, pages, spaces } = start(base, content.len())?;
        let space = match q {
            0 => spaces[b],
            q => spaces[b]
                .turned(plan.sizes[b], q)
                .ok_or(EditError::Unsupported)?,
        };
        return retext::runs(&inc, pages[b], &space, &replaces_of(&content, b));
    }
    if page >= doc.page_count() {
        return Err(EditError::PageOutOfRange(page));
    }
    let Start { inc, pages, spaces } = start(doc, ops.len())?;
    retext::runs(&inc, pages[page], &spaces[page], &replaces_of(ops, page))
}

/// Achatar o formulário (R16): a aparência visível de cada widget vira
/// conteúdo da página, os widgets saem da `/Annots` e o `/AcroForm` sai do
/// catálogo. Parte do documento mostrado (já com as edições).
pub fn flatten(doc: &Document) -> Result<Vec<u8>, EditError> {
    require(doc, crate::Perm::Modify)?;
    let Start { mut inc, pages, .. } = start(doc, 0)?;
    let mut edits: BTreeMap<usize, PageEdit> = BTreeMap::new();
    // Campos sem aparência (ou com `/NeedAppearances`) ganham a do valor.
    let mut forms = field::Forms::default();
    field::refresh(&mut inc, &mut forms)?;
    for (i, &page_id) in pages.iter().enumerate() {
        let list = object(&inc, page_id)
            .and_then(|p| p.as_dict().ok())
            .and_then(|d| d.get(b"Annots").ok())
            .and_then(|a| resolve(&inc, a))
            .and_then(|a| a.as_array().ok())
            .cloned()
            .unwrap_or_default();
        let widgets: Vec<usize> = list
            .iter()
            .enumerate()
            .filter(|(_, o)| {
                resolve(&inc, o)
                    .and_then(|o| o.as_dict().ok())
                    .and_then(|d| d.get(b"Subtype").ok())
                    .and_then(|s| s.as_name().ok())
                    == Some(b"Widget".as_slice())
            })
            .map(|(i, _)| i)
            .collect();
        if widgets.is_empty() {
            continue;
        }
        let edit = edits.entry(i).or_default();
        annots(&inc, page_id, edit);
        for &w in &widgets {
            if let Some((ap, cm)) = field::placement(&inc, &list[w]) {
                field::as_form(&mut inc, &mut forms, ap)?;
                let key = xobject_key(&mut inc, page_id, edit, ap)?;
                use std::fmt::Write as _;
                let _ = writeln!(
                    edit.content,
                    "q {} {} {} {} {} {} cm /{key} Do Q",
                    annot::num(cm[0]),
                    annot::num(cm[1]),
                    annot::num(cm[2]),
                    annot::num(cm[3]),
                    annot::num(cm[4]),
                    annot::num(cm[5])
                );
            }
        }
        let list = annots(&inc, page_id, edit);
        let mut i = 0;
        list.retain(|_| {
            let keep = !widgets.contains(&i);
            i += 1;
            keep
        });
    }
    field::drop_acroform(&mut inc)?;
    finish(doc, inc, &pages, edits)
}

/// O `lopdf` pronto para a atualização incremental, com as páginas na
/// mesma ordem do `hayro` e a conversão de coordenadas de cada uma.
struct Start {
    inc: IncrementalDocument,
    pages: Vec<ObjectId>,
    spaces: Vec<PageSpace>,
}

fn start(doc: &Document, ops: usize) -> Result<Start, EditError> {
    let geometry = doc.page_geometry();
    let original = doc.bytes();
    // Cifrado: decifrado com a senha; a atualização re-cifra os objetos
    // novos com o mesmo estado (spec 46 R11).
    let prev = load_lopdf(doc)?;
    // Tabela de referência refeita pelo `lopdf`: a atualização sairia sem
    // `/Prev` e sem os objetos antigos. Fica para a reescrita completa.
    if prev.xref_recovery.is_some() || prev.xref_start == 0 {
        return Err(EditError::Unsupported);
    }
    // Números de objeto para tudo o que a lista pode criar.
    let needed = (ops as u32 + geometry.len() as u32).saturating_mul(4) + 16;
    if prev.max_id.checked_add(needed).is_none() {
        return Err(EditError::Unsupported);
    }
    let pages: Vec<ObjectId> = prev.get_pages().into_values().collect();
    if pages.len() != geometry.len() {
        return Err(EditError::Unsupported);
    }
    let mut seen = std::collections::HashSet::with_capacity(pages.len());
    let mut spaces = Vec::with_capacity(pages.len());
    for (id, g) in pages.iter().zip(&geometry) {
        // As duas bibliotecas precisam ver a mesma página no mesmo lugar, e
        // cada página uma vez só.
        if g.id != Some((id.0, i32::from(id.1))) || !seen.insert(*id) {
            return Err(EditError::Unsupported);
        }
        spaces.push(PageSpace::new(g.to_display).ok_or(EditError::Unsupported)?);
    }
    Ok(Start {
        inc: IncrementalDocument::create_from(original.to_vec(), prev),
        pages,
        spaces,
    })
}

/// Grava as páginas editadas, salva e confere.
fn finish(
    doc: &Document,
    mut inc: IncrementalDocument,
    pages: &[ObjectId],
    edits: BTreeMap<usize, PageEdit>,
) -> Result<Vec<u8>, EditError> {
    let original = doc.bytes();
    let mut expected = Vec::new();
    for (page, edit) in edits {
        let before = doc.annotation_count(page).unwrap_or(0);
        let depth = if edit.content.is_empty() {
            0
        } else {
            doc.unbalanced_saves(page).unwrap_or(0)
        };
        let raw_before = edit.raw_before;
        if let Some(after) = finish_page(&mut inc, pages[page], edit, depth)? {
            // Variação esperada: a da lista bruta montada.
            let change = after as i64 - raw_before as i64;
            expected.push((page, before, change));
        }
    }
    let mut out = Vec::with_capacity(original.len() + 4096);
    inc.save_to(&mut out)
        .map_err(|e| EditError::Verify(e.to_string()))?;
    verify(doc, &out, pages.len(), &expected)?;
    Ok(out)
}

/// Confere que o arquivo montado abre no `hayro` com o mesmo número de
/// páginas e que cada página editada ganhou ou perdeu as anotações da lista
/// montada: `(página, contagem do leitor antes, variação da lista bruta)`.
/// Compara variações porque o leitor pode não contar entradas que não
/// resolvem (R28).
pub(crate) fn verify(
    from: &Document,
    bytes: &[u8],
    pages: usize,
    annots: &[(usize, usize, i64)],
) -> Result<(), EditError> {
    // Com a senha do original: o cifrado tem de abrir com ela (spec 46 R13).
    let doc = from
        .reopen(bytes.to_vec())
        .map_err(|e| EditError::Verify(e.to_string()))?;
    if doc.protection().map(|p| &p.algorithm) != from.protection().map(|p| &p.algorithm) {
        return Err(EditError::Verify("protection changed".into()));
    }
    if doc.page_count() != pages {
        return Err(EditError::Verify(format!(
            "{} pages instead of {pages}",
            doc.page_count()
        )));
    }
    for &(page, before, change) in annots {
        let now = doc.annotation_count(page).unwrap_or(0);
        if now as i64 - before as i64 != change {
            return Err(EditError::Verify(format!(
                "page {page}: {now} annotations, expected {before} {change:+}"
            )));
        }
    }
    Ok(())
}

/// Objeto como está agora: o da atualização, se já foi trocado, ou o do
/// original.
fn object(inc: &IncrementalDocument, id: ObjectId) -> Option<&Object> {
    inc.new_document
        .get_object(id)
        .ok()
        .or_else(|| inc.get_prev_documents().get_object(id).ok())
}

fn resolve<'a>(inc: &'a IncrementalDocument, o: &'a Object) -> Option<&'a Object> {
    match o {
        Object::Reference(id) => object(inc, *id),
        other => Some(other),
    }
}

/// Lista de anotações da página (carregada do original na primeira vez).
fn annots<'a>(
    inc: &IncrementalDocument,
    page: ObjectId,
    edit: &'a mut PageEdit,
) -> &'a mut Vec<Object> {
    if edit.annots.is_none() {
        let list = object(inc, page)
            .and_then(|p| p.as_dict().ok())
            .and_then(|d| d.get(b"Annots").ok())
            .and_then(|a| resolve(inc, a))
            .and_then(|a| a.as_array().ok())
            .cloned()
            .unwrap_or_default();
        edit.raw_before = list.len();
        edit.annots = Some(list);
    }
    edit.annots.get_or_insert_with(Vec::new)
}

fn check_existing(
    inc: &IncrementalDocument,
    page_id: ObjectId,
    edit: &mut PageEdit,
    page: usize,
    index: usize,
) -> Result<(), EditError> {
    let list = annots(inc, page_id, edit);
    let Some(entry) = list.get(index) else {
        return Err(EditError::AnnotationOutOfRange { page, index });
    };
    let widget = resolve(inc, entry)
        .and_then(|o| o.as_dict().ok())
        .and_then(|d| d.get(b"Subtype").ok())
        .and_then(|s| s.as_name().ok())
        == Some(b"Widget".as_slice());
    if widget {
        return Err(EditError::FormField { page, index });
    }
    Ok(())
}

/// Balão (`/Popup`) de uma anotação.
/// Só um balão de verdade (`/Subtype /Popup`, outro objeto que não a
/// própria anotação): um `/Popup` que aponta para um campo ou outra
/// anotação é ignorado, para não tirá-los da lista nem mexer no `/Parent`.
fn popup(inc: &IncrementalDocument, annot: &Object) -> Option<ObjectId> {
    let p = resolve(inc, annot)
        .and_then(|o| o.as_dict().ok())
        .and_then(|d| d.get(b"Popup").ok())
        .and_then(|p| p.as_reference().ok())?;
    if annot.as_reference().ok() == Some(p) {
        return None;
    }
    let is_popup = object(inc, p)
        .and_then(|o| o.as_dict().ok())
        .and_then(|d| d.get(b"Subtype").ok())
        .and_then(|s| s.as_name().ok())
        == Some(b"Popup".as_slice());
    is_popup.then_some(p)
}

/// O balão `p` passa a ser da anotação `new` (troca sem mudar posições).
fn relink_popup(
    inc: &mut IncrementalDocument,
    p: ObjectId,
    new: ObjectId,
) -> Result<(), EditError> {
    if resolve(inc, &Object::Reference(p))
        .and_then(|o| o.as_dict().ok())
        .is_none()
    {
        return Ok(());
    }
    inc.opt_clone_object_to_new_document(p)
        .map_err(|_| EditError::Unsupported)?;
    inc.new_document
        .get_dictionary_mut(p)
        .map_err(|_| EditError::Unsupported)?
        .set("Parent", new);
    inc.new_document
        .get_dictionary_mut(new)
        .map_err(|_| EditError::Unsupported)?
        .set("Popup", p);
    Ok(())
}

/// Acrescenta um objeto sem o pânico do `lopdf` quando os números acabam.
fn add(inc: &mut IncrementalDocument, o: impl Into<Object>) -> Result<ObjectId, EditError> {
    inc.new_document
        .try_add_object(o)
        .map_err(|_| EditError::Unsupported)
}

fn add_annotation(
    inc: &mut IncrementalDocument,
    a: &Annotation,
    space: &PageSpace,
    page: ObjectId,
) -> Result<ObjectId, EditError> {
    let (mut dict, ap) = annot::build(a, space)?;
    let ap_id = add(inc, ap)?;
    dict.set("AP", dictionary! { "N" => ap_id });
    dict.set("P", page);
    let id = add(inc, dict)?;
    if let Ok(d) = inc.new_document.get_dictionary_mut(id) {
        d.set(
            "NM",
            Object::string_literal(format!("papeo-{}-{}", id.0, id.1)),
        );
    }
    Ok(id)
}

fn add_text(
    out: &mut String,
    key: &str,
    space: &PageSpace,
    at: Point,
    text: &str,
    size: f32,
    color: Rgb,
) {
    use std::fmt::Write as _;
    let _ = writeln!(
        out,
        "q BT /{key} {} Tf {}",
        annot::num(size.into()),
        annot::rgb_fill(color)
    );
    for (i, line) in text.split('\n').enumerate() {
        // `validate` já garantiu que cabe no WinAnsi.
        let bytes = font::encode(line.trim_end_matches('\r')).unwrap_or_default();
        let baseline = Point {
            x: at.x,
            y: at.y + size * font::ASCENT + i as f32 * size * font::LEADING,
        };
        let m = space.upright(space.point(baseline)).0;
        let _ = writeln!(
            out,
            "{} {} {} {} {} {} Tm {} Tj",
            annot::num(m[0]),
            annot::num(m[1]),
            annot::num(m[2]),
            annot::num(m[3]),
            annot::num(m[4]),
            annot::num(m[5]),
            font::literal(&bytes)
        );
    }
    out.push_str("ET Q\n");
}

/// Nome da fonte embutida `id` nos recursos da página.
fn embedded_key(
    inc: &IncrementalDocument,
    page: ObjectId,
    edit: &mut PageEdit,
    id: ObjectId,
) -> String {
    if let Some(k) = edit.embedded.get(&id) {
        return k.clone();
    }
    let k = resource_key(inc, page, edit, "Font", "PapeoEmb", id);
    edit.embedded.insert(id, k.clone());
    k
}

/// Texto adicionado na fonte embutida (outros alfabetos, R20).
#[allow(clippy::too_many_arguments)]
fn add_text_embedded(
    inc: &mut IncrementalDocument,
    fonts: &mut embed::Fonts,
    page: ObjectId,
    edit: &mut PageEdit,
    space: &PageSpace,
    at: Point,
    text: &str,
    size: f32,
    color: Rgb,
) -> Result<(), EditError> {
    use std::fmt::Write as _;
    let face = embed::Face::Sans;
    let (_, ascent, _) = face.metrics();
    // A mesma entrelinha da Helvetica (e da prévia na tela).
    let leading = font::LEADING;
    let _ = writeln!(edit.content, "q BT {}", annot::rgb_fill(color));
    for (i, line) in text.split('\n').enumerate() {
        let glyphs = face
            .glyphs(line.trim_end_matches('\r'))
            .map_err(EditError::Charset)?;
        if glyphs.is_empty() {
            continue;
        }
        let (font, hex) = fonts.encode(inc, face, &glyphs)?;
        let key = embedded_key(inc, page, edit, font);
        let baseline = Point {
            x: at.x,
            y: at.y + size * ascent + i as f32 * size * leading,
        };
        let m = space.upright(space.point(baseline)).0;
        let _ = writeln!(
            edit.content,
            "/{key} {} Tf {} {} {} {} {} {} Tm {hex} Tj",
            annot::num(size.into()),
            annot::num(m[0]),
            annot::num(m[1]),
            annot::num(m[2]),
            annot::num(m[3]),
            annot::num(m[4]),
            annot::num(m[5]),
        );
    }
    edit.content.push_str("ET Q\n");
    Ok(())
}

fn add_cover(out: &mut String, space: &PageSpace, r: Rect, color: Rgb) {
    use std::fmt::Write as _;
    let pts = [
        space.point(Point { x: r.x, y: r.y }),
        space.point(Point {
            x: r.x + r.w,
            y: r.y + r.h,
        }),
    ];
    let b = bbox(&pts, 0.0);
    let _ = writeln!(
        out,
        "q {} {} {} {} {} re f Q",
        annot::rgb_fill(color),
        annot::num(b[0]),
        annot::num(b[1]),
        annot::num(b[2] - b[0]),
        annot::num(b[3] - b[1])
    );
}

/// Recursos da página (direto ou herdado de `/Pages`), como dicionário.
fn page_resources(inc: &IncrementalDocument, page: ObjectId) -> Dictionary {
    let mut current = Some(page);
    let mut guard = 0;
    while let (Some(id), true) = (current, guard < 64) {
        guard += 1;
        let Some(dict) = object(inc, id).and_then(|o| o.as_dict().ok()) else {
            break;
        };
        if let Some(res) = dict
            .get(b"Resources")
            .ok()
            .and_then(|r| resolve(inc, r))
            .and_then(|r| r.as_dict().ok())
        {
            return res.clone();
        }
        current = dict.get(b"Parent").and_then(Object::as_reference).ok();
    }
    Dictionary::new()
}

/// Põe `id` na categoria `kind` (`Font`, `XObject`) dos recursos da
/// página com um nome que ela ainda não usa (`prefix`, `prefix2`…).
fn resource_key(
    inc: &IncrementalDocument,
    page: ObjectId,
    edit: &mut PageEdit,
    kind: &str,
    prefix: &str,
    id: ObjectId,
) -> String {
    let res = edit
        .resources
        .get_or_insert_with(|| page_resources(inc, page));
    let mut group = res
        .get(kind.as_bytes())
        .ok()
        .and_then(|f| resolve(inc, f))
        .and_then(|f| f.as_dict().ok())
        .cloned()
        .unwrap_or_default();
    let mut key = prefix.to_string();
    let mut n = 1;
    while group.has(key.as_bytes()) {
        n += 1;
        key = format!("{prefix}{n}");
    }
    group.set(key.as_bytes(), id);
    res.set(kind, group);
    key
}

/// Nome da Helvetica do Papeo nos recursos da página (criada na primeira
/// vez, com um nome que a página ainda não usa).
fn font_key(
    inc: &mut IncrementalDocument,
    page: ObjectId,
    edit: &mut PageEdit,
) -> Result<String, EditError> {
    if let Some(key) = &edit.font {
        return Ok(key.clone());
    }
    let font_id = add(inc, annot::helvetica())?;
    let key = resource_key(inc, page, edit, "Font", FONT_KEY, font_id);
    edit.font = Some(key.clone());
    Ok(key)
}

/// Nome da aparência `ap` nos recursos da página (campo achatado).
fn xobject_key(
    inc: &mut IncrementalDocument,
    page: ObjectId,
    edit: &mut PageEdit,
    ap: ObjectId,
) -> Result<String, EditError> {
    Ok(resource_key(inc, page, edit, "XObject", "PapeoFm", ap))
}

/// O conteúdo original fica entre `q` e `Q`, e cada `q` que ele deixar
/// aberto é fechado: o que ele deixar de transformação ou cor não afeta o
/// nosso, que vem depois.
fn wrap_contents(
    inc: &mut IncrementalDocument,
    old: Vec<Object>,
    content: &str,
    depth: usize,
) -> Result<Vec<Object>, EditError> {
    let open = add(inc, Stream::new(Dictionary::new(), b"q\n".to_vec()))?;
    let mut ours = "Q\n".repeat(depth + 1).into_bytes();
    ours.extend_from_slice(content.as_bytes());
    let mut ours = Stream::new(Dictionary::new(), ours);
    if ours.content.len() > 1024 {
        let _ = ours.compress();
    }
    let ours = add(inc, ours)?;
    let mut list = vec![Object::Reference(open)];
    list.extend(old);
    list.push(Object::Reference(ours));
    Ok(list)
}

/// Grava a página editada; devolve o tamanho final da lista de anotações,
/// se ela mudou. `depth` é quantos `q` o conteúdo original deixa abertos.
fn finish_page(
    inc: &mut IncrementalDocument,
    page: ObjectId,
    edit: PageEdit,
    depth: usize,
) -> Result<Option<usize>, EditError> {
    let contents = if edit.content.is_empty() {
        edit.replaced.clone()
    } else if let Some(old) = edit.replaced.clone() {
        Some(wrap_contents(inc, old, &edit.content, depth)?)
    } else {
        let old: Vec<Object> = object(inc, page)
            .and_then(|p| p.as_dict().ok())
            .and_then(|d| d.get(b"Contents").ok())
            .map(|c| match c {
                Object::Reference(id) => match object(inc, *id) {
                    Some(Object::Array(a)) => a.clone(),
                    _ => vec![Object::Reference(*id)],
                },
                Object::Array(a) => a.clone(),
                _ => Vec::new(),
            })
            .unwrap_or_default();
        Some(wrap_contents(inc, old, &edit.content, depth)?)
    };
    inc.opt_clone_object_to_new_document(page)
        .map_err(|_| EditError::Unsupported)?;
    let dict = inc
        .new_document
        .get_dictionary_mut(page)
        .map_err(|_| EditError::Unsupported)?;
    let mut count = None;
    if let Some(list) = edit.annots {
        count = Some(list.len());
        if list.is_empty() {
            dict.remove(b"Annots");
        } else {
            dict.set("Annots", list);
        }
    }
    if let Some(res) = edit.resources {
        dict.set("Resources", res);
    }
    if let Some(list) = contents {
        dict.set("Contents", list);
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    // O mesmo módulo dos testes de `document.rs` (carregar duas vezes é
    // `clippy::duplicate_mod`).
    use crate::document::common;

    #[test]
    fn verify_refuses_garbage_and_wrong_page_count() {
        let any = Document::open(common::sample()).unwrap();
        assert!(matches!(
            verify(&any, b"%PDF-1.7 lixo", 1, &[]),
            Err(EditError::Verify(_))
        ));
        assert!(matches!(
            verify(&any, b"nada", 1, &[]),
            Err(EditError::Verify(_))
        ));
    }
}
