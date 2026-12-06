//! Fontes do motor de páginas (spec 50 R18): acha a fonte do documento
//! entre as instaladas (nome, peso, itálico), troca por uma parecida quando
//! falta e cai na fonte de reserva do app. Negrito e itálico que a família
//! não tem são simulados na gravação do PDF.

use crate::fonts::{faces, FaceInfo};
use skrifa::instance::{LocationRef, Size};
use skrifa::raw::TableProvider;
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Teto de um arquivo de fonte lido (as coleções CJK passam de 30 MB).
const MAX_FONT_FILE: u64 = 64 << 20;

type Bytes = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// Uma fonte carregada.
pub struct Face {
    /// Identidade na biblioteca (a do PDF é numerada na gravação).
    pub(crate) key: usize,
    data: Bytes,
    pub(crate) index: u32,
    /// Nome PostScript, só com caracteres seguros para o PDF.
    pub(crate) name: String,
    pub(crate) upem: f32,
    /// Acima e abaixo da linha de base, em frações do corpo (positivos).
    pub(crate) ascent: f32,
    pub(crate) descent: f32,
    /// Sublinhado e tachado: posição (acima da base) e espessura, no corpo.
    pub(crate) underline: (f32, f32),
    pub(crate) strike: (f32, f32),
    pub(crate) cap_height: f32,
    /// Caixa dos glifos em milésimos do corpo.
    pub(crate) bbox: [i64; 4],
    pub(crate) italic_angle: f32,
    pub(crate) weight: u16,
    pub(crate) italic: bool,
    pub(crate) hr: harfrust::Font,
}

impl Face {
    fn load(key: usize, data: Bytes, index: u32, weight: u16, italic: bool) -> Option<Face> {
        let (name, upem, ascent, descent, underline, strike, cap_height, bbox, italic_angle) = {
            let bytes: &[u8] = (*data).as_ref();
            let font = FontRef::from_index(bytes, index).ok()?;
            let m = font.metrics(Size::unscaled(), LocationRef::default());
            let upem = f32::from(m.units_per_em.max(16));
            // Altura da linha como o Word: as métricas do Windows (OS/2),
            // senão as do `hhea` com o espaço entre linhas.
            let (mut ascent, mut descent) = (m.ascent, -m.descent + m.leading.max(0.0));
            if let Ok(os2) = font.os2() {
                let (a, d) = (
                    f32::from(os2.us_win_ascent()),
                    f32::from(os2.us_win_descent()),
                );
                if a + d > 0.0 {
                    (ascent, descent) = (a, d);
                }
            }
            if ascent + descent <= 0.0 {
                (ascent, descent) = (upem * 0.9, upem * 0.25);
            }
            let deco = |d: Option<skrifa::metrics::Decoration>, def: (f32, f32)| {
                d.filter(|d| d.thickness > 0.0)
                    .map_or(def, |d| (d.offset / upem, d.thickness / upem))
            };
            let k = |v: f32| (v * 1000.0 / upem).round() as i64;
            let bbox = m.bounds.map_or([0, -250, 1000, 900], |b| {
                [k(b.x_min), k(b.y_min), k(b.x_max), k(b.y_max)]
            });
            let name: String = font
                .localized_strings(StringId::POSTSCRIPT_NAME)
                .english_or_first()
                .map(|s| s.chars().collect())
                .unwrap_or_default();
            let name: String = name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .take(60)
                .collect();
            (
                if name.is_empty() {
                    format!("Font{key}")
                } else {
                    name
                },
                upem,
                ascent / upem,
                descent / upem,
                deco(m.underline, (-0.1, 0.05)),
                deco(m.strikeout, (0.26, 0.05)),
                m.cap_height.map_or(0.7, |c| c / upem),
                bbox,
                m.italic_angle,
            )
        };
        let hr = harfrust::Font::new(harfrust::font::Blob::from(data.clone()), index)?;
        Some(Face {
            key,
            data,
            index,
            name,
            upem,
            ascent,
            descent,
            underline,
            strike,
            cap_height,
            bbox,
            italic_angle,
            weight,
            italic,
            hr,
        })
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        (*self.data).as_ref()
    }

