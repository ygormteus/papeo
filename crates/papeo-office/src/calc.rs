//! Recálculo incremental (spec 35 R3, R14, R17).
//!
//! - Cada fórmula é analisada uma vez; as filhas de uma fórmula compartilhada
//!   usam a árvore da mestre com deslocamento.
//! - Um índice de dependências diz, para uma célula, que fórmulas leem uma
//!   faixa que a contém. Depois de uma edição, só as dependentes (diretas e
//!   indiretas) e as voláteis são recalculadas, em ordem topológica; o custo
//!   não cresce com o tamanho da pasta.
//! - Os resultados ficam numa camada à parte (`values`); o valor gravado pelo
//!   Excel continua na grade e volta a valer quando a fórmula não pode ser
//!   calculada pelo Papeo (R14).
//! - Matriz dinâmica (spec 45): resultado maior que 1×1 derrama nas células
//!   à direita e abaixo da origem, se estiverem livres; senão `#SPILL!`. As
//!   células escritas ficam numa camada (`overlay`) até o fim do recálculo;
//!   o `Workbook` então as grava na grade (`take_spill_writes`).

use std::cell::Cell as StdCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ops::ControlFlow;
use std::rc::Rc;

use crate::formula::eval::place;
use crate::formula::functions::is_volatile;
use crate::formula::{parse, Array, Context, ErrorKind, Eval, Expr, Locale, Range, Value};
use crate::grid::{Arena, Cell, FormulaKind, Grid, Kind};
use crate::sheet_layout::Area;
use crate::xml::{MAX_COL, MAX_ROW};

/// Maior área derramada (spec 45, R8): acima dela, `#SPILL!`.
pub(crate) const MAX_SPILL_CELLS: u64 = 1_000_000;

/// Por que uma fórmula está em `#SPILL!` (R6, R8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpillWhy {
    /// Célula ocupada (valor, texto, fórmula ou área de outra origem).
    Cell(u32, u32),
    /// Célula mesclada no caminho.
    Merge(u32, u32),
    /// A área passaria da última linha ou coluna da aba.
    Edge,
    /// Mais de 1 milhão de células.
    Size,
}

/// O que o recálculo derramou e a grade ainda não tem.
#[derive(Default)]
pub(crate) struct SpillWrites {
    /// Células da área (fora a origem) com o valor novo; vazio apaga.
    pub cells: Vec<(CellId, Value)>,
    /// Origens cuja área mudou: área nova (`None`: deixou de derramar).
    pub areas: Vec<(CellId, Option<Range>)>,
}

/// (aba, linha, coluna).
pub(crate) type CellId = (usize, u32, u32);

/// O que o cálculo enxerga da pasta, emprestado a cada operação.
pub(crate) struct Book<'a> {
    pub names: Vec<&'a str>,
    pub grids: Vec<&'a Grid>,
    pub shared: &'a Arena,
    /// Células mescladas de cada aba (bloqueiam a área derramada, R6).
    pub merges: Vec<&'a [Area]>,
}

impl Book<'_> {
    fn cell(&self, id: CellId) -> Option<&Cell> {
        self.grids.get(id.0)?.cell(id.1, id.2)
    }

    /// Valor guardado na grade (numa fórmula, o último gravado no arquivo).
    pub fn stored(&self, sheet: usize, cell: &Cell) -> Value {
        let grid = self.grids[sheet];
        let (kind, payload) = match cell.kind() {
            Kind::Formula => match grid.formulas.get(cell.payload as usize) {
                Some(f) => (f.value_kind(), f.value),
                None => return Value::Empty,
            },
            k => (k, cell.payload),
        };
        match kind {
            Kind::Number => Value::Number(f64::from_bits(payload)),
            Kind::Shared => Value::text(self.shared.get(payload as u32)),
            Kind::Text => Value::text(grid.texts.get(payload as u32)),
            Kind::Bool => Value::Bool(payload != 0),
            Kind::Error => Value::Error(
                ErrorKind::parse(grid.texts.get(payload as u32)).unwrap_or(ErrorKind::Value),
            ),
            Kind::Empty | Kind::Formula => Value::Empty,
        }
    }
}

/// Nome definido já analisado.
pub(crate) struct Name {
    pub local_sheet: Option<usize>,
    pub expr: Rc<Expr>,
}

// ---- Índice de dependências ----

/// Faixas pequenas ficam em baldes finos (64 linhas × 16 colunas), médias em
/// baldes largos (1024 × 256) e as enormes (colunas inteiras) numa lista.
#[derive(Default)]
struct DepIndex {
    fine: HashMap<(usize, u32, u32), Vec<(Range, CellId)>>,
    coarse: HashMap<(usize, u32, u32), Vec<(Range, CellId)>>,
    big: Vec<(Range, CellId)>,
}

const FINE: (u32, u32) = (6, 4);
const COARSE: (u32, u32) = (10, 8);
const MAX_BUCKETS: u64 = 16;

fn buckets(r: &Range, (rs, cs): (u32, u32)) -> (u32, u32, u32, u32, u64) {
    let (b1, b2) = (r.r1 >> rs, r.r2 >> rs);
    let (k1, k2) = (r.c1 >> cs, r.c2 >> cs);
    let n = u64::from(b2 - b1 + 1) * u64::from(k2 - k1 + 1);
    (b1, b2, k1, k2, n)
}

