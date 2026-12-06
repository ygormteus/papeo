//! Modelo de um `.docx` para a tela e, na etapa 2, para a gravação por
//! recorte (spec 50). Unidades do arquivo: twips (1/20 pt) para recuos,
//! espaçamentos e larguras; meios-pontos para o tamanho da letra; EMU para
//! imagens; oitavos de ponto para bordas.

use std::ops::Range;

/// Intervalo de bytes no XML da parte de origem do bloco ou item.
pub type Span = Range<usize>;

/// Formatação de caractere já resolvida (padrões do documento, estilo do
/// parágrafo, estilo de caractere e formatação direta).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunFmt {
    /// Família (a latina; temas `+mn`/`+mj` já trocados pelo nome).
    pub font: Option<String>,
    /// Meios-pontos (`22` = 11 pt).
    pub size: Option<u32>,
    pub bold: bool,
    pub italic: bool,
    /// Estilo do sublinhado do arquivo (`single`, `double`, `wave`…).
    pub underline: Option<String>,
    pub strike: bool,
    pub double_strike: bool,
    /// `RRGGBB`, sem `auto`.
    pub color: Option<String>,
    /// `RRGGBB` do realce (nome do Word convertido) ou do sombreamento.
    pub highlight: Option<String>,
    pub vert: VertAlign,
    pub caps: bool,
    pub small_caps: bool,
    /// Texto oculto (`w:vanish`): não aparece, mas fica no arquivo.
    pub hidden: bool,
    /// Idioma (`pt-BR`), para o corretor (R25).
    pub lang: Option<String>,
    /// Estilo de caractere aplicado (id), se houver.
    pub style: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VertAlign {
    #[default]
    Baseline,
    Super,
    Sub,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

/// Regra da altura da linha (`w:spacing/@lineRule`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LineRule {
    /// `line` em 240 avos de linha simples.
    #[default]
    Auto,
    /// `line` em twips, no mínimo.
    AtLeast,
    /// `line` em twips, exata.
    Exact,
}

/// Formatação de parágrafo já resolvida.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParaFmt {
    pub align: Align,
    pub ind_left: i32,
    pub ind_right: i32,
    /// Primeira linha: positivo recua, negativo é deslocamento (`hanging`).
    pub ind_first: i32,
    pub space_before: u32,
    pub space_after: u32,
    /// `None`: linha simples.
    pub line: Option<(u32, LineRule)>,
    pub keep_next: bool,
    pub keep_lines: bool,
    pub page_break_before: bool,
    pub widow_control: bool,
    /// Nível de tópico (0 = Título 1), do estilo ou direto.
    pub outline: Option<u8>,
    /// Sombreamento do parágrafo, `RRGGBB`.
    pub shading: Option<String>,
    /// Direita para a esquerda.
    pub bidi: bool,
}

/// Rótulo de lista calculado como no Word.
#[derive(Debug, Clone, PartialEq)]
pub struct ListMark {
    pub num_id: u32,
    pub level: u8,
    /// Texto mostrado (`"1.2."`, `"a)"`, `"•"`).
    pub label: String,
    pub bullet: bool,
    /// Formatação do rótulo (a do nível sobre a do parágrafo).
    pub fmt: RunFmt,
}

/// Por que um parágrafo não pode ser editado por dentro (R12, R13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lock {
    /// Tem alteração controlada (inserção, exclusão, movimento ou troca de
    /// formatação).
    Revision,
    /// Faz parte do resultado de um campo que atravessa parágrafos
    /// (sumário, por exemplo).
    Field,
}

/// O que um item ou bloco travado é (R12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeptKind {
    /// Campo, com a instrução (`PAGE`, `TOC \o "1-3"`).
    Field(String),
    ContentControl,
    TextBox,
    Shape,
    Chart,
    SmartArt,
    Equation,
    Object,
    /// Imagem ligada a um arquivo de fora, nunca buscada (R21).
    LinkedImage,
    /// HTML ou outro documento incorporado (`altChunk`).
    Embedded,
    /// Subdocumento externo.
    SubDocument,
    /// Elemento que o Papeo não conhece.
    Unknown(String),
    /// Filho de `w:r` que o Papeo não mostra (`w:pgNum`, `w:contentPart`,
    /// datas): guardado só para não sumir ao reescrever o parágrafo.
    Hidden(String),
}

