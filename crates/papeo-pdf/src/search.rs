//! Busca no texto de uma página (spec 36 R3): sem acento e sem caixa, a
//! consulta pode atravessar palavras e linhas.

use crate::text::PageText;
use unicode_normalization::UnicodeNormalization;

/// Consulta acima disso é cortada (evita varredura inútil).
const MAX_QUERY_CHARS: usize = 512;

/// Um acerto: retângulos `[x0, y0, x1, y1]` (pontos, origem no topo) a
/// realçar, um por linha tocada.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// Página, base 0.
    pub page: usize,
    /// União das palavras tocadas em cada linha. O realce cobre a palavra
    /// inteira, mesmo quando o acerto é só um pedaço dela.
    pub rects: Vec<[f32; 4]>,
}

/// Marcas que a busca ignora: combinantes latinos, pontos e acentos do
/// hebraico (niqqud) e vogais do árabe (harakat). Ficam de fora a maqaf
/// (U+05BE, tratada como espaço), o paseq (U+05C0), o sof pasuq (U+05C3) e o
/// nun hafukha (U+05C6), que são pontuação.
fn is_mark(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F
        | 0x0591..=0x05BD
        | 0x05BF
        | 0x05C1..=0x05C2
        | 0x05C4..=0x05C5
        | 0x05C7
        | 0x064B..=0x065F
        | 0x0670)
}

/// Normaliza um trecho: NFKD (separa acentos e abre ligaduras como "ﬁ"),
/// sem marcas e em minúsculas. A maqaf vira espaço.
fn fold(s: &str) -> impl Iterator<Item = char> + '_ {
    s.nfkd()
        .filter(|c| !is_mark(*c))
        .flat_map(|c| c.to_lowercase())
        .map(|c| if c == '\u{5BE}' { ' ' } else { c })
}

/// Consulta normalizada: sem acento, sem caixa, espaços múltiplos viram um.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query(Vec<char>);

impl Query {
    /// `None` quando a consulta é vazia depois de normalizada.
    pub fn new(query: &str) -> Option<Query> {
        let mut out: Vec<char> = Vec::new();
        for c in fold(query) {
            if c.is_whitespace() {
                if !out.is_empty() && out.last() != Some(&' ') {
                    out.push(' ');
                }
            } else {
                out.push(c);
            }
            if out.len() >= MAX_QUERY_CHARS {
                break;
            }
        }
        while out.last() == Some(&' ') {
            out.pop();
        }
        (!out.is_empty()).then_some(Query(out))
    }
}