impl DepIndex {
    fn place(&mut self, r: Range, id: CellId, add: bool) {
        for (map, shift) in [(&mut self.fine, FINE), (&mut self.coarse, COARSE)] {
            let (b1, b2, k1, k2, n) = buckets(&r, shift);
            if n <= MAX_BUCKETS {
                for b in b1..=b2 {
                    for k in k1..=k2 {
                        let key = (r.sheet, b, k);
                        if add {
                            map.entry(key).or_default().push((r, id));
                        } else if let Some(v) = map.get_mut(&key) {
                            v.retain(|x| x.1 != id);
                            if v.is_empty() {
                                map.remove(&key);
                            }
                        }
                    }
                }
                return;
            }
        }
        if add {
            self.big.push((r, id));
        } else {
            self.big.retain(|x| x.1 != id);
        }
    }

    /// Fórmulas que leem a célula.
    fn query(&self, (sheet, row, col): CellId, out: &mut Vec<CellId>) {
        let start = out.len();
        for (map, (rs, cs)) in [(&self.fine, FINE), (&self.coarse, COARSE)] {
            if let Some(v) = map.get(&(sheet, row >> rs, col >> cs)) {
                out.extend(
                    v.iter()
                        .filter(|(r, _)| r.contains(sheet, row, col))
                        .map(|x| x.1),
                );
            }
        }
        out.extend(
            self.big
                .iter()
                .filter(|(r, _)| r.contains(sheet, row, col))
                .map(|x| x.1),
        );
        let mut tail = out.split_off(start);
        tail.sort_unstable();
        tail.dedup();
        out.extend(tail);
    }

    /// Fórmulas que leem alguma célula do retângulo (área derramada).
    fn query_range(&self, r: &Range, out: &mut Vec<CellId>) {
        let start = out.len();
        let hits = |x: &Range| {
            x.sheet == r.sheet && x.r1 <= r.r2 && x.r2 >= r.r1 && x.c1 <= r.c2 && x.c2 >= r.c1
        };
        for (map, shift) in [(&self.fine, FINE), (&self.coarse, COARSE)] {
            let (b1, b2, k1, k2, _) = buckets(r, shift);
            for b in b1..=b2 {
                for k in k1..=k2 {
                    if let Some(v) = map.get(&(r.sheet, b, k)) {
                        out.extend(v.iter().filter(|(x, _)| hits(x)).map(|x| x.1));
                    }
                }
            }
        }
        out.extend(self.big.iter().filter(|(x, _)| hits(x)).map(|x| x.1));
        let mut tail = out.split_off(start);
        tail.sort_unstable();
        tail.dedup();
        out.extend(tail);
    }
}

// ---- Motor ----

pub(crate) struct Calc {
    pub locale: Locale,
    pub date1904: bool,
    /// Minutos a somar ao UTC para "agora" (AGORA, HOJE).
    pub utc_offset_minutes: i32,
    names: HashMap<String, Vec<Name>>,
    /// Árvore por (aba, índice do texto da fórmula); `None`: não analisável.
    asts: HashMap<(usize, u32), Option<Rc<Expr>>>,
    /// Fórmulas compartilhadas: `si` → (linha, coluna, texto) da mestre.
    masters: Vec<HashMap<u32, (u32, u32, u32)>>,
    index: DepIndex,
    precedents: HashMap<CellId, Vec<Range>>,
    volatile: HashSet<CellId>,
    /// Voláteis de alvo dinâmico (INDIRETO, DESLOC, CÉL): o índice não vê o
    /// que elas leem, então são calculadas depois das outras sujas.
    dynamic: HashSet<CellId>,
    /// Fórmulas não calculadas cujas entradas mudaram: o valor guardado pode
    /// estar velho, e quem as lê também fica não calculada (R14).
    stale: HashSet<CellId>,
    /// Fórmulas fundas demais para o índice (nomes encadeados): não calculadas.
    deep: HashSet<CellId>,
    /// Sujas ainda não avaliadas no recálculo em andamento.
    pending: HashSet<CellId>,
    /// Resultados calculados pelo Papeo.
    pub values: HashMap<CellId, Value>,
    /// Fórmulas que o Papeo não sabe calcular (R14).
    pub uncalculated: HashSet<CellId>,
    /// Fórmulas em referência circular.
    pub circular: HashSet<CellId>,
    /// Origens em `#SPILL!`: área pretendida e o motivo (R6–R8). A área
    /// pretendida também é dependência (liberar uma célula recalcula, R7).
    pub blocked: HashMap<CellId, (Range, SpillWhy)>,
    /// Células derramadas neste recálculo, por aba (`Empty`: apagada).
    overlay: Vec<BTreeMap<(u32, u32), Value>>,
    /// Áreas que mudaram neste recálculo (origem → área nova).
    area_delta: HashMap<CellId, Option<Range>>,
    /// Células da camada que mudaram nesta passada.
    spill_changed: Vec<CellId>,
    /// Áreas de antes cujos leitores já entraram nesta passada.
    queried: Vec<Range>,
    used: Vec<Option<Range>>,
    seed: StdCell<u64>,
}

