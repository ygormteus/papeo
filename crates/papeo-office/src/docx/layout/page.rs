//! Páginas (spec 50 R18): blocos em fatias (linhas e linhas de tabela),
//! paginação com "manter com o próximo", "manter linhas juntas", viúvas e
//! órfãs, quebras explícitas e seções; cabeçalho e rodapé por página,
//! notas de rodapé no pé da página e notas de fim depois do corpo.

use super::text::{layout_para, rgb, Ctx, Fields, PT_PER_TWIP};
use super::{Op, Rgb};
use crate::docx::{
    Align, Block, Border, Borders, CellAlign, NoteKind, Paragraph, Section, SectionStart, Table,
    VMerge,
};
use std::collections::HashMap;

/// Uma página pronta: tamanho em pontos e o desenho (origem no topo).
pub(crate) struct Page {
    pub(crate) w: f32,
    pub(crate) h: f32,
    pub(crate) ops: Vec<Op>,
}

/// Margem interna padrão das células (108 twips, 5,4 pt).
const CELL_PAD: u32 = 108;

/// Pedaço indivisível do corpo.
struct Slice {
    h: f32,
    before: f32,
    after: f32,
    /// Desenho relativo ao topo da fatia (depois do espaço antes) e à
    /// esquerda da coluna.
    ops: Vec<Op>,
    /// Fica na mesma página que a seguinte.
    keep: bool,
    break_before: bool,
    notes: Vec<i64>,
    section: usize,
    /// Linha de tabela: tabela e se é de cabeçalho (repetida).
    row: Option<(u32, bool)>,
}

impl Slice {
    fn of(h: f32, ops: Vec<Op>, section: usize) -> Slice {
        Slice {
            h,
            before: 0.0,
            after: 0.0,
            ops,
            keep: false,
            break_before: false,
            notes: Vec::new(),
            section,
            row: None,
        }
    }
}

fn shifted(ops: &[Op], dx: f32, dy: f32) -> impl Iterator<Item = Op> + '_ {
    ops.iter().map(move |o| {
        let mut o = o.clone();
        o.shift(dx, dy);
        o
    })
}

/// Largura útil da seção (pontos).
fn text_width(s: &Section) -> f32 {
    (s.page_width as f32 - s.margin_left as f32 - s.margin_right as f32 - s.gutter as f32)
        * PT_PER_TWIP
}

/// Fatias de um parágrafo (uma por linha).
fn para_slices(ctx: &Ctx, p: &Paragraph, w: f32, section: usize, out: &mut Vec<Slice>) {
    let pb = layout_para(ctx, p, w);
    let n = pb.lines.len();
    let f = &p.fmt;
    let shade = rgb(f.shading.as_deref());
    let (l, r) = (
        f.ind_left as f32 * PT_PER_TWIP,
        f.ind_right as f32 * PT_PER_TWIP,
    );
    let mut br = f.page_break_before;
    for (i, line) in pb.lines.into_iter().enumerate() {
        let mut ops = Vec::with_capacity(line.ops.len() + 1);
        if let Some(c) = shade {
            ops.push(Op::Rect {
                x: l,
                y: 0.0,
                w: w - l - r,
                h: line.h,
                color: c,
            });
        }
        ops.extend(line.ops);
        let widow = f.widow_control && n >= 2 && (i == 0 || i + 2 == n);
        out.push(Slice {
            h: line.h,
            before: if i == 0 { pb.before } else { 0.0 },
            after: if i + 1 == n { pb.after } else { 0.0 },
            ops,
            keep: (f.keep_lines && i + 1 < n) || widow || (f.keep_next && i + 1 == n),
            break_before: br,
            notes: line.notes,
            section,
            row: None,
        });
        br = line.page_break;
    }
    // Quebra de página no fim do parágrafo: o próximo bloco começa depois.
    if br {
        if let Some(last) = out.last_mut() {
            last.keep = false;
        }
        out.push(Slice {
            break_before: true,
            ..Slice::of(0.0, Vec::new(), section)
        });
    }
}