/// Busca `query` no texto da página `page`. Os acertos não se sobrepõem e
/// saem na ordem de leitura (lógica) do texto.
pub fn find_in_text(text: &PageText, page: usize, query: &Query) -> Vec<Hit> {
    // Texto da página como uma sequência só: palavras separadas por um
    // espaço, linhas também. `owner` diz de que palavra veio cada caractere
    // (`usize::MAX` nos espaços).
    let mut flat: Vec<char> = Vec::new();
    let mut owner: Vec<usize> = Vec::new();
    let mut line_of = vec![0usize; text.words.len()];
    for (n, line) in text.lines.iter().enumerate() {
        for i in line.words.clone() {
            line_of[i] = n;
            let before = flat.len();
            for c in fold(&text.words[i].text) {
                if !c.is_whitespace() {
                    flat.push(c);
                    owner.push(i);
                } else if flat.len() > before && flat.last() != Some(&' ') {
                    flat.push(' '); // maqaf ou espaço dentro da palavra
                    owner.push(usize::MAX);
                }
            }
            if flat.len() == before {
                continue; // palavra que some na normalização
            }
            if flat.last() != Some(&' ') {
                flat.push(' ');
                owner.push(usize::MAX);
            }
        }
    }
    let q = &query.0;
    let mut hits = Vec::new();
    let mut i = 0;
    while i + q.len() <= flat.len() {
        if flat[i..i + q.len()] != q[..] {
            i += 1;
            continue;
        }
        // Palavras tocadas, agrupadas por linha.
        let mut rects: Vec<[f32; 4]> = Vec::new();
        let mut last_word = usize::MAX;
        let mut last_line = usize::MAX;
        for &w in &owner[i..i + q.len()] {
            if w == usize::MAX || w == last_word {
                continue;
            }
            last_word = w;
            let line = line_of[w];
            let r = text.words[w].rect;
            match rects.last_mut() {
                Some(b) if line == last_line => {
                    *b = [
                        b[0].min(r[0]),
                        b[1].min(r[1]),
                        b[2].max(r[2]),
                        b[3].max(r[3]),
                    ];
                }
                _ => rects.push(r),
            }
            last_line = line;
        }
        hits.push(Hit { page, rects });
        i += q.len();
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{Line, Word};

    fn word(t: &str, x: f32, y: f32) -> Word {
        Word {
            text: t.to_string(),
            rect: [x, y, x + 10.0, y + 10.0],
        }
    }

    /// Duas linhas: "Café  Açúcar doce" e "ﬁm de Linha".
    fn sample() -> PageText {
        PageText {
            words: vec![
                word("Café", 0.0, 0.0),
                word("Açúcar", 20.0, 0.0),
                word("doce", 40.0, 0.0),
                word("ﬁm", 0.0, 20.0),
                word("de", 20.0, 20.0),
                word("Linha", 40.0, 20.0),
            ],
            lines: vec![
                Line {
                    words: 0..3,
                    rtl: false,
                },
                Line {
                    words: 3..6,
                    rtl: false,
                },
            ],
        }
    }

    fn find(t: &PageText, q: &str) -> Vec<Hit> {
        find_in_text(t, 4, &Query::new(q).unwrap())
    }

    #[test]
    fn ignores_accents_and_case() {
        let t = sample();
        let h = find(&t, "CAFE");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].page, 4);
        assert_eq!(h[0].rects, vec![[0.0, 0.0, 10.0, 10.0]]);
        assert_eq!(find(&t, "acucar").len(), 1);
        assert_eq!(find(&t, "ÁÇÚCAR").len(), 1);
    }

    #[test]
    fn crosses_words_on_the_same_line_with_one_rect() {
        let h = find(&sample(), "cafe   acucar");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].rects, vec![[0.0, 0.0, 30.0, 10.0]]);
    }

    #[test]
    fn crosses_lines_with_one_rect_per_line() {
        let h = find(&sample(), "doce fim");
        assert_eq!(h.len(), 1);
        assert_eq!(
            h[0].rects,
            vec![[40.0, 0.0, 50.0, 10.0], [0.0, 20.0, 10.0, 30.0]]
        );
    }

    #[test]
    fn matches_inside_words_and_through_ligatures() {
        let t = sample();
        assert_eq!(find(&t, "ucar do").len(), 1);
        assert_eq!(find(&t, "fim").len(), 1); // "ﬁ" vira "fi"
    }

    #[test]
    fn counts_each_occurrence_and_misses_cleanly() {
        let mut t = sample();
        t.words.push(word("de", 60.0, 20.0));
        t.lines[1].words = 3..7;
        assert_eq!(find(&t, "de").len(), 2);
        assert!(find(&t, "inexistente").is_empty());
        assert!(find(&PageText::default(), "x").is_empty());
    }

    #[test]
    fn empty_queries_are_rejected() {
        assert!(Query::new("").is_none());
        assert!(Query::new("   \t\n").is_none());
        assert!(Query::new("\u{301}").is_none());
    }

    #[test]
    fn hebrew_punctuation_is_not_a_mark_and_maqaf_separates_words() {
        for c in ['\u{5BE}', '\u{5C0}', '\u{5C3}', '\u{5C6}'] {
            assert!(!is_mark(c), "{c:?}");
        }
        assert!(is_mark('\u{5B7}') && is_mark('\u{5C1}'));
        let t = PageText {
            words: vec![word("אל\u{5BE}בית", 0.0, 0.0)],
            lines: vec![Line {
                words: 0..1,
                rtl: true,
            }],
        };
        assert_eq!(find(&t, "אל בית").len(), 1);
        assert_eq!(find(&t, "אל\u{5BE}בית").len(), 1);
        assert_eq!(find(&t, "בית").len(), 1);
        // O sof pasuq não some: "בית׃" não casa com "בית" colado ao fim.
        assert!(Query::new("בית\u{5C3}").is_some());
    }

    #[test]
    fn hebrew_points_and_arabic_marks_are_ignored() {
        let t = PageText {
            words: vec![word("שָׁלוֹם", 0.0, 0.0), word("مَرْحَبًا", 20.0, 0.0)],
            lines: vec![Line {
                words: 0..2,
                rtl: true,
            }],
        };
        assert_eq!(find(&t, "שלום").len(), 1);
        assert_eq!(find(&t, "مرحبا").len(), 1);
    }
}