impl Calc {
    pub fn build(book: &Book, names: HashMap<String, Vec<Name>>, date1904: bool) -> Calc {
        let n = book.grids.len();
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9E37_79B9_7F4A_7C15, |d| d.as_nanos() as u64 | 1);
        let mut calc = Calc {
            locale: Locale::En,
            date1904,
            utc_offset_minutes: 0,
            names,
            asts: HashMap::new(),
            masters: vec![HashMap::new(); n],
            index: DepIndex::default(),
            precedents: HashMap::new(),
            volatile: HashSet::new(),
            dynamic: HashSet::new(),
            stale: HashSet::new(),
            pending: HashSet::new(),
            deep: HashSet::new(),
            values: HashMap::new(),
            uncalculated: HashSet::new(),
            circular: HashSet::new(),
            blocked: HashMap::new(),
            overlay: vec![BTreeMap::new(); n],
            area_delta: HashMap::new(),
            spill_changed: Vec::new(),
            queried: Vec::new(),
            used: vec![None; n],
            seed: StdCell::new(seed),
        };
        let mut ids = Vec::new();
        for (s, grid) in book.grids.iter().enumerate() {
            for row in &grid.rows {
                for cell in &row.cells {
                    let col = u32::from(cell.col);
                    calc.touch((s, row.r, col));
                    if cell.kind() != Kind::Formula {
                        continue;
                    }
                    ids.push((s, row.r, col));
                    if let Some(f) = grid.formulas.get(cell.payload as usize) {
                        if let FormulaKind::Shared { si, master: true } = f.kind() {
                            calc.masters[s].insert(si, (row.r, col, f.text));
                        }
                    }
                }
            }
        }
        for id in ids {
            calc.index_cell(book, id);
        }
        calc
    }

    /// Amplia o trecho usado da aba.
    pub fn touch(&mut self, (s, row, col): CellId) {
        let Some(u) = self.used.get_mut(s) else {
            return;
        };
        *u = Some(match *u {
            None => Range::cell(s, row, col),
            Some(r) => Range {
                sheet: s,
                r1: r.r1.min(row),
                c1: r.c1.min(col),
                r2: r.r2.max(row),
                c2: r.c2.max(col),
            },
        });
    }

    /// Árvore e deslocamento da fórmula da célula; `None`: o Papeo não a
    /// calcula (fórmula de matriz, texto que o analisador não entende,
    /// mestre ausente).
    fn formula_of(&mut self, book: &Book, id: CellId) -> Option<(Rc<Expr>, i64, i64)> {
        let (s, row, col) = id;
        let grid = *book.grids.get(s)?;
        let cell = grid.cell(row, col)?;
        if cell.kind() != Kind::Formula {
            return None;
        }
        let f = grid.formulas.get(cell.payload as usize)?;
        let (text, mrow, mcol) = match f.kind() {
            FormulaKind::Array => return None,
            FormulaKind::Normal
            | FormulaKind::Dynamic
            | FormulaKind::Shared { master: true, .. } => (f.text, row, col),
            FormulaKind::Shared { si, master: false } => {
                let &(mr, mc, t) = self.masters.get(s)?.get(&si)?;
                (t, mr, mc)
            }
        };
        let ast = self
            .asts
            .entry((s, text))
            .or_insert_with(|| {
                parse(grid.formula_text.get(text), Locale::En)
                    .ok()
                    .map(Rc::new)
            })
            .clone()?;
        Some((
            ast,
            i64::from(row) - i64::from(mrow),
            i64::from(col) - i64::from(mcol),
        ))
    }

    /// Registra as dependências da fórmula da célula.
    pub fn index_cell(&mut self, book: &Book, id: CellId) {
        let Some((ast, dr, dc)) = self.formula_of(book, id) else {
            if book.cell(id).is_some_and(|c| c.kind() == Kind::Formula) {
                self.uncalculated.insert(id);
            }
            return;
        };
        let mut refs = Vec::new();
        let mut flags = Flags::default();
        self.collect(book, &ast, id.0, dr, dc, &mut refs, &mut flags, 0);
        refs.sort_unstable_by_key(|r| (r.sheet, r.r1, r.c1, r.r2, r.c2));
        refs.dedup();
        for r in &refs {
            self.index.place(*r, id, true);
        }
        self.precedents.insert(id, refs);
        if flags.volatile {
            self.volatile.insert(id);
        }
        if flags.dynamic {
            self.dynamic.insert(id);
        }
        if flags.too_deep {
            self.deep.insert(id);
            self.uncalculated.insert(id);
        }
    }

    /// Esquece a fórmula da célula (vai ser trocada ou apagada).
    pub fn unindex_cell(&mut self, id: CellId) {
        if let Some(refs) = self.precedents.remove(&id) {
            for r in refs {
                self.index.place(r, id, false);
            }
        }
        self.volatile.remove(&id);
        self.dynamic.remove(&id);
        self.deep.remove(&id);
        self.stale.remove(&id);
        self.values.remove(&id);
        self.uncalculated.remove(&id);
        self.circular.remove(&id);
        self.blocked.remove(&id);
    }

    /// Teto de `collect` (árvore e nomes somados).
    #[allow(clippy::too_many_arguments)]
    fn collect(
        &self,
        book: &Book,
        e: &Expr,
        sheet: usize,
        dr: i64,
        dc: i64,
        out: &mut Vec<Range>,
        flags: &mut Flags,
        depth: u32,
    ) {
        if flags.level >= 512 {
            flags.too_deep = true;
            return;
        }
        flags.level += 1;
        self.collect_node(book, e, sheet, dr, dc, out, flags, depth);
        flags.level -= 1;
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_node(
        &self,
        book: &Book,
        e: &Expr,
        sheet: usize,
        dr: i64,
        dc: i64,
        out: &mut Vec<Range>,
        flags: &mut Flags,
        depth: u32,
    ) {
        match e {
            Expr::Ref { sheet: name, r } => {
                let s = match name {
                    None => Some(sheet),
                    Some(n) => sheet_index(book, n),
                };
                if let Some(Ok(r)) = s.map(|s| place(r, s, dr, dc)) {
                    out.push(r);
                }
            }
            Expr::Name(n) => {
                if depth < 16 {
                    if let Some(def) = self.name(n, sheet) {
                        self.collect(book, &def, sheet, 0, 0, out, flags, depth + 1);
                    }
                }
            }
            Expr::Call { name, args } => {
                if is_volatile(name) {
                    flags.volatile = true;
                }
                if matches!(name.as_str(), "INDIRECT" | "OFFSET" | "CELL") {
                    flags.dynamic = true;
                }
                for a in args {
                    self.collect(book, a, sheet, dr, dc, out, flags, depth);
                }
            }
            Expr::Unary(_, x) | Expr::Percent(x) | Expr::Paren(x) => {
                self.collect(book, x, sheet, dr, dc, out, flags, depth)
            }
            Expr::Binary(_, a, b) => {
                self.collect(book, a, sheet, dr, dc, out, flags, depth);
                self.collect(book, b, sheet, dr, dc, out, flags, depth);
            }
            Expr::Array(rows) => {
                for x in rows.iter().flatten() {
                    self.collect(book, x, sheet, dr, dc, out, flags, depth);
                }
            }
            _ => {}
        }
    }

    fn name(&self, n: &str, sheet: usize) -> Option<Rc<Expr>> {
        let defs = self.names.get(&n.to_uppercase())?;
        defs.iter()
            .find(|d| d.local_sheet == Some(sheet))
            .or_else(|| defs.iter().find(|d| d.local_sheet.is_none()))
            .map(|d| d.expr.clone())
    }

    /// Recalcula o que depende das células mudadas (e as voláteis). Áreas
    /// derramadas que cresceram para células novas pedem outra passada para
    /// quem lê essas células (R10); o limite de passadas corta laços.
    pub fn recalc(&mut self, book: &Book, changed: &[CellId]) {
        let mut next = changed.to_vec();
        for _ in 0..8 {
            self.spill_changed.clear();
            self.queried.clear();
            self.recalc_pass(book, &next);
            let queried = std::mem::take(&mut self.queried);
            next = std::mem::take(&mut self.spill_changed)
                .into_iter()
                .filter(|&(s, r, c)| !queried.iter().any(|q| q.contains(s, r, c)))
                .collect();
            if next.is_empty() {
                break;
            }
        }
        // Passadas esgotadas: quem ainda lê áreas que mudaram fica marcado
        // como não calculado, nunca com valor velho sem aviso.
        if !next.is_empty() {
            let mut readers = Vec::new();
            for &cell in &next {
                self.index.query(cell, &mut readers);
            }
            for id in readers {
                self.values.remove(&id);
                self.uncalculated.insert(id);
                self.stale.insert(id);
            }
        }
        self.queried.clear();
        self.spill_changed.clear();
    }

    /// Uma passada do recálculo incremental.
    fn recalc_pass(&mut self, book: &Book, changed: &[CellId]) {
        let mut dirty: HashSet<CellId> = HashSet::new();
        let mut order_hint: Vec<CellId> = Vec::new();
        let mut edges: HashMap<CellId, Vec<CellId>> = HashMap::new();
        let mut queue: VecDeque<CellId> = VecDeque::new();
        let is_formula = |id: CellId| book.cell(id).is_some_and(|c| c.kind() == Kind::Formula);
        for &id in changed.iter().chain(self.volatile.iter()) {
            if is_formula(id) && dirty.insert(id) {
                order_hint.push(id);
            }
            queue.push_back(id);
        }
        let mut found = Vec::new();
        let mut visited: HashSet<CellId> = HashSet::new();
        while let Some(c) = queue.pop_front() {
            if !visited.insert(c) {
                continue;
            }
            found.clear();
            self.index.query(c, &mut found);
            // Origem com área: quem lê a área depende dela (R10).
            if let Some(area) = self.area(book, c) {
                self.index.query_range(&area, &mut found);
                self.queried.push(area);
                found.extend(
                    self.blocked
                        .iter()
                        .filter(|(o, (want, _))| **o != c && intersects(want, &area))
                        .map(|(o, _)| *o),
                );
            }
            // Célula no caminho de uma área bloqueada: a origem tenta de novo (R7).
            if !self.blocked.is_empty() {
                found.extend(
                    self.blocked
                        .iter()
                        .filter(|(o, (want, _))| **o != c && want.contains(c.0, c.1, c.2))
                        .map(|(o, _)| *o),
                );
            }
            found.sort_unstable();
            found.dedup();
            if found.is_empty() {
                continue;
            }
            edges.entry(c).or_default().extend_from_slice(&found);
            for &d in &found {
                if dirty.insert(d) {
                    order_hint.push(d);
                }
                queue.push_back(d);
            }
        }
        // Ordem topológica (Kahn) só entre as sujas.
        let mut indeg: HashMap<CellId, usize> = order_hint.iter().map(|&d| (d, 0)).collect();
        for (from, tos) in &edges {
            if !dirty.contains(from) {
                continue;
            }
            for to in tos {
                if let Some(n) = indeg.get_mut(to) {
                    *n += 1;
                }
            }
        }
        let mut ready: VecDeque<CellId> = VecDeque::new();
        let mut deferred: VecDeque<CellId> = VecDeque::new();
        for &d in &order_hint {
            if indeg.get(&d) == Some(&0) {
                if self.dynamic.contains(&d) {
                    deferred.push_back(d);
                } else {
                    ready.push_back(d);
                }
            }
        }
        let mut cyclic: HashSet<CellId> = HashSet::new();
        self.pending = order_hint.iter().copied().collect();
        // Tentativas de cada dinâmica que leu uma célula ainda pendente.
        let mut retries: HashMap<CellId, u32> = HashMap::new();
        loop {
            // As dinâmicas só depois que nada mais estiver pronto.
            while let Some(id) = ready.pop_front().or_else(|| deferred.pop_front()) {
                self.circular.remove(&id);
                if self.evaluate(book, id) {
                    // Leu algo ainda por calcular: tenta de novo no fim; sem
                    // progresso, fica não calculada (R14).
                    let n = retries.entry(id).or_insert(0);
                    *n += 1;
                    if *n <= 8 {
                        deferred.push_back(id);
                        continue;
                    }
                    self.values.remove(&id);
                    self.uncalculated.insert(id);
                    self.stale.insert(id);
                }
                self.pending.remove(&id);
                for to in edges.get(&id).into_iter().flatten() {
                    if cyclic.contains(to) {
                        continue;
                    }
                    if let Some(n) = indeg.get_mut(to) {
                        *n -= 1;
                        if *n == 0 {
                            if self.dynamic.contains(to) {
                                deferred.push_back(*to);
                            } else {
                                ready.push_back(*to);
                            }
                        }
                    }
                }
            }
            let left: Vec<CellId> = order_hint
                .iter()
                .copied()
                .filter(|d| !cyclic.contains(d) && indeg.get(d).is_some_and(|n| *n > 0))
                .collect();
            if left.is_empty() {
                break;
            }
            // Referência circular: o Excel (sem iteração) mostra 0 nas células
            // do ciclo; as que só dependem dele calculam com esse 0.
            let mut members = cycle_members(&left, &edges);
            if members.is_empty() {
                members = left.iter().copied().collect();
            }
            for &c in &members {
                self.pending.remove(&c);
                cyclic.insert(c);
                self.circular.insert(c);
                self.uncalculated.remove(&c);
                self.stale.remove(&c);
                self.values.insert(c, Value::Number(0.0));
            }
            for c in members {
                for to in edges.get(&c).into_iter().flatten() {
                    if cyclic.contains(to) {
                        continue;
                    }
                    if let Some(n) = indeg.get_mut(to) {
                        *n -= 1;
                        if *n == 0 {
                            if self.dynamic.contains(to) {
                                deferred.push_back(*to);
                            } else {
                                ready.push_back(*to);
                            }
                        }
                    }
                }
            }
        }
        self.pending.clear();
    }

    /// Calcula todas as fórmulas (abrir arquivo sem valores, conferência).
    pub fn recalc_all(&mut self, book: &Book) {
        let mut all = Vec::new();
        for (s, grid) in book.grids.iter().enumerate() {
            for row in &grid.rows {
                for cell in &row.cells {
                    if cell.kind() == Kind::Formula {
                        all.push((s, row.r, u32::from(cell.col)));
                    }
                }
            }
        }
        self.recalc(book, &all);
    }

    /// Avalia a célula. `true`: é dinâmica e leu uma célula ainda pendente
    /// (nada foi guardado; precisa de nova tentativa).
    fn evaluate(&mut self, book: &Book, id: CellId) -> bool {
        let found = if self.deep.contains(&id) {
            None
        } else {
            self.formula_of(book, id)
        };
        let Some((ast, dr, dc)) = found else {
            self.values.remove(&id);
            self.uncalculated.insert(id);
            self.stale.insert(id);
            return false;
        };
        // Só fórmula dinâmica derrama: a fórmula comum do arquivo segue a
        // interseção implícita do Excel e fica não calculada (R14).
        let spills = is_dynamic(book, id);
        let (result, tainted, waiting) = {
            let ctx = Ctx {
                book,
                calc: self,
                me: id,
                tainted: StdCell::new(false),
                waiting: StdCell::new(false),
            };
            let mut ev = Eval::new(&ctx, id.0, id.1, id.2).with_offset(dr, dc);
            let r = if spills {
                ev.formula_spill(&ast)
            } else {
                ev.formula(&ast)
            };
            (r, ctx.tainted.get(), ctx.waiting.get())
        };
        if waiting && self.dynamic.contains(&id) {
            return true;
        }
        match result {
            Some(Value::Array(a)) if !tainted => {
                self.uncalculated.remove(&id);
                self.stale.remove(&id);
                self.spill(book, id, &a);
            }
            Some(v) if !tainted => {
                if spills {
                    self.unspill(book, id);
                    self.blocked.remove(&id);
                    // Matriz recusada pela própria função (acima do teto, R8):
                    // a dica diz o motivo.
                    if v == Value::Error(ErrorKind::Spill) {
                        self.blocked
                            .insert(id, (Range::cell(id.0, id.1, id.2), SpillWhy::Size));
                    }
                }
                self.values.insert(id, v);
                self.uncalculated.remove(&id);
                self.stale.remove(&id);
            }
            _ => {
                self.values.remove(&id);
                self.uncalculated.insert(id);
                self.stale.insert(id);
            }
        }
        false
    }

    /// Área derramada atual da origem (a deste recálculo ou a da grade).
    pub fn area(&self, book: &Book, (s, r, c): CellId) -> Option<Range> {
        if let Some(a) = self.area_delta.get(&(s, r, c)) {
            return *a;
        }
        let &(r2, c2) = book.grids.get(s)?.spills.get(&(r, c))?;
        Some(Range {
            sheet: s,
            r1: r,
            c1: c,
            r2,
            c2,
        })
    }

    /// Valor de uma célula na camada ou na grade (para a reserva da área).
    /// Fórmula sempre ocupa, mesmo vazia.
    fn occupant(&self, book: &Book, (s, r, c): CellId) -> Option<Value> {
        if let Some(v) = self.overlay.get(s).and_then(|o| o.get(&(r, c))) {
            return Some(v.clone());
        }
        let cell = book.cell((s, r, c))?;
        Some(match cell.kind() {
            Kind::Formula => Value::Bool(true),
            _ => book.stored(s, cell),
        })
    }

    /// Escreve na camada se o valor mudou.
    fn put_overlay(&mut self, book: &Book, id: CellId, v: Value) {
        let cur = self.occupant(book, id).unwrap_or(Value::Empty);
        if same_value(&cur, &v) {
            return;
        }
        self.touch(id);
        self.overlay[id.0].insert((id.1, id.2), v);
        self.spill_changed.push(id);
    }

    /// Esvazia a área atual da origem (deixou de derramar ou ficou em
    /// `#SPILL!`).
    fn unspill(&mut self, book: &Book, id: CellId) {
        let Some(old) = self.area(book, id) else {
            return;
        };
        for r in old.r1..=old.r2 {
            for c in old.c1..=old.c2 {
                if (r, c) != (id.1, id.2) {
                    self.put_overlay(book, (id.0, r, c), Value::Empty);
                }
            }
        }
        self.area_delta.insert(id, None);
    }

    /// Primeira célula que impede a área `want` da origem `id` (R6, R8, R9).
    fn obstacle(&self, book: &Book, id: CellId, want: &Range) -> Option<SpillWhy> {
        let mine = self.area(book, id);
        let free = |r: u32, c: u32, v: &Value| {
            (r, c) == (id.1, id.2)
                || matches!(v, Value::Empty)
                || mine.is_some_and(|m| m.contains(id.0, r, c))
        };
        let mut first: Option<(u32, u32)> = None;
        if let Some(grid) = book.grids.get(id.0) {
            let start = grid.rows.partition_point(|x| x.r < want.r1);
            'rows: for row in grid.rows[start..].iter().take_while(|x| x.r <= want.r2) {
                let from = row.cells.partition_point(|c| u32::from(c.col) < want.c1);
                for cell in row.cells[from..]
                    .iter()
                    .take_while(|c| u32::from(c.col) <= want.c2)
                {
                    let col = u32::from(cell.col);
                    let v = self
                        .occupant(book, (id.0, row.r, col))
                        .unwrap_or(Value::Empty);
                    if !free(row.r, col, &v) {
                        first = Some((row.r, col));
                        break 'rows;
                    }
                }
            }
        }
        if let Some(o) = self.overlay.get(id.0) {
            let hit = o
                .range((want.r1, 0)..=(want.r2, u32::MAX))
                .find(|(&(r, c), v)| (want.c1..=want.c2).contains(&c) && !free(r, c, v));
            if let Some((&k, _)) = hit {
                if first.is_none_or(|f| k < f) {
                    first = Some(k);
                }
            }
        }
        if let Some((r, c)) = first {
            return Some(SpillWhy::Cell(r, c));
        }
        let merges = book.merges.get(id.0).copied().unwrap_or(&[]);
        merges
            .iter()
            .filter(|m| m.0 <= want.r2 && m.2 >= want.r1 && m.1 <= want.c2 && m.3 >= want.c1)
            .map(|m| (m.0.max(want.r1), m.1.max(want.c1)))
            .min()
            .map(|(r, c)| SpillWhy::Merge(r, c))
    }

    /// Reserva a área para a matriz e a escreve na camada; sem lugar, a
    /// origem mostra `#SPILL!` (R1, R6–R9).
    fn spill(&mut self, book: &Book, id: CellId, a: &Array) {
        let (s, row, col) = id;
        let (rows, cols) = (a.rows as u64, a.cols as u64);
        let mut want = Range::cell(s, row, col);
        let why = if u64::from(row) + rows - 1 > u64::from(MAX_ROW)
            || u64::from(col) + cols - 1 > u64::from(MAX_COL)
        {
            Some(SpillWhy::Edge)
        } else if rows * cols > MAX_SPILL_CELLS {
            Some(SpillWhy::Size)
        } else {
            want.r2 = row + rows as u32 - 1;
            want.c2 = col + cols as u32 - 1;
            // A fórmula que lê a própria área é circular (como no Excel).
            let reads_itself = self.precedents.get(&id).is_some_and(|p| {
                p.iter().any(|x| {
                    intersects(x, &want)
                        && !(x.r1 == x.r2 && x.c1 == x.c2 && (x.r1, x.c1) == (row, col))
                })
            });
            if reads_itself {
                self.unspill(book, id);
                self.blocked.remove(&id);
                self.circular.insert(id);
                self.values.insert(id, Value::Number(0.0));
                return;
            }
            self.obstacle(book, id, &want)
        };
        if let Some(why) = why {
            self.unspill(book, id);
            self.blocked.insert(id, (want, why));
            self.values.insert(id, Value::Error(ErrorKind::Spill));
            return;
        }
        self.blocked.remove(&id);
        let old = self.area(book, id);
        // Células que saíram da área ficam vazias (R10).
        if let Some(old) = old.filter(|o| *o != want) {
            for r in old.r1..=old.r2 {
                for c in old.c1..=old.c2 {
                    if !want.contains(s, r, c) {
                        self.put_overlay(book, (s, r, c), Value::Empty);
                    }
                }
            }
        }
        for i in 0..a.rows {
            for j in 0..a.cols {
                if (i, j) == (0, 0) {
                    continue;
                }
                let at = (s, row + i as u32, col + j as u32);
                self.put_overlay(book, at, a.get(i, j).clone());
            }
        }
        if old != Some(want) {
            self.area_delta.insert(id, Some(want));
        }
        self.values.insert(id, a.get(0, 0).clone());
    }

    /// Entrega o que o recálculo derramou e limpa a camada.
    pub fn take_spill_writes(&mut self) -> SpillWrites {
        let mut w = SpillWrites::default();
        for (s, o) in self.overlay.iter_mut().enumerate() {
            w.cells.extend(
                std::mem::take(o)
                    .into_iter()
                    .map(|((r, c), v)| ((s, r, c), v)),
            );
        }
        w.areas = self.area_delta.drain().collect();
        w.areas.sort_by_key(|a| a.0);
        w
    }

    /// Valor atual da célula: o calculado pelo Papeo ou o guardado.
    pub fn value(&self, book: &Book, id: CellId) -> Value {
        if let Some(v) = self.values.get(&id) {
            return v.clone();
        }
        if let Some(v) = self.overlay.get(id.0).and_then(|o| o.get(&(id.1, id.2))) {
            return v.clone();
        }
        match book.cell(id) {
            Some(c) => book.stored(id.0, c),
            None => Value::Empty,
        }
    }

    fn now(&self) -> f64 {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64());
        let days = secs / 86_400.0 + f64::from(self.utc_offset_minutes) / 1_440.0;
        // 1970-01-01 é a série 25569 (sistema 1900) ou 24107 (sistema 1904).
        days + if self.date1904 { 24_107.0 } else { 25_569.0 }
    }
}