    pub(crate) fn skrifa(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(self.bytes(), self.index).ok()
    }

    /// A fonte tem o caractere.
    pub(crate) fn has(&self, c: char) -> bool {
        self.hr
            .charmap()
            .map_unicode(c as u32)
            .is_some_and(|g| g.to_u32() != 0)
    }
}

/// Fonte escolhida para um trecho, com o que precisa ser simulado.
#[derive(Clone)]
pub(crate) struct Pick {
    pub(crate) face: Arc<Face>,
    pub(crate) fake_bold: bool,
    pub(crate) fake_italic: bool,
}

/// Substitutas de métricas iguais (as livres das comerciais e vice-versa).
const SUBSTITUTES: &[(&str, &[&str])] = &[
    ("calibri", &["carlito"]),
    ("calibri light", &["carlito"]),
    ("cambria", &["caladea"]),
    ("arial", &["liberation sans", "arimo", "helvetica"]),
    ("helvetica", &["arial", "liberation sans", "arimo"]),
    ("times new roman", &["liberation serif", "tinos", "times"]),
    ("times", &["times new roman", "liberation serif", "tinos"]),
    ("courier new", &["liberation mono", "cousine", "courier"]),
    ("courier", &["courier new", "liberation mono"]),
    ("segoe ui", &["helvetica neue", "noto sans"]),
    ("aptos", &["calibri", "carlito"]),
];

const SERIF: &[&str] = &[
    "times new roman",
    "liberation serif",
    "times",
    "noto serif",
    "dejavu serif",
];
const MONO: &[&str] = &[
    "courier new",
    "liberation mono",
    "menlo",
    "consolas",
    "dejavu sans mono",
];
const SANS: &[&str] = &[
    "calibri",
    "carlito",
    "arial",
    "liberation sans",
    "helvetica",
    "noto sans",
    "dejavu sans",
];

/// Fontes de cobertura ampla, na ordem tentada para um caractere que a
/// fonte do trecho não tem (depois vem a de reserva do app).
const COVERAGE: &[&str] = &[
    "segoe ui",
    "arial",
    "liberation sans",
    "dejavu sans",
    "noto sans",
    "segoe ui symbol",
    "arial unicode ms",
    "nirmala ui",
    "leelawadee ui",
    "microsoft yahei",
    "yu gothic",
    "malgun gothic",
    "pingfang sc",
    "hiragino sans",
    "apple sd gothic neo",
    "noto sans cjk sc",
    "geeza pro",
    "arial hebrew",
    "segoe ui emoji",
    "apple symbols",
];

const FALLBACK: usize = usize::MAX;

#[derive(Default)]
struct State {
    /// Fonte carregada por posição em `infos` (ou a de reserva); `None` se
    /// o arquivo não abriu.
    loaded: HashMap<usize, Option<Arc<Face>>>,
    picks: HashMap<(String, bool, bool), Pick>,
    chars: HashMap<(char, bool, bool), Option<Pick>>,
}

/// As fontes disponíveis para o PDF. Feita uma vez (varre as pastas) e
/// reutilizada; carrega cada arquivo só quando usado.
pub struct FontBook {
    infos: Vec<FaceInfo>,
    by_name: HashMap<String, Vec<usize>>,
    fallback: Arc<Face>,
    state: Mutex<State>,
}

/// A fonte de reserva não abriu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadFallback;