/// Blocos empilhados sem paginação (célula, cabeçalho, nota): desenho e
/// altura.
pub(crate) fn stack(ctx: &Ctx, blocks: &[Block], w: f32) -> (Vec<Op>, f32) {
    let (ops, h, _) = stack_notes(ctx, blocks, w);
    (ops, h)
}

/// Como `stack`, com as chamadas de nota de rodapé do conteúdo.
fn stack_notes(ctx: &Ctx, blocks: &[Block], w: f32) -> (Vec<Op>, f32, Vec<i64>) {
    let mut slices = Vec::new();
    for b in blocks {
        block_slices(ctx, b, w, &mut 0, &mut slices);
    }
    let mut ops = Vec::new();
    let mut notes = Vec::new();
    let mut y = 0.0;
    for s in slices {
        y += s.before;
        ops.extend(shifted(&s.ops, 0.0, y));
        y += s.h + s.after;
        for n in s.notes {
            if !notes.contains(&n) {
                notes.push(n);
            }
        }
    }
    (ops, y, notes)
}

/// Teto de colunas da grade desenhada (arquivo hostil).
const MAX_COLS: usize = 1000;

fn block_slices(ctx: &Ctx, b: &Block, w: f32, section: &mut usize, out: &mut Vec<Slice>) {
    match b {
        Block::Paragraph(p) => {
            para_slices(ctx, p, w, *section, out);
            if p.section_end.is_some() {
                *section += 1;
            }
        }
        Block::Table(t) => table_slices(ctx, t, w, *section, out),
        Block::Kept(k) => {
            for b in &k.blocks {
                block_slices(ctx, b, w, section, out);
            }
        }
    }
}

fn border_ops(ops: &mut Vec<Op>, b: Option<&Border>, x1: f32, y1: f32, x2: f32, y2: f32) {
    let Some(b) = b else { return };
    if matches!(b.style.as_str(), "nil" | "none" | "") {
        return;
    }
    let w = (b.size as f32 / 8.0).max(0.25);
    let color = rgb(b.color.as_deref()).unwrap_or_default();
    let offs: &[f32] = if b.style == "double" {
        &[-w, w]
    } else {
        &[0.0]
    };
    let vertical = (x1 - x2).abs() < 0.01;
    for d in offs {
        let (dx, dy) = if vertical { (*d, 0.0) } else { (0.0, *d) };
        ops.push(Op::Line {
            x1: x1 + dx,
            y1: y1 + dy,
            x2: x2 + dx,
            y2: y2 + dy,
            w,
            color,
        });
    }
}