/// Fórmula dinâmica (derrama): a do Excel 365 ou a digitada no Papeo.
fn is_dynamic(book: &Book, id: CellId) -> bool {
    let Some(grid) = book.grids.get(id.0) else {
        return false;
    };
    grid.cell(id.1, id.2)
        .filter(|c| c.kind() == Kind::Formula)
        .and_then(|c| grid.formulas.get(c.payload as usize))
        .is_some_and(|f| f.kind() == FormulaKind::Dynamic)
}

fn intersects(a: &Range, b: &Range) -> bool {
    a.sheet == b.sheet && a.r1 <= b.r2 && a.r2 >= b.r1 && a.c1 <= b.c2 && a.c2 >= b.c1
}

/// Mesmo valor (número bit a bit).
fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.to_bits() == y.to_bits(),
        _ => a == b,
    }
}

fn sheet_index(book: &Book, name: &str) -> Option<usize> {
    let low = name.to_lowercase();
    book.names.iter().position(|n| n.to_lowercase() == low)
}

#[derive(Default)]
struct Flags {
    volatile: bool,
    dynamic: bool,
    /// Chamadas de `collect` abertas.
    level: u32,
    /// Passou do teto: dependências incompletas, a fórmula não é calculada.
    too_deep: bool,
}

/// Células que estão em ciclo entre as que sobraram da ordem topológica
/// (componentes fortemente conexos com mais de uma célula, ou laço próprio).
fn cycle_members(left: &[CellId], edges: &HashMap<CellId, Vec<CellId>>) -> HashSet<CellId> {
    let set: HashSet<CellId> = left.iter().copied().collect();
    let succ = |n: &CellId| -> Vec<CellId> {
        edges
            .get(n)
            .into_iter()
            .flatten()
            .filter(|t| set.contains(t))
            .copied()
            .collect()
    };
    // Kosaraju, sem recursão.
    let mut seen = HashSet::new();
    let mut order = Vec::with_capacity(left.len());
    for &s in left {
        if !seen.insert(s) {
            continue;
        }
        let mut stack = vec![(s, succ(&s), 0usize)];
        while let Some(top) = stack.last_mut() {
            if top.2 < top.1.len() {
                let n = top.1[top.2];
                top.2 += 1;
                if seen.insert(n) {
                    let ch = succ(&n);
                    stack.push((n, ch, 0));
                }
            } else {
                order.push(top.0);
                stack.pop();
            }
        }
    }
    let mut rev: HashMap<CellId, Vec<CellId>> = HashMap::new();
    for &n in left {
        for t in succ(&n) {
            rev.entry(t).or_default().push(n);
        }
    }
    let mut assigned = HashSet::new();
    let mut out = HashSet::new();
    for &s in order.iter().rev() {
        if !assigned.insert(s) {
            continue;
        }
        let mut comp = vec![s];
        let mut st = vec![s];
        while let Some(n) = st.pop() {
            for &p in rev.get(&n).into_iter().flatten() {
                if assigned.insert(p) {
                    comp.push(p);
                    st.push(p);
                }
            }
        }
        if comp.len() > 1 || succ(&s).contains(&s) {
            out.extend(comp);
        }
    }
    out
}

