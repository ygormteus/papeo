//! Parágrafo em linhas (spec 50 R18): trechos com fonte, modelagem pelo
//! `harfrust`, oportunidades de quebra do UAX 14, níveis bidirecionais,
//! tabulações padrão, alinhamento e espaçamento entre linhas.

use super::font::{FontBook, Pick};
use super::{Glyph, Op, Rgb};
use crate::docx::{
    Align, BreakKind, Document, Inline, KeptKind, LineRule, LinkTarget, NoteKind, Paragraph,
    RevKind, RunFmt, VertAlign,
};
use unicode_bidi::{BidiInfo, Level};
use unicode_linebreak::{linebreaks, BreakOpportunity};

/// Valores dos campos de página na hora de desenhar.
#[derive(Clone, Copy, Default)]
pub(crate) struct Fields {
    pub(crate) page: Option<u32>,
    pub(crate) pages: Option<u32>,
}

/// O que o desenho de um parágrafo precisa do documento.
pub(crate) struct Ctx<'a> {
    pub(crate) book: &'a FontBook,
    pub(crate) doc: &'a Document,
    /// Tabulação padrão em pontos.
    pub(crate) tab: f32,
    pub(crate) fields: Fields,
    pub(crate) label: &'a dyn Fn(&KeptKind) -> String,
}

/// Uma linha pronta: altura e desenho relativos ao topo da linha e à
/// esquerda da coluna.
pub(crate) struct LineBox {
    pub(crate) h: f32,
    pub(crate) ops: Vec<Op>,
    /// Termina numa quebra de página (ou de coluna, tratada como página).
    pub(crate) page_break: bool,
    /// Chamadas de nota de rodapé na linha.
    pub(crate) notes: Vec<i64>,
}