/// Tipo de alteração controlada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevKind {
    Insert,
    Delete,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Revision {
    pub kind: RevKind,
    pub author: String,
}

/// Marcas invisíveis que precisam ficar no mesmo ponto do texto (R11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkKind {
    BookmarkStart,
    BookmarkEnd,
    CommentStart,
    CommentEnd,
    /// `proofErr`, `permStart`, `lastRenderedPageBreak` e afins.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakKind {
    Line,
    Page,
    Column,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    Footnote,
    Endnote,
}

/// Imagem no texto ou flutuante.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    /// Parte no pacote (`word/media/image1.png`).
    pub part: String,
    pub width_emu: u64,
    pub height_emu: u64,
    /// `wp:anchor` (flutuante): aparece junto do parágrafo (R9).
    pub floating: bool,
    /// Texto alternativo (`descr`, ou `title`).
    pub alt: String,
}

/// Item de um parágrafo, na ordem do arquivo.
///
/// `src` é o trecho do XML que o item reproduz na gravação: o `w:r`
/// inteiro para texto, tabulação e quebra (de onde sai o `w:rPr`); o
/// próprio elemento para imagem, chamada de nota ou de comentário e
/// travados dentro de um trecho (`w:drawing`, `w:pict`, `w:ruby`…); os
/// trechos do `begin` ao `end` para campos; o próprio elemento para
/// marcadores e travados no nível do parágrafo (`w:sdt`, `w:fldSimple`).
/// Num parágrafo travado o intervalo pode não descrever o item sozinho.
#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    Text {
        text: String,
        fmt: RunFmt,
        /// Índice em [`crate::docx::Document::links`].
        link: Option<u32>,
        rev: Option<Revision>,
        /// O `w:r` de origem.
        src: Span,
    },
    Tab {
        fmt: RunFmt,
        src: Span,
    },
    Break {
        kind: BreakKind,
        src: Span,
    },
    Image {
        image: Image,
        link: Option<u32>,
        src: Span,
    },
    /// Chamada de nota; `number` é o mostrado (contagem no documento).
    NoteRef {
        kind: NoteKind,
        id: i64,
        number: u32,
        fmt: RunFmt,
        src: Span,
    },
    CommentRef {
        id: i64,
        src: Span,
    },
    Mark {
        kind: MarkKind,
        /// `id` do marcador ou do comentário, quando houver.
        id: Option<i64>,
        /// Nome do início de marcador (`w:name`), alvo dos links internos.
        name: Option<String>,
        src: Span,
    },
    /// Conteúdo travado, mostrado pelo último resultado gravado (`text`).
    Kept {
        kind: KeptKind,
        text: String,
        fmt: RunFmt,
        src: Span,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Paragraph {
    /// Id estável na sessão (único no documento).
    pub id: u32,
    pub src: Span,
    /// Estilo de parágrafo (id), se o arquivo disser.
    pub style: Option<String>,
    pub fmt: ParaFmt,
    /// Formatação da marca de parágrafo (tamanho da linha vazia).
    pub mark_fmt: RunFmt,
    pub list: Option<ListMark>,
    pub items: Vec<Inline>,
    pub lock: Option<Lock>,
    /// A marca de parágrafo é uma inserção ou exclusão controlada.
    pub mark_rev: Option<RevKind>,
    /// Este parágrafo termina uma seção (índice em `Document::sections`).
    pub section_end: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Border {
    /// `single`, `double`, `dashed`… (`none`/`nil` nunca chegam aqui).
    pub style: String,
    /// Oitavos de ponto.
    pub size: u32,
    /// `RRGGBB`; `None` é automática (preta).
    pub color: Option<String>,
}

/// Bordas; `None` em cada lado é sem borda.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Borders {
    pub top: Option<Border>,
    pub left: Option<Border>,
    pub bottom: Option<Border>,
    pub right: Option<Border>,
    pub inside_h: Option<Border>,
    pub inside_v: Option<Border>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VMerge {
    #[default]
    None,
    /// Começo de uma mescla vertical.
    Restart,
    /// Continuação: a célula some debaixo da de cima.
    Continue,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CellAlign {
    #[default]
    Top,
    Center,
    Bottom,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub src: Span,
    /// Colunas da grade que a célula ocupa.
    pub grid_span: u32,
    pub v_merge: VMerge,
    /// Linhas ocupadas, calculado: `1` sem mescla, `0` nas continuações.
    pub row_span: u32,
    /// Largura pedida, em twips (`None`: automática).
    pub width: Option<u32>,
    pub shading: Option<String>,
    /// Bordas da própria célula (sobrepõem as da tabela).
    pub borders: Borders,
    pub v_align: CellAlign,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub src: Span,
    /// Repete no alto de cada página.
    pub header: bool,
    pub cant_split: bool,
    /// Altura em twips e se é exata.
    pub height: Option<(u32, bool)>,
    /// Colunas da grade vazias antes da primeira célula.
    pub grid_before: u32,
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub id: u32,
    pub src: Span,
    pub style: Option<String>,
    /// Larguras das colunas da grade, em twips.
    pub grid: Vec<u32>,
    pub borders: Borders,
    pub align: Align,
    /// Recuo da tabela, em twips.
    pub indent: i32,
    /// Margens internas das células à esquerda e à direita, em twips
    /// (`None`: as padrão do Word, 108).
    pub cell_margins: Option<(u32, u32)>,
    pub rows: Vec<Row>,
    /// A tabela tem alteração controlada (linhas ou células).
    pub lock: Option<Lock>,
}

/// Bloco travado (R12): mostrado pelos blocos de dentro, editado só inteiro.
#[derive(Debug, Clone, PartialEq)]
pub struct KeptBlock {
    pub id: u32,
    pub src: Span,
    pub kind: KeptKind,
    /// O que aparece (vazio quando não há resultado gravado).
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Paragraph(Paragraph),
    Table(Table),
    Kept(KeptBlock),
}

impl Block {
    pub fn id(&self) -> u32 {
        match self {
            Block::Paragraph(p) => p.id,
            Block::Table(t) => t.id,
            Block::Kept(k) => k.id,
        }
    }
}

/// Partes de cabeçalho e rodapé de uma seção (caminhos no pacote).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeaderRefs {
    pub default: Option<String>,
    pub first: Option<String>,
    pub even: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionStart {
    NextPage,
    Continuous,
    EvenPage,
    OddPage,
    NextColumn,
}

/// Configuração de página de uma seção (twips).
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub page_width: u32,
    pub page_height: u32,
    pub landscape: bool,
    pub margin_top: i32,
    pub margin_right: u32,
    pub margin_bottom: i32,
    pub margin_left: u32,
    pub margin_header: u32,
    pub margin_footer: u32,
    pub gutter: u32,
    pub columns: u32,
    pub start: SectionStart,
    /// Primeira página com cabeçalho e rodapé próprios.
    pub title_page: bool,
    /// Herdados da seção anterior quando a seção não diz (como no Word).
    pub headers: HeaderRefs,
    pub footers: HeaderRefs,
}

impl Default for Section {
    /// Padrão do Word sem `sectPr`: Letter, margens de 1 pol (1,25 nas
    /// laterais).
    fn default() -> Section {
        Section {
            page_width: 12_240,
            page_height: 15_840,
            landscape: false,
            margin_top: 1440,
            margin_right: 1800,
            margin_bottom: 1440,
            margin_left: 1800,
            margin_header: 720,
            margin_footer: 720,
            gutter: 0,
            columns: 1,
            start: SectionStart::NextPage,
            title_page: false,
            headers: HeaderRefs::default(),
            footers: HeaderRefs::default(),
        }
    }
}

/// Destino de um link. Nunca aberto pelo crate (R21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    /// Endereço externo, como está no arquivo.
    Url(String),
    /// Marcador dentro do documento.
    Anchor(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub kind: NoteKind,
    pub id: i64,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Comment {
    pub id: i64,
    pub author: String,
    pub initials: String,
    /// Como está no arquivo (ISO 8601).
    pub date: Option<String>,
    pub blocks: Vec<Block>,
}

/// Estilo do documento, para a lista de estilos (R6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleInfo {
    pub id: String,
    /// Nome do arquivo (`heading 1`, `Normal`, `Title`).
    pub name: String,
    pub kind: StyleKind,
    /// Prioridade de exibição do Word (`uiPriority`; menor primeiro).
    pub priority: Option<u32>,
    pub hidden: bool,
    pub quick: bool,
    /// Estilo do parágrafo seguinte (`w:next`), para o Enter (spec 50 R4).
    pub next: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleKind {
    Paragraph,
    Character,
    Table,
    Numbering,
}