struct Ctx<'a> {
    book: &'a Book<'a>,
    calc: &'a Calc,
    /// Célula em cálculo.
    me: CellId,
    /// Leu uma fórmula com valor possivelmente velho (R14).
    tainted: StdCell<bool>,
    /// Leu uma célula suja ainda não avaliada neste recálculo.
    waiting: StdCell<bool>,
}

impl Ctx<'_> {
    fn check(&self, id: CellId) {
        if !self.calc.stale.is_empty() && self.calc.stale.contains(&id) {
            self.tainted.set(true);
        }
        if id != self.me && !self.calc.pending.is_empty() && self.calc.pending.contains(&id) {
            self.waiting.set(true);
        }
    }
}

impl Ctx<'_> {
    /// `for_each` com as células derramadas neste recálculo por cima da
    /// grade, na mesma ordem (linha a linha).
    fn for_each_merged(
        &self,
        grid: &Grid,
        r: Range,
        extra: &[((u32, u32), &Value)],
        f: &mut dyn FnMut(u32, u32, Value) -> ControlFlow<()>,
    ) {
        let mut k = 0usize;
        let mut emit = |row: u32, col: u32, v: Value| -> ControlFlow<()> {
            if matches!(v, Value::Empty) {
                return ControlFlow::Continue(());
            }
            f(row, col, v)
        };
        let first = grid.rows.partition_point(|x| x.r < r.r1);
        for row in grid.rows[first..].iter().take_while(|x| x.r <= r.r2) {
            let start = row.cells.partition_point(|c| u32::from(c.col) < r.c1);
            for cell in row.cells[start..]
                .iter()
                .take_while(|c| u32::from(c.col) <= r.c2)
            {
                let at = (row.r, u32::from(cell.col));
                while k < extra.len() && extra[k].0 < at {
                    let ((er, ec), v) = extra[k];
                    k += 1;
                    if emit(er, ec, v.clone()).is_break() {
                        return;
                    }
                }
                let id = (r.sheet, at.0, at.1);
                self.check(id);
                let v = if k < extra.len() && extra[k].0 == at {
                    k += 1;
                    extra[k - 1].1.clone()
                } else {
                    match self.calc.values.get(&id) {
                        Some(v) => v.clone(),
                        None => self.book.stored(r.sheet, cell),
                    }
                };
                if emit(at.0, at.1, v).is_break() {
                    return;
                }
            }
        }
        for &((er, ec), v) in &extra[k..] {
            if emit(er, ec, v.clone()).is_break() {
                return;
            }
        }
    }
}