pub(crate) struct ParaBox {
    pub(crate) lines: Vec<LineBox>,
    pub(crate) before: f32,
    pub(crate) after: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Deco {
    Single,
    Double,
}

/// Formatação de um trecho já com a fonte escolhida.
struct Style {
    pick: Pick,
    bold: bool,
    italic: bool,
    size: f32,
    color: Rgb,
    highlight: Option<Rgb>,
    underline: Option<Deco>,
    strike: Option<Deco>,
    /// Deslocamento da base (sobrescrito positivo).
    rise: f32,
    link: Option<String>,
}

impl Style {
    fn ascent(&self) -> f32 {
        self.pick.face.ascent * self.size + self.rise.max(0.0)
    }
    fn descent(&self) -> f32 {
        self.pick.face.descent * self.size - self.rise.min(0.0)
    }
}

enum Kind {
    Text { note: Option<i64> },
    Tab,
    Image { part: String, w: f32, h: f32 },
    Break(BreakKind),
}

/// Trecho do texto do parágrafo (`start..end` em `full`).
struct Span {
    start: usize,
    end: usize,
    kind: Kind,
    style: usize,
}

enum PieceKind {
    Glyphs { glyphs: Vec<Glyph>, pick: Pick },
    Tab,
    Image { part: String, h: f32 },
    Break(BreakKind),
}

/// Pedaço indivisível (a quebra de linha só acontece entre pedaços, salvo
/// palavra maior que a linha).
struct Piece {
    start: usize,
    end: usize,
    kind: PieceKind,
    style: usize,
    w: f32,
    /// Largura dos espaços no fim (não contam no fim da linha).
    trail: f32,
    /// Pode quebrar a linha depois deste pedaço.
    brk: bool,
    level: u8,
    note: Option<i64>,
}

pub(crate) const PT_PER_TWIP: f32 = 1.0 / 20.0;
pub(crate) const PT_PER_EMU: f32 = 1.0 / 12_700.0;

pub(crate) fn rgb(hex: Option<&str>) -> Option<Rgb> {
    let h = hex?;
    if h.len() != 6 || h.eq_ignore_ascii_case("auto") {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn highlight(name: &str) -> Option<Rgb> {
    let c = match name {
        "yellow" => 0xFFFF00,
        "green" => 0x00FF00,
        "cyan" => 0x00FFFF,
        "magenta" => 0xFF00FF,
        "blue" => 0x0000FF,
        "red" => 0xFF0000,
        "darkBlue" => 0x000080,
        "darkCyan" => 0x008080,
        "darkGreen" => 0x008000,
        "darkMagenta" => 0x800080,
        "darkRed" => 0x800000,
        "darkYellow" => 0x808000,
        "darkGray" => 0x808080,
        "lightGray" => 0xC0C0C0,
        "black" => 0x000000,
        "white" => 0xFFFFFF,
        _ => return rgb(Some(name)),
    };
    Some(Rgb((c >> 16) as u8, (c >> 8) as u8, c as u8))
}

fn deco(u: Option<&str>) -> Option<Deco> {
    match u? {
        "none" | "" => None,
        "double" => Some(Deco::Double),
        _ => Some(Deco::Single),
    }
}

/// Endereço de link que vira anotação no PDF: http, https e mailto, ou
/// `#nome` de um marcador do documento.
pub(crate) fn safe_url(doc: &Document, link: Option<u32>) -> Option<String> {
    match doc.links().get(link? as usize)? {
        LinkTarget::Url(u) => {
            let l = u.trim().to_ascii_lowercase();
            (l.starts_with("http://") || l.starts_with("https://") || l.starts_with("mailto:"))
                .then(|| u.trim().to_string())
        }
        // Marcador do documento: destino interno do PDF (`#nome`).
        LinkTarget::Anchor(name) => Some(format!("#{name}")),
    }
}

impl Ctx<'_> {
    fn style(&self, f: &RunFmt, link: Option<String>, scale: f32) -> Style {
        let base = f.size.map_or(10.0, |s| s as f32 / 2.0);
        let (size, rise) = match f.vert {
            VertAlign::Baseline => (base, 0.0),
            VertAlign::Super => (base * 0.65, base * 0.33),
            VertAlign::Sub => (base * 0.65, -base * 0.14),
        };
        let family = f.font.as_deref().unwrap_or("Calibri");
        Style {
            pick: self.book.pick(family, f.bold, f.italic),
            bold: f.bold,
            italic: f.italic,
            size: size * scale,
            color: rgb(f.color.as_deref()).unwrap_or_default(),
            highlight: f
                .highlight
                .as_deref()
                .filter(|h| *h != "none")
                .and_then(highlight),
            underline: deco(f.underline.as_deref()),
            strike: if f.double_strike {
                Some(Deco::Double)
            } else if f.strike {
                Some(Deco::Single)
            } else {
                None
            },
            rise,
            link,
        }
    }
}

/// Texto e trechos do parágrafo; devolve também onde termina o rótulo da
/// lista (sem quebra dentro dele).
fn collect(
    ctx: &Ctx,
    p: &Paragraph,
    styles: &mut Vec<Style>,
    max_w: f32,
) -> (String, Vec<Span>, usize) {
    let mut full = String::new();
    let mut spans = Vec::new();
    let mut push = |full: &mut String, text: &str, kind: Kind, style: usize| {
        let start = full.len();
        full.push_str(text);
        spans.push(Span {
            start,
            end: full.len(),
            kind,
            style,
        });
    };
    if let Some(l) = &p.list {
        styles.push(ctx.style(&l.fmt, None, 1.0));
        let s = styles.len() - 1;
        if !l.label.is_empty() {
            push(&mut full, &l.label, Kind::Text { note: None }, s);
            push(&mut full, "\t", Kind::Tab, s);
        }
    }
    let label_end = full.len();
    for it in &p.items {
        match it {
            Inline::Text {
                text,
                fmt,
                link,
                rev,
                ..
            } => {
                if fmt.hidden
                    || matches!(rev, Some(r) if r.kind == RevKind::Delete)
                    || text.is_empty()
                {
                    continue;
                }
                text_runs(
                    ctx,
                    &mut full,
                    &mut push,
                    styles,
                    fmt,
                    text,
                    safe_url(ctx.doc, *link),
                    None,
                );
            }
            Inline::Tab { fmt, .. } => {
                styles.push(ctx.style(fmt, None, 1.0));
                push(&mut full, "\t", Kind::Tab, styles.len() - 1);
            }
            Inline::Break { kind, .. } => {
                let s = styles.len().saturating_sub(1);
                if styles.is_empty() {
                    styles.push(ctx.style(&p.mark_fmt, None, 1.0));
                }
                push(&mut full, "\n", Kind::Break(*kind), s);
            }
            Inline::Image { image, link, .. } => {
                let (mut w, mut h) = (
                    image.width_emu as f32 * PT_PER_EMU,
                    image.height_emu as f32 * PT_PER_EMU,
                );
                if w > max_w && w > 0.0 {
                    h *= max_w / w;
                    w = max_w;
                }
                styles.push(ctx.style(&p.mark_fmt, safe_url(ctx.doc, *link), 1.0));
                push(
                    &mut full,
                    "\u{FFFC}",
                    Kind::Image {
                        part: image.part.clone(),
                        w: w.max(0.0),
                        h: h.max(0.0),
                    },
                    styles.len() - 1,
                );
            }
            Inline::NoteRef {
                kind,
                id,
                number,
                fmt,
                ..
            } => {
                let note = (*kind == NoteKind::Footnote).then_some(*id);
                text_runs(
                    ctx,
                    &mut full,
                    &mut push,
                    styles,
                    fmt,
                    &number.to_string(),
                    None,
                    note,
                );
            }
            // Guardado só para não sumir: nada a desenhar.
            Inline::Kept {
                kind: KeptKind::Hidden(_),
                ..
            } => {}
            Inline::Kept {
                kind, text, fmt, ..
            } => {
                let shown = match kind {
                    KeptKind::Field(instr) => {
                        let word = instr
                            .split_whitespace()
                            .next()
                            .unwrap_or("")
                            .to_ascii_uppercase();
                        match word.as_str() {
                            "PAGE" => ctx.fields.page.map(|n| n.to_string()),
                            "NUMPAGES" | "SECTIONPAGES" => ctx.fields.pages.map(|n| n.to_string()),
                            _ => None,
                        }
                        .unwrap_or_else(|| text.clone())
                    }
                    _ => text.clone(),
                };
                let shown = if shown.is_empty() {
                    format!("[{}]", (ctx.label)(kind))
                } else {
                    shown
                };
                text_runs(ctx, &mut full, &mut push, styles, fmt, &shown, None, None);
            }
            Inline::CommentRef { .. } | Inline::Mark { .. } => {}
        }
    }
    (full, spans, label_end)
}

/// Trecho de texto com maiúsculas e versaletes aplicados.
#[allow(clippy::too_many_arguments)]
fn text_runs(
    ctx: &Ctx,
    full: &mut String,
    push: &mut impl FnMut(&mut String, &str, Kind, usize),
    styles: &mut Vec<Style>,
    fmt: &RunFmt,
    text: &str,
    link: Option<String>,
    note: Option<i64>,
) {
    // Controles viram espaço (nunca chegam ao PDF).
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if fmt.caps {
        styles.push(ctx.style(fmt, link, 1.0));
        push(
            full,
            &text.to_uppercase(),
            Kind::Text { note },
            styles.len() - 1,
        );
    } else if fmt.small_caps {
        // Minúsculas em maiúscula menor.
        let mut rest = text.as_str();
        while let Some(c) = rest.chars().next() {
            let lower = c.is_lowercase();
            let n = rest
                .find(|x: char| x.is_lowercase() != lower)
                .unwrap_or(rest.len());
            let (part, tail) = rest.split_at(n);
            styles.push(ctx.style(fmt, link.clone(), if lower { 0.8 } else { 1.0 }));
            push(
                full,
                &part.to_uppercase(),
                Kind::Text { note },
                styles.len() - 1,
            );
            rest = tail;
        }
    } else {
        styles.push(ctx.style(fmt, link, 1.0));
        push(full, &text, Kind::Text { note }, styles.len() - 1);
    }
}

/// Modela `full[start..end]` com a fonte (ordem lógica dos glifos).
fn shape(full: &str, start: usize, end: usize, pick: &Pick, size: f32, rtl: bool) -> Vec<Glyph> {
    let face = &pick.face;
    let mut buf = harfrust::Buffer::new();
    buf.push_str(&full[start..end]);
    buf.set_direction(if rtl {
        harfrust::Direction::RightToLeft
    } else {
        harfrust::Direction::LeftToRight
    });
    buf.guess_segment_properties();
    let shaper = harfrust::ShaperFont::new(&face.hr);
    let k = size / face.upem;
    let mut glyphs: Vec<(u32, Glyph)> =
        match harfrust::shape(&shaper, &mut buf, harfrust::ShapeOptions::new()) {
            Ok(()) => buf
                .glyph_infos()
                .iter()
                .zip(buf.glyph_positions())
                .map(|(i, p)| {
                    (
                        i.cluster,
                        Glyph {
                            id: u16::try_from(i.glyph_id).unwrap_or(0),
                            adv: p.x_advance as f32 * k,
                            dx: p.x_offset as f32 * k,
                            dy: p.y_offset as f32 * k,
                            text: String::new(),
                            space: false,
                        },
                    )
                })
                .collect(),
            // Fonte que o modelador recusa: um glifo vazio por caractere.
            Err(_) => full[start..end]
                .char_indices()
                .map(|(i, _)| {
                    (
                        i as u32,
                        Glyph {
                            id: 0,
                            adv: size * 0.5,
                            dx: 0.0,
                            dy: 0.0,
                            text: String::new(),
                            space: false,
                        },
                    )
                })
                .collect(),
        };
    if rtl {
        glyphs.reverse();
    }
    // Texto de cada aglomerado no primeiro glifo (para o `/ToUnicode`).
    let len = end - start;
    let sorted = glyphs.windows(2).all(|w| w[0].0 <= w[1].0);
    let mut i = 0;
    while i < glyphs.len() {
        let c = glyphs[i].0 as usize;
        let mut j = i + 1;
        while j < glyphs.len() && glyphs[j].0 as usize == c {
            j += 1;
        }
        let next = if sorted {
            // Aglomerados em ordem: o próximo é o do glifo seguinte.
            glyphs.get(j).map_or(len, |g| g.0 as usize)
        } else {
            glyphs[j..]
                .iter()
                .map(|g| g.0 as usize)
                .filter(|&x| x > c)
                .min()
                .unwrap_or(len)
        };
        let text = full
            .get(start + c.min(len)..start + next.min(len))
            .unwrap_or("");
        glyphs[i].1.space = text == " ";
        glyphs[i].1.text = text.to_string();
        i = j;
    }
    glyphs.into_iter().map(|(_, g)| g).collect()
}

/// Glifos com a posição de cada um no texto (para cortar por quebra).
fn shape_at(
    full: &str,
    start: usize,
    end: usize,
    pick: &Pick,
    size: f32,
    rtl: bool,
) -> Vec<(usize, Glyph)> {
    let glyphs = shape(full, start, end, pick, size, rtl);
    // Recalcula as posições a partir dos textos (cada aglomerado tem o seu).
    let mut at = start;
    glyphs
        .into_iter()
        .map(|g| {
            let here = at;
            at += g.text.len();
            (here, g)
        })
        .collect()
}

/// Desenha o parágrafo na largura `col_w` (pontos).
pub(crate) fn layout_para(ctx: &Ctx, p: &Paragraph, col_w: f32) -> ParaBox {
    // Coluna mínima: margens maiores que a página dariam largura nula ou
    // negativa (e NaN).
    let col_w = col_w.max(1.0);
    let f = &p.fmt;
    let ind_l = f.ind_left as f32 * PT_PER_TWIP;
    let ind_r = f.ind_right as f32 * PT_PER_TWIP;
    let ind_1 = f.ind_first as f32 * PT_PER_TWIP;
    let max_w = (col_w - ind_l.max(0.0) - ind_r.max(0.0)).max(10.0);
    let mut styles = Vec::new();
    let mark = ctx.style(&p.mark_fmt, None, 1.0);
    let (full, spans, label_end) = collect(ctx, p, &mut styles, max_w);

    // Quebras permitidas (posição de início do que vem depois).
    let mut breaks: Vec<usize> = linebreaks(&full)
        .filter(|&(i, o)| i > label_end && (o == BreakOpportunity::Allowed || i == full.len()))
        .map(|(i, _)| i)
        .collect();
    breaks.dedup();

    // Níveis bidirecionais, só quando há texto da direita para a esquerda.
    let base = if f.bidi { Level::rtl() } else { Level::ltr() };
    let levels: Option<Vec<Level>> = (f.bidi
        || full.chars().any(|c| {
            matches!(
                unicode_bidi::bidi_class(c),
                unicode_bidi::BidiClass::R | unicode_bidi::BidiClass::AL
            )
        }))
    .then(|| BidiInfo::new(&full, Some(base)).levels);
    let level_at = |i: usize| {
        levels
            .as_ref()
            .map_or(0, |l| l.get(i).map_or(0, |x| x.number()))
    };

    let mut pieces: Vec<Piece> = Vec::new();
    for s in &spans {
        let st = &styles[s.style];
        match &s.kind {
            Kind::Tab | Kind::Break(_) | Kind::Image { .. } => {
                let (kind, w) = match &s.kind {
                    Kind::Tab => (PieceKind::Tab, 0.0),
                    Kind::Break(b) => (PieceKind::Break(*b), 0.0),
                    Kind::Image { part, w, h } => (
                        PieceKind::Image {
                            part: part.clone(),
                            h: *h,
                        },
                        *w,
                    ),
                    Kind::Text { .. } => continue,
                };
                pieces.push(Piece {
                    start: s.start,
                    end: s.end,
                    kind,
                    style: s.style,
                    w,
                    trail: 0.0,
                    brk: breaks.binary_search(&s.end).is_ok(),
                    level: level_at(s.start),
                    note: None,
                });
            }
            Kind::Text { note } => {
                // Corridas de mesmo nível e mesma fonte.
                let mut runs: Vec<(usize, usize, Pick, u8)> = Vec::new();
                for (i, c) in full[s.start..s.end].char_indices() {
                    let at = s.start + i;
                    let pick = if c.is_whitespace() || st.pick.face.has(c) {
                        st.pick.clone()
                    } else {
                        ctx.book
                            .for_char(c, st.bold, st.italic)
                            .unwrap_or_else(|| st.pick.clone())
                    };
                    let lv = level_at(at);
                    let end = at + c.len_utf8();
                    match runs.last_mut() {
                        Some(r) if r.2.face.key == pick.face.key && r.3 == lv => r.1 = end,
                        // Acento combinante fica com a letra.
                        Some(r) if is_mark(c) => r.1 = end,
                        _ => runs.push((at, end, pick, lv)),
                    }
                }
                for (a, b, pick, lv) in runs {
                    let glyphs = shape_at(&full, a, b, &pick, st.size, lv % 2 == 1);
                    // Corta nos pontos de quebra dentro da corrida.
                    let mut cur: Vec<Glyph> = Vec::new();
                    let mut cur_start = a;
                    // Pontos de quebra dentro da corrida (`breaks` está em ordem).
                    let from = breaks.partition_point(|&x| x <= a);
                    let to = breaks.partition_point(|&x| x < b);
                    let cuts = &breaks[from..to.max(from)];
                    let mut ci = 0;
                    let flush =
                        |cur: &mut Vec<Glyph>, from: usize, to: usize, pieces: &mut Vec<Piece>| {
                            if cur.is_empty() {
                                return;
                            }
                            let glyphs = std::mem::take(cur);
                            let w = glyphs.iter().map(|g| g.adv).sum();
                            let trail = glyphs
                                .iter()
                                .rev()
                                .take_while(|g| {
                                    g.space
                                        || g.text.chars().all(char::is_whitespace)
                                            && !g.text.is_empty()
                                })
                                .map(|g| g.adv)
                                .sum();
                            pieces.push(Piece {
                                start: from,
                                end: to,
                                kind: PieceKind::Glyphs {
                                    glyphs,
                                    pick: pick.clone(),
                                },
                                style: s.style,
                                w,
                                trail,
                                brk: breaks.binary_search(&to).is_ok(),
                                level: lv,
                                note: *note,
                            });
                        };
                    for (pos, g) in glyphs {
                        while ci < cuts.len() && pos >= cuts[ci] {
                            flush(&mut cur, cur_start, cuts[ci], &mut pieces);
                            cur_start = cuts[ci];
                            ci += 1;
                        }
                        cur.push(g);
                    }
                    flush(&mut cur, cur_start, b, &mut pieces);
                }
            }
        }
    }

    // Linhas.
    let first_x = ind_l + ind_1;
    let right = col_w - ind_r;
    let mut lines: Vec<(Vec<usize>, Vec<f32>, bool)> = Vec::new(); // pedaços, x, terminou por quebra
    let mut i = 0;
    while i < pieces.len() || lines.is_empty() {
        let start_x = if lines.is_empty() { first_x } else { ind_l };
        let mut line: Vec<usize> = Vec::new();
        let mut xs: Vec<f32> = Vec::new();
        let mut x = start_x;
        let mut last_break: Option<usize> = None;
        let mut hard = false;
        while i < pieces.len() {
            let p = &pieces[i];
            match p.kind {
                PieceKind::Break(_) => {
                    line.push(i);
                    xs.push(x);
                    i += 1;
                    hard = true;
                    break;
                }
                PieceKind::Tab => {
                    let stop = next_tab(x, ind_l, ind_1, ctx.tab);
                    let w = if stop <= right { stop - x } else { 0.0 };
                    pieces[i].w = w;
                    line.push(i);
                    xs.push(x);
                    x += w;
                    if pieces[i].brk {
                        last_break = Some(line.len());
                    }
                    i += 1;
                    if stop > right {
                        break;
                    }
                    continue;
                }
                _ => {}
            }
            if x + p.w - p.trail > right + 0.01 {
                if let Some(k) = last_break.filter(|&k| k > 0 && k < line.len() + 1) {
                    if k < line.len() {
                        i = line[k];
                        line.truncate(k);
                        xs.truncate(k);
                    }
                    break;
                }
                // Sem ponto de quebra na linha: corta a palavra.
                let tails = split_piece(
                    &mut pieces[i],
                    (right - x).max(0.0),
                    line.is_empty(),
                    (right - ind_l).max(0.0),
                );
                if !tails.is_empty() {
                    line.push(i);
                    xs.push(x);
                    pieces.splice(i + 1..i + 1, tails);
                    i += 1;
                    break;
                }
                if line.is_empty() {
                    line.push(i);
                    xs.push(x);
                    i += 1;
                }
                break;
            }
            line.push(i);
            xs.push(x);
            x += p.w;
            if p.brk {
                last_break = Some(line.len());
            }
            i += 1;
        }
        lines.push((line, xs, hard));
        if i >= pieces.len() {
            // Quebra no fim: a marca do parágrafo fica numa linha vazia.
            if hard {
                lines.push((Vec::new(), Vec::new(), false));
            }
            break;
        }
    }

    let n = lines.len();
    let mut out = Vec::with_capacity(n);
    for (li, (line, mut xs, hard)) in lines.into_iter().enumerate() {
        let first = li == 0;
        let start_x = if first { first_x } else { ind_l };
        // Medida da linha (sem os espaços do fim).
        let content: Vec<usize> = line
            .iter()
            .copied()
            .filter(|&k| !matches!(pieces[k].kind, PieceKind::Break(_)))
            .collect();
        let end_x = content.last().map_or(start_x, |&k| {
            let pos = line.iter().position(|&x| x == k).unwrap_or(0);
            xs[pos] + pieces[k].w - pieces[k].trail
        });
        let avail = right - start_x;
        let used = end_x - start_x;
        let mut shift = 0.0;
        let align = match (f.align, f.bidi) {
            (Align::Left, true) => Align::Right,
            (Align::Right, true) => Align::Left,
            (a, _) => a,
        };
        let last_line = li + 1 == n || hard;
        match align {
            Align::Center => shift = (avail - used) / 2.0,
            Align::Right => shift = avail - used,
            Align::Justify if !last_line => {
                // Só depois da última tabulação.
                let after_tab = content
                    .iter()
                    .rposition(|&k| matches!(pieces[k].kind, PieceKind::Tab))
                    .map_or(0, |t| t + 1);
                let spaces: usize = content[after_tab..]
                    .iter()
                    .enumerate()
                    .map(|(j, &k)| match &pieces[k].kind {
                        PieceKind::Glyphs { glyphs, .. } => {
                            let last = after_tab + j + 1 == content.len();
                            glyphs
                                .iter()
                                .rev()
                                .skip_while(|g| last && g.space)
                                .filter(|g| g.space)
                                .count()
                        }
                        _ => 0,
                    })
                    .sum();
                if spaces > 0 && used < avail {
                    let extra = (avail - used) / spaces as f32;
                    // Aplica nos glifos de espaço e reposiciona.
                    let mut add = 0.0;
                    for (pos, &k) in line.iter().enumerate() {
                        xs[pos] += add;
                        let in_range = content[after_tab..].contains(&k);
                        let last = Some(&k) == content.last();
                        let mut grown = 0.0;
                        if let PieceKind::Glyphs { glyphs, .. } = &mut pieces[k].kind {
                            if in_range {
                                let keep =
                                    glyphs.iter().rev().take_while(|g| last && g.space).count();
                                let upto = glyphs.len() - keep;
                                for g in &mut glyphs[..upto] {
                                    if g.space {
                                        g.adv += extra;
                                        grown += extra;
                                    }
                                }
                            }
                        }
                        pieces[k].w += grown;
                        add += grown;
                    }
                }
            }
            _ => {}
        }
        // Ordem visual quando há níveis da direita para a esquerda.
        let order: Vec<usize> = if levels.is_some() {
            let lv: Vec<Level> = line
                .iter()
                .map(|&k| Level::new(pieces[k].level).unwrap_or_else(|_| Level::ltr()))
                .collect();
            let vis = BidiInfo::reorder_visual(&lv);
            // Recalcula as posições na ordem visual, da esquerda.
            let mut x = if f.bidi { 0.0 } else { start_x };
            let mut nx = vec![0.0; xs.len()];
            for &v in &vis {
                nx[v] = x;
                x += pieces[line[v]].w;
            }
            xs = nx;
            vis
        } else {
            (0..line.len()).collect()
        };

        // Altura: maiores ascendente e descendente (a marca na linha vazia).
        let (mut asc, mut desc) = (0.0f32, 0.0f32);
        for &k in &line {
            let st = &styles[pieces[k].style];
            match &pieces[k].kind {
                PieceKind::Image { h, .. } => asc = asc.max(*h),
                PieceKind::Break(_) if line.len() > 1 => {}
                _ => {
                    asc = asc.max(st.ascent());
                    desc = desc.max(st.descent());
                }
            }
        }
        if asc + desc <= 0.0 {
            asc = mark.ascent();
            desc = mark.descent();
        }
        let natural = asc + desc;
        let h = match f.line {
            Some((v, LineRule::Auto)) => natural * v as f32 / 240.0,
            Some((v, LineRule::Exact)) => v as f32 * PT_PER_TWIP,
            Some((v, LineRule::AtLeast)) => natural.max(v as f32 * PT_PER_TWIP),
            None => natural,
        }
        .max(1.0);
        let base_y = h - desc;

        let mut ops = Vec::new();
        // Parágrafo da direita para a esquerda: o início (recuo esquerdo do
        // modelo e a primeira linha) fica à direita; a linha já está na ordem
        // visual, da esquerda, e vai para o lado do alinhamento.
        if f.bidi {
            let lo = ind_r;
            let hi = col_w - start_x;
            shift = match f.align {
                Align::Left => hi - used,
                Align::Right => lo,
                Align::Center => lo + (hi - lo - used) / 2.0,
                Align::Justify if last_line => hi - used,
                Align::Justify => lo,
            };
        }
        let mut notes = Vec::new();
        for &v in &order {
            let k = line[v];
            let p = &pieces[k];
            let st = &styles[p.style];
            let x = xs[v] + shift;
            if let Some(n) = p.note {
                if !notes.contains(&n) {
                    notes.push(n);
                }
            }
            let visible_w = if Some(&k) == content.last() {
                p.w - p.trail
            } else {
                p.w
            };
            match &p.kind {
                PieceKind::Glyphs { glyphs, pick } => {
                    if let Some(c) = st.highlight {
                        ops.push(Op::Rect {
                            x,
                            y: base_y - st.pick.face.ascent * st.size,
                            w: p.w,
                            h: (st.pick.face.ascent + st.pick.face.descent) * st.size,
                            color: c,
                        });
                    }
                    let mut g = glyphs.clone();
                    if p.level % 2 == 1 {
                        g.reverse();
                    }
                    ops.push(Op::Text {
                        x,
                        y: base_y - st.rise,
                        pick: pick.clone(),
                        size: st.size,
                        color: st.color,
                        glyphs: g,
                    });
                    decorate(&mut ops, st, x, base_y, visible_w.max(0.0));
                }
                PieceKind::Image { part, h } => {
                    ops.push(Op::Image {
                        x,
                        y: base_y - h,
                        w: p.w,
                        h: *h,
                        part: part.clone(),
                    });
                }
                PieceKind::Tab => decorate(&mut ops, st, x, base_y, p.w),
                PieceKind::Break(_) => {}
            }
            if let Some(url) = &st.link {
                if p.w > 0.0 {
                    let (top, bottom) = match &p.kind {
                        PieceKind::Image { h, .. } => (base_y - h, base_y),
                        _ => (base_y - st.ascent(), base_y + st.descent()),
                    };
                    ops.push(Op::Link {
                        x,
                        y: top,
                        w: p.w,
                        h: bottom - top,
                        url: url.clone(),
                    });
                }
            }
        }
        let page_break = line.iter().any(|&k| {
            matches!(
                pieces[k].kind,
                PieceKind::Break(BreakKind::Page | BreakKind::Column)
            )
        });
        out.push(LineBox {
            h,
            ops: merge_links(ops),
            page_break,
            notes,
        });
    }
    // Marcadores do parágrafo: destino no topo da primeira linha.
    if let Some(first) = out.first_mut() {
        for it in &p.items {
            if let Inline::Mark {
                name: Some(name), ..
            } = it
            {
                first.ops.push(Op::Dest {
                    x: ind_l.max(0.0),
                    y: 0.0,
                    name: name.clone(),
                });
            }
        }
    }
    ParaBox {
        lines: out,
        before: f.space_before as f32 * PT_PER_TWIP,
        after: f.space_after as f32 * PT_PER_TWIP,
    }
}

/// Acentos combinantes mais comuns (ficam na fonte da letra anterior).
fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

/// Próxima parada de tabulação depois de `x`: o recuo do deslocamento (lista
/// ou primeira linha negativa) e as padrão, medidas da margem.
fn next_tab(x: f32, ind_l: f32, ind_1: f32, tab: f32) -> f32 {
    if ind_1 < 0.0 && x < ind_l - 0.01 {
        return ind_l;
    }
    let tab = tab.max(1.0);
    ((x / tab).floor() + 1.0) * tab
}

/// Corta um pedaço de glifos para caber em `room` (ao menos um aglomerado
/// se `force`) e devolve o resto já repartido em pedaços que cabem numa
/// linha nova de largura `fresh` (um só passo, linear no tamanho da palavra).
/// Vazio se não houve corte.
fn split_piece(p: &mut Piece, room: f32, force: bool, fresh: f32) -> Vec<Piece> {
    let PieceKind::Glyphs { glyphs, pick } = &mut p.kind else {
        return Vec::new();
    };
    let total: f32 = glyphs.iter().map(|g| g.adv).sum();
    // Pontos de corte (índice do glifo, byte no texto): o último começo de
    // aglomerado (glifo com texto) com tudo antes cabendo na linha.
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    let (mut from, mut from_at) = (0, p.start);
    let (mut room, mut force) = (room, force);
    let mut rest_w = total;
    loop {
        let (mut w, mut bytes) = (0.0, 0);
        let (mut cut, mut cut_at) = (from, from_at);
        let mut first_start = None;
        for (j, g) in glyphs.iter().enumerate().skip(from) {
            if j > from && !g.text.is_empty() {
                first_start.get_or_insert((j, from_at + bytes));
                if w > room {
                    break;
                }
                (cut, cut_at) = (j, from_at + bytes);
            }
            w += g.adv;
            bytes += g.text.len();
        }
        if cut == from {
            if !force {
                break;
            }
            let Some(fs) = first_start else { break };
            (cut, cut_at) = fs;
        }
        let chunk_w: f32 = glyphs[from..cut].iter().map(|g| g.adv).sum();
        cuts.push((cut, cut_at));
        rest_w -= chunk_w;
        (from, from_at) = (cut, cut_at);
        // O resto ainda não cabe numa linha nova: corta de novo.
        let trail = p.trail.min(rest_w);
        if rest_w - trail <= fresh + 0.01 {
            break;
        }
        (room, force) = (fresh, true);
    }
    if cuts.is_empty() {
        return Vec::new();
    }
    let all = std::mem::take(glyphs);
    let pick = pick.clone();
    let mut it = all.into_iter();
    let mut out = Vec::with_capacity(cuts.len());
    let (mut prev_idx, mut prev_at) = (0, p.start);
    let (end, trail, brk) = (p.end, p.trail, p.brk);
    let mut head_done = false;
    let mut head_w = 0.0;
    let bounds = cuts
        .iter()
        .copied()
        .chain(std::iter::once((usize::MAX, end)));
    for (idx, at) in bounds {
        let chunk: Vec<Glyph> = if idx == usize::MAX {
            it.by_ref().collect()
        } else {
            it.by_ref().take(idx - prev_idx).collect()
        };
        let w: f32 = chunk.iter().map(|g| g.adv).sum();
        if !head_done {
            // O primeiro pedaço continua em `p`.
            head_done = true;
            head_w = w;
            *glyphs = chunk;
        } else {
            let last = idx == usize::MAX;
            out.push(Piece {
                start: prev_at,
                end: at,
                kind: PieceKind::Glyphs {
                    glyphs: chunk,
                    pick: pick.clone(),
                },
                style: p.style,
                w,
                trail: if last { trail.min(w) } else { 0.0 },
                brk: if last { brk } else { true },
                level: p.level,
                note: p.note,
            });
        }
        (prev_idx, prev_at) = (idx, at);
    }
    p.w = head_w;
    p.end = cuts[0].1;
    p.trail = 0.0;
    p.brk = true;
    out
}

/// Sublinhado e tachado do trecho.
fn decorate(ops: &mut Vec<Op>, st: &Style, x: f32, base: f32, w: f32) {
    if w <= 0.0 {
        return;
    }
    let face = &st.pick.face;
    for (d, (pos, thick)) in [(st.underline, face.underline), (st.strike, face.strike)] {
        let Some(d) = d else { continue };
        let t = (thick * st.size).max(0.4);
        let y = base - st.rise - pos * st.size;
        let lines: &[f32] = if d == Deco::Double { &[-t, t] } else { &[0.0] };
        for dy in lines {
            ops.push(Op::Line {
                x1: x,
                y1: y + dy,
                x2: x + w,
                y2: y + dy,
                w: t,
                color: st.color,
            });
        }
    }
}

/// Junta retângulos de link vizinhos do mesmo endereço.
fn merge_links(ops: Vec<Op>) -> Vec<Op> {
    let mut out: Vec<Op> = Vec::with_capacity(ops.len());
    for op in ops {
        if let Op::Link { x, y, w, h, url } = &op {
            if let Some(Op::Link {
                x: px,
                y: py,
                w: pw,
                h: ph,
                url: pu,
            }) = out.iter_mut().rev().find(|o| matches!(o, Op::Link { .. }))
            {
                if pu == url && (*px + *pw - x).abs() < 0.5 {
                    let top = py.min(*y);
                    let bottom = (*py + *ph).max(y + h);
                    *pw += w;
                    *py = top;
                    *ph = bottom - top;
                    continue;
                }
            }
        }
        out.push(op);
    }
    out
}
