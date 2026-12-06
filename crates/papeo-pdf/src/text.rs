//! Montagem do texto de uma página a partir dos glifos (spec 36, extração
//! de texto e ordem lógica). Função pura: não depende de PDF, então os testes
//! usam glifos sintéticos.

use std::ops::Range;
use unicode_bidi::{bidi_class, BidiClass, Level, ParagraphBidiInfo};

/// Um glifo desenhado na página, em pontos com origem no topo.
#[derive(Debug, Clone, PartialEq)]
pub struct Glyph {
    /// Primeiro (em geral o único) caractere Unicode do glifo; `'\0'` se o
    /// glifo não tem texto.
    pub ch: char,
    /// Caracteres seguintes, só nas ligaduras ("fi" num glifo).
    pub more: Option<Box<str>>,
    /// `[x0, y0, x1, y1]`: largura pelo avanço real da fonte, altura de
    /// -0,2 a 0,8 do corpo em torno da linha de base.
    pub rect: [f32; 4],
    /// Corpo da fonte em pontos.
    pub font_size: f32,
    /// A linha de base corre na horizontal, da esquerda para a direita. Texto
    /// girado (marca-d'água diagonal, texto vertical) fica em linhas próprias.
    pub upright: bool,
}

impl Glyph {
    /// Glifo na horizontal com o texto dado (vazio vira `'\0'`).
    pub fn new(text: &str, rect: [f32; 4], font_size: f32) -> Glyph {
        let mut chars = text.chars();
        let ch = chars.next().unwrap_or('\0');
        let rest = chars.as_str();
        Glyph {
            ch,
            more: (!rest.is_empty()).then(|| rest.into()),
            rect,
            font_size,
            upright: true,
        }
    }

    fn is_blank(&self) -> bool {
        self.ch.is_whitespace() && self.more.is_none()
    }
}

/// Palavra da página: texto em ordem lógica e retângulo visual.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    /// `[x0, y0, x1, y1]` em pontos, origem no topo.
    pub rect: [f32; 4],
}

/// Linha de texto: faixa de `PageText::words`, em ordem lógica de leitura.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub words: Range<usize>,
    /// Direção do parágrafo da linha: numa linha RTL a primeira palavra é a
    /// do lado direito.
    pub rtl: bool,
}

/// Texto de uma página: linhas de cima para baixo, palavras em ordem lógica,
/// retângulos visuais.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageText {
    pub words: Vec<Word>,
    pub lines: Vec<Line>,
}

impl PageText {
    /// Palavras de uma linha.
    pub fn line_words(&self, line: &Line) -> &[Word] {
        &self.words[line.words.clone()]
    }

    /// Texto simples: palavras separadas por espaço, linhas por `\n`.
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for (n, line) in self.lines.iter().enumerate() {
            if n > 0 {
                out.push('\n');
            }
            for (k, w) in self.line_words(line).iter().enumerate() {
                if k > 0 {
                    out.push(' ');
                }
                out.push_str(&w.text);
            }
        }
        out
    }
}

/// Dois glifos da mesma linha ficam a menos de 0,4 do corpo em y.
const LINE_TOLERANCE: f32 = 0.4;
/// Vão acima de 0,15 do corpo entre glifos vira espaço (medido no spike).
const SPACE_GAP: f32 = 0.15;
/// Glifo repetido (negrito falso) a menos de 0,05 do corpo é descartado.
const DUPLICATE_GAP: f32 = 0.05;
/// A linha de base fica a 0,2 do corpo acima da base da caixa do glifo.
const DESCENT: f32 = 0.2;
/// Glifos só dividem a linha se um corpo for no máximo o dobro do outro
/// (marca-d'água grande e título não se fundem com o parágrafo).
const SIZE_RATIO: f32 = 2.0;
/// Linhas recentes consultadas ao encaixar um glifo.
const RECENT_LINES: usize = 8;

#[derive(Clone, Copy)]
struct Item {
    ch: char,
    /// `None` nos espaços (os do PDF e os inferidos).
    rect: Option<[f32; 4]>,
}

struct Placed {
    g: Glyph,
    size: f32,
    baseline: f32,
}