/// Fatias de uma tabela (uma por linha; as de cabeçalho repetem).
fn table_slices(ctx: &Ctx, t: &Table, avail: f32, section: usize, out: &mut Vec<Slice>) {
    let cols = t
        .rows
        .iter()
        .map(|r| {
            r.cells
                .iter()
                .fold(r.grid_before, |a, c| a.saturating_add(c.grid_span.max(1)))
        })
        .max()
        .unwrap_or(0)
        .min(MAX_COLS as u32) as usize;
    let mut grid: Vec<f32> = t
        .grid
        .iter()
        .take(MAX_COLS)
        .map(|&g| g as f32 * PT_PER_TWIP)
        .collect();
    if grid.len() < cols || grid.iter().all(|g| *g <= 0.0) {
        let n = cols.max(1);
        grid = vec![avail / n as f32; n];
    }
    let total: f32 = grid.iter().sum();
    let x0 = match t.align {
        Align::Center => (avail - total) / 2.0,
        Align::Right => avail - total,
        _ => t.indent as f32 * PT_PER_TWIP,
    };
    // Começo de cada coluna (somas acumuladas).
    let mut starts = Vec::with_capacity(grid.len() + 1);
    let mut acc = x0;
    starts.push(acc);
    for g in &grid {
        acc += g;
        starts.push(acc);
    }
    let col_x = |c: usize| starts[c.min(grid.len())];
    let (pad_l, pad_r) = t.cell_margins.unwrap_or((CELL_PAD, CELL_PAD));
    let (pad_l, pad_r) = (pad_l as f32 * PT_PER_TWIP, pad_r as f32 * PT_PER_TWIP);
    let nrows = t.rows.len();

    // Conteúdo de cada célula e altura de cada linha.
    struct CellBox {
        row: usize,
        col: usize,
        span: usize,
        rows: usize,
        /// Posição na linha do modelo.
        idx: usize,
        ops: Vec<Op>,
        h: f32,
        cont: bool,
        notes: Vec<i64>,
    }
    let mut cells: Vec<CellBox> = Vec::new();
    let mut heights = vec![0.0f32; nrows];
    for (ri, row) in t.rows.iter().enumerate() {
        let mut col = row.grid_before as usize;
        for (idx, cell) in row.cells.iter().enumerate() {
            let span = cell.grid_span.max(1) as usize;
            let w = col_x(col + span) - col_x(col);
            let cont = cell.v_merge == VMerge::Continue;
            let (ops, h, notes) = if cont {
                (Vec::new(), 0.0, Vec::new())
            } else {
                stack_notes(ctx, &cell.blocks, (w - pad_l - pad_r).max(4.0))
            };
            let rows = if cell.v_merge == VMerge::Restart {
                cell.row_span.max(1) as usize
            } else {
                1
            };
            if rows == 1 && !cont {
                heights[ri] = heights[ri].max(h);
            }
            cells.push(CellBox {
                row: ri,
                col,
                span,
                rows: rows.min(nrows - ri),
                idx,
                ops,
                h,
                cont,
                notes,
            });
            col = col.saturating_add(span);
        }
        if let Some((v, exact)) = row.height {
            let v = v as f32 * PT_PER_TWIP;
            heights[ri] = if exact { v } else { heights[ri].max(v) };
        }
        heights[ri] = heights[ri].max(2.0);
    }
    // Mescla vertical: a última linha cresce até caber.
    for c in cells.iter().filter(|c| c.rows > 1) {
        let have: f32 = heights[c.row..c.row + c.rows].iter().sum();
        if c.h > have {
            heights[c.row + c.rows - 1] += c.h - have;
        }
    }

    let edge = |own: Option<&Border>,
                outer: bool,
                table_outer: &Option<Border>,
                inner: &Option<Border>| {
        own.cloned().or_else(|| {
            if outer {
                table_outer.clone()
            } else {
                inner.clone()
            }
        })
    };
    let tb: &Borders = &t.borders;
    let mut row_ops: Vec<Vec<Op>> = (0..nrows).map(|_| Vec::new()).collect();
    for c in &cells {
        if c.cont {
            continue;
        }
        let model = &t.rows[c.row].cells[c.idx];
        let (x, w) = (col_x(c.col), col_x(c.col + c.span) - col_x(c.col));
        let h: f32 = heights[c.row..c.row + c.rows].iter().sum();
        let ops = &mut row_ops[c.row];
        if let Some(fill) = rgb(model.shading.as_deref()) {
            ops.push(Op::Rect {
                x,
                y: 0.0,
                w,
                h,
                color: fill,
            });
        }
        let dy = match model.v_align {
            CellAlign::Top => 0.0,
            CellAlign::Center => ((h - c.h) / 2.0).max(0.0),
            CellAlign::Bottom => (h - c.h).max(0.0),
        };
        ops.extend(shifted(&c.ops, x + pad_l, dy));
        let b = &model.borders;
        let last_row = c.row + c.rows >= nrows;
        let right_edge = c.col + c.span >= grid.len();
        border_ops(
            ops,
            edge(b.top.as_ref(), c.row == 0, &tb.top, &tb.inside_h).as_ref(),
            x,
            0.0,
            x + w,
            0.0,
        );
        border_ops(
            ops,
            edge(b.bottom.as_ref(), last_row, &tb.bottom, &tb.inside_h).as_ref(),
            x,
            h,
            x + w,
            h,
        );
        border_ops(
            ops,
            edge(b.left.as_ref(), c.col == 0, &tb.left, &tb.inside_v).as_ref(),
            x,
            0.0,
            x,
            h,
        );
        border_ops(
            ops,
            edge(b.right.as_ref(), right_edge, &tb.right, &tb.inside_v).as_ref(),
            x + w,
            0.0,
            x + w,
            h,
        );
    }
    // Linhas presas por mescla vertical ficam na mesma página.
    let mut tied = vec![false; nrows];
    for c in cells.iter().filter(|c| c.rows > 1) {
        for t in tied.iter_mut().skip(c.row).take(c.rows - 1) {
            *t = true;
        }
    }
    let mut row_notes: Vec<Vec<i64>> = vec![Vec::new(); nrows];
    for c in &cells {
        for &n in &c.notes {
            if !row_notes[c.row].contains(&n) {
                row_notes[c.row].push(n);
            }
        }
    }
    let mut header = true;
    for (ri, ((row, ops), notes)) in t.rows.iter().zip(row_ops).zip(row_notes).enumerate() {
        header &= row.header;
        out.push(Slice {
            keep: header || tied[ri],
            row: Some((t.id, header)),
            notes,
            ..Slice::of(heights[ri], ops, section)
        });
    }
}