impl FontBook {
    /// Fontes das pastas (as do sistema, ou fixas nos testes) e a de
    /// reserva, usada quando nenhuma serve.
    pub fn new(dirs: &[PathBuf], fallback: &'static [u8]) -> Result<FontBook, BadFallback> {
        let fallback =
            Arc::new(Face::load(FALLBACK, Arc::new(fallback), 0, 400, false).ok_or(BadFallback)?);
        let infos = faces(dirs);
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, f) in infos.iter().enumerate() {
            for n in &f.names {
                let list = by_name.entry(n.to_lowercase()).or_default();
                if !list.contains(&i) {
                    list.push(i);
                }
            }
        }
        Ok(FontBook {
            infos,
            by_name,
            fallback,
            state: Mutex::new(State::default()),
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn load(&self, st: &mut State, i: usize) -> Option<Arc<Face>> {
        if let Some(f) = st.loaded.get(&i) {
            return f.clone();
        }
        if i == FALLBACK {
            return Some(self.fallback.clone());
        }
        let face = {
            let info = &self.infos[i];
            std::fs::metadata(&info.path)
                .ok()
                .filter(|m| m.len() <= MAX_FONT_FILE)
                .and_then(|_| std::fs::read(&info.path).ok())
                .and_then(|data| {
                    // Arquivo da coleção já lido: as outras fontes o reusam.
                    let shared = st
                        .loaded
                        .values()
                        .flatten()
                        .find(|f| f.key != FALLBACK && self.infos[f.key].path == info.path);
                    let bytes: Bytes = match shared {
                        Some(f) => f.data.clone(),
                        None => Arc::new(data),
                    };
                    Face::load(i, bytes, info.index, info.weight, info.italic)
                })
        }
        .map(Arc::new);
        st.loaded.insert(i, face.clone());
        face
    }

    /// Melhor fonte instalada com o nome (itálico igual, peso mais perto).
    fn best(&self, st: &mut State, name: &str, bold: bool, italic: bool) -> Option<Arc<Face>> {
        let mut cands = self.by_name.get(name)?.clone();
        let want = if bold { 700 } else { 400 };
        cands.sort_by_key(|&i| {
            let f = &self.infos[i];
            (
                u8::from(f.italic != italic),
                (i32::from(f.weight) - want).unsigned_abs(),
                i,
            )
        });
        cands.into_iter().find_map(|i| self.load(st, i))
    }

    /// Fonte para a família e o estilo pedidos.
    pub(crate) fn pick(&self, family: &str, bold: bool, italic: bool) -> Pick {
        let key = (family.trim().to_lowercase(), bold, italic);
        let mut st = self.state();
        if let Some(p) = st.picks.get(&key) {
            return p.clone();
        }
        let name = key.0.as_str();
        let subs = SUBSTITUTES
            .iter()
            .find(|(n, _)| *n == name)
            .map_or(&[][..], |(_, s)| *s);
        let generic = if ["mono", "courier", "consolas", "code"]
            .iter()
            .any(|w| name.contains(w))
        {
            MONO
        } else if [
            "times", "serif", "cambria", "georgia", "garamond", "book", "roman",
        ]
        .iter()
        .any(|w| name.contains(w))
            && !name.contains("sans")
        {
            SERIF
        } else {
            SANS
        };
        let face = std::iter::once(name)
            .chain(subs.iter().copied())
            .chain(generic.iter().copied())
            .find_map(|n| self.best(&mut st, n, bold, italic))
            .unwrap_or_else(|| self.fallback.clone());
        let pick = Pick {
            fake_bold: bold && face.weight < 600,
            fake_italic: italic && !face.italic,
            face,
        };
        // Documento com milhares de nomes de fonte: o cache não cresce sem fim.
        if st.picks.len() > 4096 {
            st.picks.clear();
        }
        st.picks.insert(key, pick.clone());
        pick
    }

    /// Fonte para um caractere que a do trecho não tem; `None` se nenhuma
    /// tem (sai o glifo vazio da fonte do trecho).
    pub(crate) fn for_char(&self, c: char, bold: bool, italic: bool) -> Option<Pick> {
        if let Some(p) = self.state().chars.get(&(c, bold, italic)) {
            return p.clone();
        }
        let found = COVERAGE
            .iter()
            .filter(|n| self.by_name.contains_key(**n))
            .map(|n| self.pick(n, bold, italic))
            .chain(std::iter::once_with(|| self.fallback_pick(bold, italic)))
            .find(|p| p.face.has(c));
        let mut st = self.state();
        if st.chars.len() > 65_536 {
            st.chars.clear();
        }
        st.chars.insert((c, bold, italic), found.clone());
        found
    }

    fn fallback_pick(&self, bold: bool, italic: bool) -> Pick {
        Pick {
            fake_bold: bold,
            fake_italic: italic,
            face: self.fallback.clone(),
        }
    }
}
