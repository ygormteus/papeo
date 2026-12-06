//! Edições que a interface manda gravar (spec 50, etapa 2).
//!
//! A interface é dona do documento em edição e do desfazer; o crate guarda
//! o documento como foi aberto e grava "original + edição". Uma edição é o
//! corpo inteiro na ordem nova: cada bloco é um original intacto
//! ([`EditBlock::Keep`]) ou um bloco reescrito, que aponta (`from`) para o
//! original de onde veio quando houver. Ids e intervalos são os do
//! documento aberto, estáveis durante toda a sessão.

use super::model::{Block, BreakKind, Inline, ParaFmt, Paragraph, RunFmt, Span, Table, VMerge};

/// Documento editado: o corpo na ordem nova e as imagens novas.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Edit {
    pub body: Vec<EditBlock>,
    /// Bytes das imagens inseridas; [`EditInline::Image`] aponta para elas
    /// por `part = "new:<índice>"`.
    pub images: Vec<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EditBlock {
    /// Bloco original (do corpo ou de dentro da célula), copiado byte a byte.
    Keep(u32),
    Paragraph(EditPara),
    Table(EditTable),
}

/// Parágrafo reescrito.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EditPara {
    /// Parágrafo original de onde veio (mesmo id em dois parágrafos quando
    /// a pessoa o dividiu com Enter): de lá saem a abertura `w:p`, o `w:pPr`
    /// e o que a edição não mudou. Parágrafo travado não pode ser reescrito.
    pub from: Option<u32>,
    pub style: Option<String>,
    /// Formatação desejada. `None`: a de `from` (ou nenhuma direta). Só as
    /// propriedades diferentes da de referência (a de `from`, ou a herdada
    /// do estilo e da lista) viram formatação direta.
    pub fmt: Option<ParaFmt>,
    pub list: Option<ListRef>,
    pub items: Vec<EditInline>,
}

/// Lista do parágrafo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListRef {
    /// Lista que já existe no arquivo.
    Num { num_id: u32, level: u8 },
    /// Lista nova; parágrafos com a mesma `key` são a mesma lista. Com
    /// `restart_of`, recomeça a contagem da lista `numId` indicada (mesma
    /// definição, `startOverride`).
    New {
        key: u32,
        bullet: bool,
        level: u8,
        restart_of: Option<u32>,
    },
}

/// Item de um parágrafo reescrito.
#[derive(Debug, Clone, PartialEq)]
pub enum EditInline {
    /// Texto. `from` é o trecho original (`w:r`) de onde veio: com `fmt`
    /// `None` ou igual à dele, o `w:rPr` sai copiado.
    Text {
        text: String,
        fmt: Option<RunFmt>,
        /// Índice de link do documento aberto.
        link: Option<u32>,
        from: Option<Span>,
    },
    Tab {
        fmt: Option<RunFmt>,
        from: Option<Span>,
    },
    Break(BreakKind),
    /// Item original copiado como está: marcador, âncora de comentário,
    /// campo, controle de conteúdo, travado, chamada de nota ou comentário.
    Keep(Span),
    /// Imagem no texto: a original (`src`, com o tamanho trocado se mudou)
    /// ou nova (`part` = parte do pacote ou `new:<n>`).
    Image {
        src: Option<Span>,
        part: String,
        width_emu: u64,
        height_emu: u64,
        alt: String,
        link: Option<u32>,
    },
}

/// Tabela reescrita (texto das células, linhas e colunas).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EditTable {
    /// Tabela original: de lá saem `w:tblPr` e, com a mesma grade,
    /// `w:tblGrid`. Sem `from`, tabela nova com bordas simples.
    pub from: Option<u32>,
    /// Larguras das colunas, em twips.
    pub grid: Vec<u32>,
    pub rows: Vec<EditRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EditRow {
    /// Linha original da mesma tabela, copiada.
    Keep(Span),
    New {
        /// Linha original de onde copiar `w:trPr`.
        like: Option<Span>,
        grid_before: u32,
        cells: Vec<EditCell>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum EditCell {
    /// Célula original da mesma tabela, copiada.
    Keep(Span),
    New {
        /// Célula original de onde copiar `w:tcPr`.
        like: Option<Span>,
        /// Largura em twips (`None`: a de `like`).
        width: Option<u32>,
        grid_span: u32,
        v_merge: VMerge,
        blocks: Vec<EditBlock>,
    },
}

impl Edit {
    /// Edição que não muda nada: todos os blocos do corpo, na ordem.
    pub fn unchanged(body: &[Block]) -> Edit {
        Edit {
            body: body.iter().map(|b| EditBlock::Keep(b.id())).collect(),
            images: Vec::new(),
        }
    }
}

impl EditPara {
    /// O parágrafo original como edição (ponto de partida para mudar).
    pub fn from_paragraph(p: &Paragraph) -> EditPara {
        EditPara {
            from: Some(p.id),
            style: p.style.clone(),
            fmt: Some(p.fmt.clone()),
            list: p.list.as_ref().map(|l| ListRef::Num {
                num_id: l.num_id,
                level: l.level,
            }),
            items: p.items.iter().map(EditInline::from_inline).collect(),
        }
    }
}

impl EditInline {
    pub fn from_inline(it: &Inline) -> EditInline {
        match it {
            Inline::Text {
                text,
                fmt,
                link,
                src,
                ..
            } => EditInline::Text {
                text: text.clone(),
                fmt: Some(fmt.clone()),
                link: *link,
                from: Some(src.clone()),
            },
            Inline::Tab { fmt, src } => EditInline::Tab {
                fmt: Some(fmt.clone()),
                from: Some(src.clone()),
            },
            Inline::Break { kind, .. } => EditInline::Break(*kind),
            Inline::Image { image, link, src } => EditInline::Image {
                src: Some(src.clone()),
                part: image.part.clone(),
                width_emu: image.width_emu,
                height_emu: image.height_emu,
                alt: image.alt.clone(),
                link: *link,
            },
            Inline::NoteRef { src, .. }
            | Inline::CommentRef { src, .. }
            | Inline::Mark { src, .. }
            | Inline::Kept { src, .. } => EditInline::Keep(src.clone()),
        }
    }
}

impl EditTable {
    /// A tabela original como edição: linhas mantidas (troque por
    /// [`EditRow::New`] as que mudarem).
    pub fn from_table(t: &Table) -> EditTable {
        EditTable {
            from: Some(t.id),
            grid: t.grid.clone(),
            rows: t
                .rows
                .iter()
                .map(|r| EditRow::Keep(r.src.clone()))
                .collect(),
        }
    }
}