/// Geometria do corpo numa página.
struct Geom {
    w: f32,
    h: f32,
    left: f32,
    top: f32,
    bottom: f32,
}

/// Qual cabeçalho (ou rodapé) a página usa.
fn variant<'a>(
    refs: &'a crate::docx::HeaderRefs,
    s: &Section,
    first: bool,
    even: bool,
    even_odd: bool,
) -> Option<&'a str> {
    if s.title_page && first {
        refs.first.as_deref()
    } else if even_odd && even {
        refs.even.as_deref()
    } else {
        refs.default.as_deref()
    }
}

struct Pager<'a, 'c> {
    ctx: &'c Ctx<'a>,
    sections: Vec<Section>,
    pages: Vec<Page>,
    /// Seção e se é a primeira da seção, por página.
    info: Vec<(usize, bool)>,
    notes: HashMap<i64, (Vec<Op>, f32)>,
}

impl Pager<'_, '_> {
    fn sec(&self, i: usize) -> &Section {
        &self.sections[i.min(self.sections.len() - 1)]
    }

    fn story_height(&self, part: Option<&str>, w: f32) -> f32 {
        part.and_then(|p| self.ctx.doc.story(p))
            .map_or(0.0, |b| stack(self.ctx, b, w).1)
    }

    fn geom(&self, si: usize, first: bool, number: usize) -> Geom {
        let s = self.sec(si);
        let even = number.is_multiple_of(2);
        let eo = self.ctx.doc.even_and_odd_headers();
        let tw = text_width(s);
        let hh = self.story_height(variant(&s.headers, s, first, even, eo), tw);
        let fh = self.story_height(variant(&s.footers, s, first, even, eo), tw);
        let t = |v: f32| v * PT_PER_TWIP;
        let top = if s.margin_top < 0 {
            s.margin_top.unsigned_abs() as f32 * PT_PER_TWIP
        } else {
            t(s.margin_top as f32).max(t(s.margin_header as f32) + hh)
        };
        let h = t(s.page_height as f32);
        let bottom_margin = if s.margin_bottom < 0 {
            s.margin_bottom.unsigned_abs() as f32 * PT_PER_TWIP
        } else {
            t(s.margin_bottom as f32).max(t(s.margin_footer as f32) + fh)
        };
        Geom {
            w: t(s.page_width as f32),
            h,
            left: t((s.margin_left + s.gutter) as f32),
            top,
            bottom: (h - bottom_margin).max(top + 36.0),
        }
    }

    fn note(&mut self, id: i64, w: f32) -> f32 {
        if let Some(n) = self.notes.get(&id) {
            return n.1;
        }
        let blocks = self
            .ctx
            .doc
            .notes()
            .iter()
            .find(|n| n.kind == NoteKind::Footnote && n.id == id)
            .map(|n| n.blocks.as_slice())
            .unwrap_or(&[]);
        let n = stack(self.ctx, blocks, w);
        let h = n.1;
        self.notes.insert(id, n);
        h
    }
}

/// Espaço da linha que separa as notas do texto.
const NOTE_SEP: f32 = 12.0;

