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

use std::cell::Cell as StdCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::ControlFlow;
use std::rc::Rc;

use crate::formula::eval::place;
use crate::formula::functions::is_volatile;
use crate::formula::{parse, Context, ErrorKind, Eval, Expr, Locale, Range, Value};
use crate::grid::{Arena, Cell, FormulaKind, Grid, Kind};

/// (aba, linha, coluna).
pub(crate) type CellId = (usize, u32, u32);

/// O que o cálculo enxerga da pasta, emprestado a cada operação.
pub(crate) struct Book<'a> {
    pub names: Vec<&'a str>,
    pub grids: Vec<&'a Grid>,
    pub shared: &'a Arena,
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
            FormulaKind::Normal | FormulaKind::Shared { master: true, .. } => (f.text, row, col),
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

    /// Recalcula o que depende das células mudadas (e as voláteis).
    pub fn recalc(&mut self, book: &Book, changed: &[CellId]) {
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
        let (result, tainted, waiting) = {
            let ctx = Ctx {
                book,
                calc: self,
                me: id,
                tainted: StdCell::new(false),
                waiting: StdCell::new(false),
            };
            let r = Eval::new(&ctx, id.0, id.1, id.2)
                .with_offset(dr, dc)
                .formula(&ast);
            (r, ctx.tainted.get(), ctx.waiting.get())
        };
        if waiting && self.dynamic.contains(&id) {
            return true;
        }
        match result {
            Some(v) if !tainted => {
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

    /// Valor atual da célula: o calculado pelo Papeo ou o guardado.
    pub fn value(&self, book: &Book, id: CellId) -> Value {
        if let Some(v) = self.values.get(&id) {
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