impl Context for Ctx<'_> {
    fn locale(&self) -> Locale {
        self.calc.locale
    }

    fn sheet_index(&self, name: &str) -> Option<usize> {
        sheet_index(self.book, name)
    }

    fn sheet_count(&self) -> usize {
        self.book.grids.len()
    }

    fn value(&self, sheet: usize, row: u32, col: u32) -> Value {
        self.check((sheet, row, col));
        self.calc.value(self.book, (sheet, row, col))
    }

    fn for_each(&self, r: Range, f: &mut dyn FnMut(u32, u32, Value) -> ControlFlow<()>) {
        let Some(grid) = self.book.grids.get(r.sheet) else {
            return;
        };
        let extra: Vec<((u32, u32), &Value)> = match self.calc.overlay.get(r.sheet) {
            Some(o) if !o.is_empty() => o
                .range((r.r1, 0)..=(r.r2, u32::MAX))
                .filter(|((_, c), _)| (r.c1..=r.c2).contains(c))
                .map(|(k, v)| (*k, v))
                .collect(),
            _ => Vec::new(),
        };
        if !extra.is_empty() {
            self.for_each_merged(grid, r, &extra, f);
            return;
        }
        let first = grid.rows.partition_point(|x| x.r < r.r1);
        for row in grid.rows[first..].iter().take_while(|x| x.r <= r.r2) {
            let start = row.cells.partition_point(|c| u32::from(c.col) < r.c1);
            for cell in row.cells[start..]
                .iter()
                .take_while(|c| u32::from(c.col) <= r.c2)
            {
                let col = u32::from(cell.col);
                self.check((r.sheet, row.r, col));
                let v = match self.calc.values.get(&(r.sheet, row.r, col)) {
                    Some(v) => v.clone(),
                    None => self.book.stored(r.sheet, cell),
                };
                if matches!(v, Value::Empty) {
                    continue;
                }
                if f(row.r, col, v).is_break() {
                    return;
                }
            }
        }
    }

    fn used(&self, sheet: usize) -> Option<Range> {
        self.calc.used.get(sheet).copied().flatten()
    }

    fn spill(&self, sheet: usize, row: u32, col: u32) -> Option<Range> {
        let id = (sheet, row, col);
        self.check(id);
        if let Some(a) = self.calc.area(self.book, id) {
            return Some(a);
        }
        // Fórmula dinâmica com resultado de uma célula: a área é ela mesma.
        (is_dynamic(self.book, id) && !self.calc.blocked.contains_key(&id))
            .then_some(Range::cell(sheet, row, col))
    }

    fn name(&self, name: &str, sheet: usize) -> Option<Rc<Expr>> {
        self.calc.name(name, sheet)
    }

    fn is_formula(&self, sheet: usize, row: u32, col: u32) -> bool {
        self.book
            .cell((sheet, row, col))
            .is_some_and(|c| c.kind() == Kind::Formula)
    }

    fn date1904(&self) -> bool {
        self.calc.date1904
    }

    fn now(&self) -> f64 {
        self.calc.now()
    }

    fn random(&self) -> f64 {
        let mut x = self.calc.seed.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.calc.seed.set(x);
        (x >> 11) as f64 / (1u64 << 53) as f64
    }
}