/// Pagina o corpo e as notas de fim; devolve as páginas com o corpo e
/// as notas de rodapé, e as seções de cada página.
pub(crate) fn paginate(ctx: &Ctx) -> Vec<Page> {
    let doc = ctx.doc;
    let mut sections: Vec<Section> = doc.sections().to_vec();
    if sections.is_empty() {
        sections.push(Section::default());
    }
    let mut p = Pager {
        ctx,
        sections,
        pages: Vec::new(),
        info: Vec::new(),
        notes: HashMap::new(),
    };

    // Fatias do corpo, cada bloco na largura da sua seção.
    let mut slices: Vec<Slice> = Vec::new();
    let mut section = 0;
    for b in doc.body() {
        let w = text_width(p.sec(section));
        block_slices(ctx, b, w, &mut section, &mut slices);
    }
    // Notas de fim depois do corpo, com uma linha separadora.
    let ends: Vec<_> = doc
        .notes()
        .iter()
        .filter(|n| n.kind == NoteKind::Endnote && !n.blocks.is_empty())
        .collect();
    if !ends.is_empty() {
        let last = section.min(p.sections.len() - 1);
        let w = text_width(p.sec(last));
        slices.push(Slice::of(
            NOTE_SEP,
            vec![Op::Line {
                x1: 0.0,
                y1: NOTE_SEP / 2.0,
                x2: 144.0f32.min(w),
                y2: NOTE_SEP / 2.0,
                w: 0.5,
                color: Rgb::default(),
            }],
            last,
        ));
        for n in ends {
            for b in &n.blocks {
                block_slices(ctx, b, w, &mut last.clone(), &mut slices);
            }
        }
    }
    if slices.is_empty() {
        slices.push(Slice::of(0.0, Vec::new(), 0));
    }

    // Uma página por vez.
    let mut i = 0;
    let mut cur_section = usize::MAX;
    let mut natural = false;
    let mut headers: HashMap<u32, Vec<usize>> = HashMap::new();
    for (k, s) in slices.iter().enumerate() {
        if let Some((t, true)) = s.row {
            headers.entry(t).or_default().push(k);
        }
    }
    while i < slices.len() {
        // Página nova.
        let si = slices[i].section;
        let first = si != cur_section;
        if first && cur_section != usize::MAX {
            // Seção que começa em página par ou ímpar: página em branco.
            let number = p.pages.len() + 1;
            let parity = match p.sec(si).start {
                SectionStart::EvenPage => Some(0),
                SectionStart::OddPage => Some(1),
                _ => None,
            };
            if parity.is_some_and(|want| number % 2 != want) {
                let g = p.geom(cur_section, false, number);
                p.pages.push(Page {
                    w: g.w,
                    h: g.h,
                    ops: Vec::new(),
                });
                p.info.push((cur_section, false));
            }
        }
        cur_section = si;
        let number = p.pages.len() + 1;
        let g = p.geom(si, first, number);
        let mut ops: Vec<Op> = Vec::new();
        let mut y = g.top;
        let mut placed: Vec<(usize, usize, f32, usize)> = Vec::new(); // fatia, ops, y, notas
        let mut notes: Vec<i64> = Vec::new();
        let mut notes_h = 0.0f32;
        let start = i;
        let body_w = text_width(p.sec(si));

        // Continuação de tabela: repete o cabeçalho.
        if let Some((t, false)) = slices[i].row {
            if i > 0 && slices[i - 1].row.is_some_and(|r| r.0 == t) {
                for &k in headers.get(&t).map(Vec::as_slice).unwrap_or(&[]) {
                    ops.extend(shifted(&slices[k].ops, g.left, y));
                    y += slices[k].h;
                }
            }
        }
        let header_end = y;

        while i < slices.len() {
            let s = &slices[i];
            let empty = placed.is_empty();
            if !empty && s.break_before {
                natural = false;
                break;
            }
            if s.section != si {
                // Seção contínua com o mesmo tamanho de página segue aqui.
                let ns = p.sec(s.section);
                let cs = p.sec(si);
                let same = ns.page_width == cs.page_width && ns.page_height == cs.page_height;
                if !(ns.start == SectionStart::Continuous && same) {
                    natural = false;
                    break;
                }
            }
            let before = if empty && natural { 0.0 } else { s.before };
            // Notas novas desta fatia.
            let mut add = 0.0;
            for &n in &s.notes {
                if !notes.contains(&n) {
                    add += p.note(n, body_w);
                }
            }
            if add > 0.0 && notes.is_empty() {
                add += NOTE_SEP;
            }
            let fits = y + before + s.h <= g.bottom - notes_h - add + 0.01;
            if !fits && !empty {
                // Volta até o começo do "manter junto" (sem esvaziar a página).
                let mut j = i;
                while j > start && slices[j - 1].keep {
                    j -= 1;
                }
                if j > start && j < i {
                    let back = placed.iter().position(|e| e.0 == j).unwrap_or(placed.len());
                    if back > 0 {
                        let (_, o, _, nn) = placed[back];
                        ops.truncate(o);
                        notes.truncate(nn);
                        notes_h = notes_height(&p, &notes);
                        placed.truncate(back);
                        i = j;
                    }
                }
                natural = true;
                break;
            }
            placed.push((i, ops.len(), y, notes.len()));
            y += before;
            ops.extend(shifted(&s.ops, g.left, y));
            y += s.h + s.after;
            for &n in &s.notes {
                if !notes.contains(&n) {
                    notes.push(n);
                }
            }
            notes_h = notes_height(&p, &notes);
            i += 1;
            if i >= slices.len() {
                natural = true;
            }
        }
        if placed.is_empty() && i == start {
            // Nada coube nem cabe (fatia maior que a página): vai assim mesmo.
            let s = &slices[i];
            ops.extend(shifted(&s.ops, g.left, header_end));
            i += 1;
        }
        // Notas de rodapé no pé da página.
        if !notes.is_empty() {
            let mut ny = g.bottom - notes_h;
            ops.push(Op::Line {
                x1: g.left,
                y1: ny + NOTE_SEP / 2.0,
                x2: g.left + 144.0f32.min(body_w),
                y2: ny + NOTE_SEP / 2.0,
                w: 0.5,
                color: Rgb::default(),
            });
            ny += NOTE_SEP;
            for n in &notes {
                if let Some((nops, nh)) = p.notes.get(n) {
                    ops.extend(shifted(nops, g.left, ny));
                    ny += nh;
                }
            }
        }
        p.pages.push(Page {
            w: g.w,
            h: g.h,
            ops,
        });
        p.info.push((si, first));
    }

    // Cabeçalhos e rodapés com os números de página.
    let total = p.pages.len() as u32;
    let eo = doc.even_and_odd_headers();
    for (n, (si, first)) in p.info.clone().into_iter().enumerate() {
        let s = p.sec(si).clone();
        let even = (n + 1).is_multiple_of(2);
        let tw = text_width(&s);
        let page_ctx = Ctx {
            fields: Fields {
                page: Some(n as u32 + 1),
                pages: Some(total),
            },
            ..*ctx
        };
        let left = (s.margin_left + s.gutter) as f32 * PT_PER_TWIP;
        let page_h = s.page_height as f32 * PT_PER_TWIP;
        let mut extra = Vec::new();
        if let Some(blocks) = variant(&s.headers, &s, first, even, eo).and_then(|x| doc.story(x)) {
            let (o, _) = stack(&page_ctx, blocks, tw);
            extra.extend(shifted(&o, left, s.margin_header as f32 * PT_PER_TWIP));
        }
        if let Some(blocks) = variant(&s.footers, &s, first, even, eo).and_then(|x| doc.story(x)) {
            let (o, h) = stack(&page_ctx, blocks, tw);
            extra.extend(shifted(
                &o,
                left,
                page_h - s.margin_footer as f32 * PT_PER_TWIP - h,
            ));
        }
        p.pages[n].ops.extend(extra);
    }
    p.pages
}

fn notes_height(p: &Pager, notes: &[i64]) -> f32 {
    if notes.is_empty() {
        return 0.0;
    }
    NOTE_SEP
        + notes
            .iter()
            .map(|n| p.notes.get(n).map_or(0.0, |x| x.1))
            .sum::<f32>()
}