fn union(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// Monta o texto da página: descarta glifos fora da caixa
/// (`page_w` × `page_h` pontos), agrupa por linha de base, ordena por x,
/// infere espaços, aplica o algoritmo bidi por linha e quebra em palavras.
pub fn build_page_text(glyphs: Vec<Glyph>, page_w: f32, page_h: f32) -> PageText {
    let mut placed: Vec<Placed> = glyphs
        .into_iter()
        .filter_map(|g| {
            let r = g.rect;
            let finite = r.iter().all(|v| v.is_finite()) && g.font_size.is_finite();
            let inside = finite && r[2] > 0.0 && r[0] < page_w && r[3] > 0.0 && r[1] < page_h;
            if !inside {
                return None;
            }
            let size = g.font_size.abs().max(1.0);
            Some(Placed {
                baseline: r[3] - DESCENT * size,
                g: Glyph {
                    rect: [
                        r[0].min(r[2]),
                        r[1].min(r[3]),
                        r[0].max(r[2]),
                        r[1].max(r[3]),
                    ],
                    ..g
                },
                size,
            })
        })
        .collect();
    placed.sort_by(|a, b| a.baseline.total_cmp(&b.baseline));

    // Linhas: o primeiro glifo de cada linha dá a linha de base e o corpo de
    // referência. Só glifos na horizontal e de corpo parecido se juntam; os
    // girados ficam sozinhos.
    let same_line = |l: &Placed, g: &Placed| {
        l.g.upright
            && (g.baseline - l.baseline).abs() < LINE_TOLERANCE * l.size
            && g.size <= SIZE_RATIO * l.size
            && l.size <= SIZE_RATIO * g.size
    };
    let mut lines: Vec<Vec<Placed>> = Vec::new();
    for g in placed {
        let found = if g.g.upright {
            // Só as últimas `RECENT_LINES`: a última linha compatível, se
            // estiver nessa janela (o mesmo que varrer tudo e filtrar depois,
            // sem custo quadrático).
            let from = lines.len().saturating_sub(RECENT_LINES);
            lines[from..]
                .iter()
                .rposition(|l| same_line(&l[0], &g))
                .map(|k| from + k)
        } else {
            None
        };
        match found {
            Some(k) => lines[k].push(g),
            None => lines.push(vec![g]),
        }
    }

    let mut out = PageText::default();
    for mut line in lines {
        line.sort_by(|a, b| a.g.rect[0].total_cmp(&b.g.rect[0]));
        let (items, rtl) = logical_order(line_items(&line));
        let start = out.words.len();
        let mut cur = String::new();
        let mut bb: Option<[f32; 4]> = None;
        let end = Item {
            ch: ' ',
            rect: None,
        };
        for it in items.iter().chain(std::iter::once(&end)) {
            match it.rect {
                Some(r) => {
                    cur.push(it.ch);
                    bb = Some(bb.map_or(r, |b| union(b, r)));
                }
                None => {
                    if let Some(rect) = bb.take() {
                        out.words.push(Word {
                            text: std::mem::take(&mut cur),
                            rect,
                        });
                    }
                }
            }
        }
        if out.words.len() > start {
            out.lines.push(Line {
                words: start..out.words.len(),
                rtl,
            });
        }
    }
    out
}

/// Caracteres da linha em ordem visual, com os espaços inferidos pelos vãos.
fn line_items(line: &[Placed]) -> Vec<Item> {
    let space = Item {
        ch: ' ',
        rect: None,
    };
    let mut items = Vec::new();
    // Fim mais à direita visto até aqui: marcas combinantes de largura zero
    // não podem fingir um vão.
    let mut end = f32::NEG_INFINITY;
    let mut prev: Option<&Placed> = None;
    for g in line {
        if let Some(p) = prev {
            let same = p.g.ch == g.g.ch
                && p.g.more == g.g.more
                && (g.g.rect[0] - p.g.rect[0]).abs() < DUPLICATE_GAP * g.size
                && (g.g.rect[3] - p.g.rect[3]).abs() < DUPLICATE_GAP * g.size;
            if same {
                continue;
            }
            if g.g.rect[0] - end > SPACE_GAP * g.size && !p.g.is_blank() && !g.g.is_blank() {
                items.push(space);
            }
        }
        let chars = std::iter::once(g.g.ch).chain(g.g.more.iter().flat_map(|m| m.chars()));
        for c in chars {
            if c.is_whitespace() {
                items.push(space);
            } else if !c.is_control() {
                items.push(Item {
                    ch: c,
                    rect: Some(g.g.rect),
                });
            }
        }
        end = end.max(g.g.rect[2]);
        prev = Some(g);
    }
    items
}

/// Converte a ordem visual (esquerda para direita) na ordem lógica. O PDF
/// desenha os glifos onde eles aparecem, então a linha é tratada como o
/// resultado do algoritmo bidi e o reordenamento (L2) o desfaz, o que vale
/// para os níveis 0 a 2 que o texto real usa. A direção do parágrafo não vem
/// no PDF: é RTL quando há mais letras R/AL que L. Não espelha parênteses.
fn logical_order(items: Vec<Item>) -> (Vec<Item>, bool) {
    let (mut ltr, mut rtl) = (0usize, 0usize);
    for it in &items {
        match bidi_class(it.ch) {
            BidiClass::L => ltr += 1,
            BidiClass::R | BidiClass::AL => rtl += 1,
            _ => {}
        }
    }
    if rtl == 0 {
        return (items, false);
    }
    let para_rtl = rtl > ltr;
    let text: String = items.iter().map(|i| i.ch).collect();
    let level = if para_rtl { Level::rtl() } else { Level::ltr() };
    let info = ParagraphBidiInfo::new(&text, Some(level));
    let levels = info.reordered_levels_per_char(0..text.len());
    let order = ParagraphBidiInfo::reorder_visual(&levels);
    let reordered = order
        .into_iter()
        .filter_map(|i| items.get(i).copied())
        .collect();
    (reordered, para_rtl)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 10.0;

    /// Glifo de largura `w` com a linha de base em `base`.
    fn glyph(ch: &str, x: f32, base: f32, w: f32) -> Glyph {
        Glyph::new(ch, [x, base - 0.8 * FS, x + w, base + 0.2 * FS], FS)
    }

    /// Coloca `visual` da esquerda para a direita, cada glifo com 5 pt.
    fn visual_line(visual: &str, base: f32) -> Vec<Glyph> {
        visual
            .chars()
            .enumerate()
            .map(|(i, c)| glyph(&c.to_string(), 10.0 + 5.0 * i as f32, base, 5.0))
            .collect()
    }

    fn words(t: &PageText) -> Vec<&str> {
        t.words.iter().map(|w| w.text.as_str()).collect()
    }

    #[test]
    fn lines_top_to_bottom_and_words_by_x() {
        // Fora de ordem de propósito.
        let mut g = visual_line("bb aa", 50.0);
        g.extend(visual_line("cc", 20.0));
        g.reverse();
        let t = build_page_text(g, 200.0, 100.0);
        assert_eq!(t.lines.len(), 2);
        assert_eq!(t.plain_text(), "cc\nbb aa");
        assert!(t.lines.iter().all(|l| !l.rtl));
    }

    #[test]
    fn gap_becomes_space_but_tight_text_does_not() {
        let mut g = vec![glyph("H", 10.0, 30.0, 6.0), glyph("i", 16.0, 30.0, 3.0)];
        // Vão de 3 pt (> 0,15 do corpo) antes do "x"; "xy" colado.
        g.push(glyph("x", 22.0, 30.0, 5.0));
        g.push(glyph("y", 27.0, 30.0, 5.0));
        let t = build_page_text(g, 200.0, 100.0);
        assert_eq!(t.plain_text(), "Hi xy");
        assert_eq!(t.words.len(), 2);
        // O retângulo da palavra une os glifos.
        assert_eq!(t.words[0].rect, [10.0, 22.0, 19.0, 32.0]);
    }

    #[test]
    fn zero_width_mark_does_not_fake_a_gap() {
        let g = vec![
            glyph("e", 10.0, 30.0, 6.0),
            glyph("\u{301}", 12.0, 30.0, 0.0),
            glyph("t", 16.0, 30.0, 5.0),
        ];
        let t = build_page_text(g, 200.0, 100.0);
        assert_eq!(t.plain_text(), "e\u{301}t");
    }

    #[test]
    fn drops_glyphs_outside_the_page_and_keeps_edges() {
        let mut g = visual_line("ok", 30.0);
        g.push(glyph("X", 500.0, 30.0, 5.0)); // à direita
        g.push(glyph("Y", 10.0, 300.0, 5.0)); // embaixo
        g.push(glyph("Z", -20.0, 30.0, 5.0)); // à esquerda
        g.push(glyph("W", 195.0, 30.0, 5.0)); // dentro, na borda
        let t = build_page_text(g, 200.0, 100.0);
        assert_eq!(t.plain_text(), "ok W");
    }

    #[test]
    fn invisible_or_odd_input_is_harmless() {
        let g = vec![
            glyph("a", f32::NAN, 30.0, 5.0),
            glyph("", 10.0, 30.0, 5.0),
            glyph("\u{0}", 20.0, 30.0, 5.0),
            glyph("b", 30.0, 30.0, 5.0),
        ];
        let t = build_page_text(g, 200.0, 100.0);
        assert_eq!(t.plain_text(), "b");
        assert_eq!(build_page_text(vec![], 10.0, 10.0), PageText::default());
    }

    #[test]
    fn duplicated_glyphs_from_fake_bold_collapse() {
        let g = vec![
            glyph("A", 10.0, 30.0, 6.0),
            glyph("A", 10.2, 30.0, 6.0),
            glyph("A", 16.0, 30.0, 6.0),
        ];
        assert_eq!(build_page_text(g, 200.0, 100.0).plain_text(), "AA");
    }

    #[test]
    fn ligature_glyph_keeps_all_its_characters() {
        let g = vec![glyph("ﬁ", 10.0, 30.0, 6.0), glyph("m", 16.0, 30.0, 6.0)];
        assert_eq!(build_page_text(g, 200.0, 100.0).plain_text(), "ﬁm");
        // Glifo único com dois caracteres (ToUnicode de ligadura).
        let g = vec![glyph("fi", 10.0, 30.0, 6.0), glyph("m", 16.0, 30.0, 6.0)];
        assert_eq!(build_page_text(g, 200.0, 100.0).plain_text(), "fim");
    }

    #[test]
    fn hebrew_line_is_read_right_to_left() {
        // Lógico "שלום עולם": o visual é a linha inteira invertida.
        let visual: String = "שלום עולם".chars().rev().collect();
        let t = build_page_text(visual_line(&visual, 30.0), 200.0, 100.0);
        assert_eq!(words(&t), ["שלום", "עולם"]);
        assert!(t.lines[0].rtl);
        // A primeira palavra lógica fica à direita (retângulos visuais).
        assert!(t.words[0].rect[0] > t.words[1].rect[0]);
    }

    #[test]
    fn arabic_line_is_read_right_to_left() {
        let visual: String = "مرحبا بالعالم".chars().rev().collect();
        let t = build_page_text(visual_line(&visual, 30.0), 200.0, 100.0);
        assert_eq!(words(&t), ["مرحبا", "بالعالم"]);
        assert!(t.lines[0].rtl);
    }

    #[test]
    fn latin_inside_hebrew_and_hebrew_inside_latin() {
        // Parágrafo LTR "abc שלום def": só o trecho hebraico se inverte.
        let t = build_page_text(visual_line("abc םולש def", 30.0), 200.0, 100.0);
        assert_eq!(words(&t), ["abc", "שלום", "def"]);
        assert!(!t.lines[0].rtl);
        // Parágrafo RTL "שלום abc עולם": visual = "םלוע abc םולש".
        let t = build_page_text(visual_line("םלוע abc םולש", 30.0), 200.0, 100.0);
        assert_eq!(words(&t), ["שלום", "abc", "עולם"]);
        assert!(t.lines[0].rtl);
    }

    #[test]
    fn digits_keep_their_order_inside_rtl_text() {
        // Lógico "שלום 123": o número fica à esquerda e continua "123".
        let t = build_page_text(visual_line("123 םולש", 30.0), 200.0, 100.0);
        assert_eq!(words(&t), ["שלום", "123"]);
        assert!(t.lines[0].rtl);
    }

    #[test]
    fn rtl_gap_without_space_glyphs_still_splits_words() {
        let mut g = visual_line("םולש", 30.0); // x de 10 a 30
        g.extend(
            "םלוע"
                .chars()
                .enumerate()
                .map(|(i, c)| glyph(&c.to_string(), 40.0 + 5.0 * i as f32, 30.0, 5.0)),
        );
        // Visual: "םולש" à esquerda, "םלוע" à direita; lógico (RTL): "עולם שלום".
        let t = build_page_text(g, 200.0, 100.0);
        assert_eq!(words(&t), ["עולם", "שלום"]);
    }

    /// Marca-d'água diagonal: glifos grandes, girados, sobre o parágrafo.
    fn watermark(word: &str) -> Vec<Glyph> {
        word.chars()
            .enumerate()
            .map(|(i, c)| {
                let (x, y) = (20.0 + 12.0 * i as f32, 90.0 - 6.0 * i as f32);
                let mut g = Glyph::new(&c.to_string(), [x, y - 40.0, x + 50.0, y + 10.0], 60.0);
                g.upright = false;
                g
            })
            .collect()
    }

    #[test]
    fn rotated_watermark_does_not_merge_paragraph_lines() {
        let mut g = visual_line("primeira linha", 40.0);
        g.extend(visual_line("segunda linha", 55.0));
        g.extend(visual_line("terceira linha", 70.0));
        g.extend(watermark("CONFIDENCIAL"));
        let t = build_page_text(g, 200.0, 120.0);
        let plain = t.plain_text();
        let lines: Vec<&str> = plain.lines().collect();
        for l in ["primeira linha", "segunda linha", "terceira linha"] {
            assert!(lines.contains(&l), "{plain:?}");
        }
        // Cada letra girada tem a sua linha.
        assert_eq!(lines.len(), 3 + 12, "{plain:?}");
        assert_eq!(lines.iter().filter(|l| l.chars().count() == 1).count(), 12);
    }

    #[test]
    fn big_upright_text_stays_apart_from_small_text_on_the_same_baseline() {
        let mut g = visual_line("pequeno", 40.0);
        g.push(Glyph::new("G", [100.0, 0.0, 140.0, 48.0], 40.0));
        let t = build_page_text(g, 200.0, 120.0);
        assert_eq!(t.lines.len(), 2, "{:?}", t.plain_text());
    }
}
