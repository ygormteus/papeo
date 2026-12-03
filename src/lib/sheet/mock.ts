// Backend de planilhas simulado para `pnpm dev` no navegador (`#sheet`).
// Modelo em memória, só o suficiente para usar a tela: números, textos,
// fórmulas simples (SOMA, MÉDIA, MÁXIMO, MÍNIMO, SE e contas), formatos,
// linhas/colunas, abas e desfazer. Nunca entra no app empacotado.
// `?big` abre uma aba com 100 mil linhas; `?warn` simula avisos de estrutura;
// `?spill` abre matrizes dinâmicas (só `SEQUÊNCIA(linhas;colunas)`, spec 45).

import type { SheetCell, SheetFormatChange, SheetMeta, SheetRange, SheetStyle, SheetView } from "../api";

interface MCell {
  raw: string;
  style: number;
}
type Merge = [number, number, number, number];
interface MSheet {
  name: string;
  cells: Map<number, MCell>;
  colW: Map<number, number>;
  rowH: Map<number, number>;
  merges: Merge[];
  freeze: [number, number] | null;
}

const W = 16384;
const key = (r: number, c: number) => r * W + c;
const unkey = (k: number): [number, number] => [Math.floor(k / W), k % W];
const MAX_ROW = 1_048_575;

function colName(c: number): string {
  let s = "";
  for (let n = c + 1; n > 0; n = Math.floor((n - 1) / 26)) s = String.fromCharCode(65 + ((n - 1) % 26)) + s;
  return s;
}
function colIdx(s: string): number {
  let n = 0;
  for (const ch of s.toUpperCase()) n = n * 26 + ch.charCodeAt(0) - 64;
  return n - 1;
}

const FUNCS: Record<string, string> = {
  SUM: "SUM", SOMA: "SUM", AVERAGE: "AVG", MEDIA: "AVG", MAX: "MAX", MAXIMO: "MAX", MIN: "MIN", MINIMO: "MIN",
  COUNT: "COUNT", "CONT.NUM": "COUNT", IF: "IF", SE: "IF", ABS: "ABS", ROUND: "ROUND", ARRED: "ROUND",
};

export function createSheetMock() {
  const params = new URLSearchParams(location.search);
  const big = params.has("big");
  const lang = (): "pt" | "en" => (document.documentElement.lang === "en" ? "en" : "pt");

  const blank = (name: string): MSheet => ({ name, cells: new Map(), colW: new Map(), rowH: new Map(), merges: [], freeze: null });
  let sheets: MSheet[] = [blank(lang() === "en" ? "Sheet1" : "Planilha1")];
  const styles: SheetStyle[] = [{}];
  let modified = false;
  let title = "Pasta1";
  let path: string | null = null;
  let undoStack: { undo: () => void; redo: () => void }[] = [];
  let redoStack: { undo: () => void; redo: () => void }[] = [];
  let dim: { r: number; c: number } | null = null;

  if (params.has("spill")) {
    const sh = sheets[0];
    const seed: [number, number, string][] = [
      [0, 0, "=SEQUÊNCIA(5;2)"],
      [0, 3, "=SEQUÊNCIA(4)"],
      [2, 3, "ocupada"],
      [0, 5, "=SEQUÊNCIA(3;3)"],
    ];
    for (const [r, c, raw] of seed) sh.cells.set(key(r, c), { raw, style: 0 });
  }

  if (big) {
    const sh = sheets[0];
    sh.name = "Dados";
    const head = styles.push({ b: true, fill: "#e0f2fe" }) - 1;
    ["Nº", "Item", "Valor", "Dobro"].forEach((h, c) => sh.cells.set(key(0, c), { raw: h, style: head }));
    for (let r = 1; r <= 100_000; r++) {
      sh.cells.set(key(r, 0), { raw: String(r), style: 0 });
      sh.cells.set(key(r, 1), { raw: `Item ${r}`, style: 0 });
      sh.cells.set(key(r, 2), { raw: String(r * 1.5), style: 0 });
      sh.cells.set(key(r, 3), { raw: `=A${r + 1}*2`, style: 0 });
    }
    sh.colW.set(1, 18);
    sh.freeze = [1, 0];
    sheets.push(blank("Resumo"));
  }

  // ---- desfazer ----
  type Snap = () => void;
  const takeCells = (sh: MSheet, keys: number[]): Snap => {
    const saved = keys.map((k) => [k, sh.cells.get(k)] as const);
    return () => {
      for (const [k, v] of saved) {
        if (v) sh.cells.set(k, { ...v });
        else sh.cells.delete(k);
      }
    };
  };
  const takeLayout = (sh: MSheet): Snap => {
    const colW = new Map(sh.colW);
    const rowH = new Map(sh.rowH);
    const merges = sh.merges.map((m) => [...m] as Merge);
    const freeze = sh.freeze ? ([...sh.freeze] as [number, number]) : null;
    return () => {
      sh.colW = new Map(colW);
      sh.rowH = new Map(rowH);
      sh.merges = merges.map((m) => [...m] as Merge);
      sh.freeze = freeze ? ([...freeze] as [number, number]) : null;
    };
  };
  const takeSheet = (sh: MSheet): Snap => {
    const cells = new Map([...sh.cells].map(([k, v]) => [k, { ...v }] as const));
    const layout = takeLayout(sh);
    return () => {
      sh.cells = new Map([...cells].map(([k, v]) => [k, { ...v }] as const));
      layout();
    };
  };
  const takeTabs = (): Snap => {
    const list = sheets.slice();
    const names = list.map((s) => s.name);
    return () => {
      sheets = list.slice();
      list.forEach((s, i) => (s.name = names[i]));
    };
  };
  function change(take: () => Snap, mutate: () => void) {
    const before = take();
    mutate();
    const after = take();
    undoStack.push({ undo: before, redo: after });
    if (undoStack.length > 100) undoStack.shift();
    redoStack = [];
    modified = true;
    dim = null;
  }

  // ---- fórmulas ----
  const parseRaw = (raw: string): { f?: string; v: number | string } => {
    if (raw.startsWith("=")) return { f: raw.slice(1), v: 0 };
    const n = raw.trim().replace(lang() === "pt" ? /,/ : /(?!)/, ".");
    if (n !== "" && /^-?\d+(\.\d+)?$/.test(n)) return { v: Number(n) };
    return { v: raw };
  };

  const compile = (f: string): ((V: (r: string) => unknown, R: (r: string) => unknown[], fn: Record<string, unknown>) => unknown) => {
    let js = f.replace(/"[^"]*"|'[^']*'/g, (m) => `\u0001${m}\u0002`);
    const parts = js.split(/(\u0001[^\u0002]*\u0002)/);
    js = parts
      .map((p) => {
        if (p.startsWith("\u0001")) return p.slice(1, -1);
        let q = p;
        q = q.replace(/([A-Za-zÀ-ÿ][A-Za-zÀ-ÿ.]*)\(/g, (_m, name: string) => {
          const norm = name.normalize("NFD").replace(/\p{Diacritic}/gu, "").toUpperCase();
          const target = FUNCS[norm];
          if (!target) throw new Error("#NOME?");
          return `fn.${target}(`;
        });
        q = q.replace(/\$?([A-Z]{1,3})\$?(\d+):\$?([A-Z]{1,3})\$?(\d+)/gi, (_m, a, b, c, d) => `R("${a}${b}:${c}${d}")`);
        q = q.replace(/(?<![\w".:])\$?([A-Z]{1,3})\$?(\d+)(?![\w("])/gi, (_m, a, b) => `V("${a}${b}")`);
        if (lang() === "pt") q = q.replace(/(\d),(\d)/g, "$1.$2");
        q = q.replace(/;/g, ",").replace(/<>/g, "!==").replace(/(?<![<>!=])=(?!=)/g, "===").replace(/\^/g, "**").replace(/&/g, '+""+');
        return q;
      })
      .join("");
    return new Function("V", "R", "fn", `return (${js});`) as never;
  };

  const flat = (args: unknown[]) => args.flat(2).filter((x) => typeof x === "number") as number[];
  const fns = {
    SUM: (...a: unknown[]) => flat(a).reduce((x, y) => x + y, 0),
    AVG: (...a: unknown[]) => {
      const n = flat(a);
      return n.length ? n.reduce((x, y) => x + y, 0) / n.length : "#DIV/0!";
    },
    MAX: (...a: unknown[]) => Math.max(...flat(a), 0),
    MIN: (...a: unknown[]) => Math.min(...flat(a), 0),
    COUNT: (...a: unknown[]) => flat(a).length,
    IF: (c: unknown, a: unknown, b: unknown = false) => (c ? a : b),
    ABS: (x: number) => Math.abs(x),
    ROUND: (x: number, n = 0) => Math.round(x * 10 ** n) / 10 ** n,
  };

  type Val = number | string | boolean;
  let sawCircular = false;
  function evaluate(sh: MSheet, r: number, c: number, stack: Set<number>): { v: Val } {
    const cell = sh.cells.get(key(r, c));
    if (!cell || cell.raw === "") return { v: "" };
    const p = parseRaw(cell.raw);
    if (p.f === undefined) return { v: p.v };
    const k = key(r, c);
    if (stack.has(k)) {
      sawCircular = true;
      return { v: 0 };
    }
    stack.add(k);
    try {
      const refCell = (ref: string): Val => {
        const m = /^([A-Z]+)(\d+)$/i.exec(ref)!;
        const out = evaluate(sh, Number(m[2]) - 1, colIdx(m[1]), stack);
        return out.v === "" ? 0 : out.v;
      };
      const range = (ref: string): Val[] => {
        const [a, b] = ref.split(":");
        const ma = /^([A-Z]+)(\d+)$/i.exec(a)!;
        const mb = /^([A-Z]+)(\d+)$/i.exec(b)!;
        const out: Val[] = [];
        const r1 = Math.min(Number(ma[2]), Number(mb[2])) - 1;
        const r2 = Math.max(Number(ma[2]), Number(mb[2])) - 1;
        const c1 = Math.min(colIdx(ma[1]), colIdx(mb[1]));
        const c2 = Math.max(colIdx(ma[1]), colIdx(mb[1]));
        for (let rr = r1; rr <= Math.min(r2, r1 + 20_000); rr++)
          for (let cc = c1; cc <= c2; cc++) {
            const e = evaluate(sh, rr, cc, stack);
            if (e.v !== "") out.push(e.v);
          }
        return out;
      };
      const v = compile(p.f)(refCell, range, fns) as Val;
      return { v: typeof v === "number" && !Number.isFinite(v) ? "#DIV/0!" : v };
    } catch (e) {
      return { v: e instanceof Error && e.message.startsWith("#") ? e.message : "#ERRO!" };
    } finally {
      stack.delete(k);
    }
  }

  const fmtNumber = (n: number, fmt: string | undefined): string => {
    const loc = lang() === "pt" ? "pt-BR" : "en-US";
    if (!fmt || fmt === "General") return String(Math.round(n * 1e10) / 1e10).replace(".", lang() === "pt" ? "," : ".");
    if (fmt.includes("%")) return `${(n * 100).toLocaleString(loc, { minimumFractionDigits: 2, maximumFractionDigits: 2 })}%`;
    if (/[dy]/i.test(fmt.replace(/"[^"]*"/g, ""))) {
      const d = new Date(Date.UTC(1899, 11, 30) + Math.floor(n) * 86400000);
      const dd = String(d.getUTCDate()).padStart(2, "0");
      const mm = String(d.getUTCMonth() + 1).padStart(2, "0");
      return lang() === "pt" ? `${dd}/${mm}/${d.getUTCFullYear()}` : `${d.getUTCMonth() + 1}/${d.getUTCDate()}/${d.getUTCFullYear()}`;
    }
    if (/[hs]/i.test(fmt)) {
      const secs = Math.round((n - Math.floor(n)) * 86400);
      const p2 = (x: number) => String(x).padStart(2, "0");
      return `${p2(Math.floor(secs / 3600))}:${p2(Math.floor(secs / 60) % 60)}:${p2(secs % 60)}`;
    }
    const num = n.toLocaleString(loc, { minimumFractionDigits: 2, maximumFractionDigits: 2 });
    if (fmt.includes("$")) return lang() === "pt" ? `R$ ${num}` : `$${num}`;
    return num;
  };

  const textOf = (v: Val, style: SheetStyle): string =>
    typeof v === "number" ? fmtNumber(v, style.numFmt) : typeof v === "boolean" ? (v ? "VERDADEIRO" : "FALSO") : v;

  // ---- matrizes dinâmicas (spec 45): só SEQUÊNCIA, para ver a tela ----
  const SEQ = /^=\s*(?:SEQU[EÊ]NCIA|SEQUENCE)\(\s*(\d+)\s*(?:[;,]\s*(\d+)\s*)?\)\s*$/i;
  interface MSpill {
    r: number;
    c: number;
    rows: number;
    cols: number;
    block?: { why: "cell" | "edge"; at?: [number, number] };
  }
  /** Origens em ordem de posição; a primeira fica com a área (R9). */
  function spillsOf(sh: MSheet): MSpill[] {
    const out: MSpill[] = [];
    if (sh.cells.size > 20_000) return out;
    const origins: MSpill[] = [];
    for (const [k, cell] of sh.cells) {
      const m = SEQ.exec(cell.raw);
      if (!m) continue;
      const [r, c] = unkey(k);
      origins.push({ r, c, rows: Math.max(1, Number(m[1])), cols: Math.max(1, Number(m[2] ?? 1)) });
    }
    origins.sort((a, b) => a.r - b.r || a.c - b.c);
    const taken = new Set<number>();
    for (const o of origins) {
      if (o.r + o.rows - 1 > MAX_ROW || o.c + o.cols - 1 >= W) {
        out.push({ ...o, block: { why: "edge" } });
        continue;
      }
      let at: [number, number] | undefined;
      for (let r = o.r; r < o.r + o.rows && !at; r++)
        for (let c = o.c; c < o.c + o.cols; c++) {
          if (r === o.r && c === o.c) continue;
          const k = key(r, c);
          if ((sh.cells.get(k)?.raw ?? "") !== "" || taken.has(k)) {
            at = [r, c];
            break;
          }
        }
      if (at) {
        out.push({ ...o, block: { why: "cell", at } });
        continue;
      }
      for (let r = o.r; r < o.r + o.rows; r++) for (let c = o.c; c < o.c + o.cols; c++) taken.add(key(r, c));
      out.push(o);
    }
    return out;
  }
  /** Origem da área que contém a célula (não a própria origem). */
  function spillOriginOf(sh: MSheet, r: number, c: number): MSpill | undefined {
    return spillsOf(sh).find(
      (o) => !o.block && r >= o.r && r < o.r + o.rows && c >= o.c && c < o.c + o.cols && (r !== o.r || c !== o.c),
    );
  }

  // ---- dimensões ----
  function dimensions() {
    if (dim) return dim;
    let r = 0;
    let c = 0;
    for (const [k, cell] of cur().cells) {
      if (cell.raw === "") continue;
      const [rr, cc] = unkey(k);
      if (rr > r) r = rr;
      if (cc > c) c = cc;
    }
    return (dim = { r, c });
  }

  let activeSheet = 0;
  const cur = () => sheets[activeSheet];
  const sheetAt = (i: number) => {
    const sh = sheets[i];
    if (!sh) throw "outOfRange";
    if (i !== activeSheet) {
      activeSheet = i;
      dim = null;
    }
    return sh;
  };

  function styleWith(base: number, ch: SheetFormatChange): number {
    const s: SheetStyle = { ...styles[base] };
    for (const k of ["b", "i", "u", "s", "wrap"] as const) {
      if (ch[k] !== undefined) {
        if (ch[k]) s[k] = true;
        else delete s[k];
      }
    }
    for (const k of ["color", "fill", "h", "v"] as const) {
      if (ch[k] !== undefined) {
        if (ch[k] === null || (k === "h" && ch[k] === "general")) delete s[k];
        else (s as Record<string, unknown>)[k] = ch[k];
      }
    }
    if (ch.numFmt !== undefined) {
      if (ch.numFmt === "General") delete s.numFmt;
      else s.numFmt = ch.numFmt;
    }
    const json = JSON.stringify(s);
    const found = styles.findIndex((x) => JSON.stringify(x) === json);
    return found >= 0 ? found : styles.push(s) - 1;
  }

  const rect = (range: SheetRange) => ({
    r1: Math.min(range[0], range[2]),
    c1: Math.min(range[1], range[3]),
    r2: Math.max(range[0], range[2]),
    c2: Math.max(range[1], range[3]),
  });

  function keysIn(sh: MSheet, range: SheetRange, existingOnly = false): number[] {
    const a = rect(range);
    const area = (a.r2 - a.r1 + 1) * (a.c2 - a.c1 + 1);
    const out: number[] = [];
    if (existingOnly || area > sh.cells.size) {
      for (const k of sh.cells.keys()) {
        const [r, c] = unkey(k);
        if (r >= a.r1 && r <= a.r2 && c >= a.c1 && c <= a.c2) out.push(k);
      }
      return out;
    }
    for (let r = a.r1; r <= a.r2; r++) for (let c = a.c1; c <= a.c2; c++) out.push(key(r, c));
    return out;
  }

  function setInput(sh: MSheet, r: number, c: number, text: string) {
    if (r < 0 || c < 0 || r > MAX_ROW || c >= W) throw "outOfRange";
    if (text.length > 32767) throw "tooLong";
    if (text.startsWith("=")) {
      try {
        compile(text.slice(1));
      } catch (e) {
        if (!(e instanceof Error && e.message === "#NOME?")) throw "badFormula:1";
      }
    }
    const k = key(r, c);
    const prev = sh.cells.get(k);
    if (text === "") {
      if (prev && prev.style) sh.cells.set(k, { raw: "", style: prev.style });
      else sh.cells.delete(k);
    } else sh.cells.set(k, { raw: text, style: prev?.style ?? 0 });
  }

  function shiftAxis(sh: MSheet, axis: "row" | "col", at: number, n: number, del: boolean) {
    const next = new Map<number, MCell>();
    for (const [k, cell] of sh.cells) {
      let [r, c] = unkey(k);
      const v = axis === "row" ? r : c;
      let nv = v;
      if (del) {
        if (v >= at && v < at + n) continue;
        if (v >= at + n) nv = v - n;
      } else if (v >= at) nv = v + n;
      if (axis === "row") r = nv;
      else c = nv;
      if (r > MAX_ROW || c >= W) continue;
      next.set(key(r, c), cell);
    }
    sh.cells = next;
    const sizes = axis === "row" ? sh.rowH : sh.colW;
    const moved = new Map<number, number>();
    for (const [i, s] of sizes) {
      if (del) {
        if (i >= at && i < at + n) continue;
        moved.set(i >= at + n ? i - n : i, s);
      } else moved.set(i >= at ? i + n : i, s);
    }
    if (axis === "row") sh.rowH = moved;
    else sh.colW = moved;
  }

  const nameOk = (name: string) => {
    if (name === "" || name.length > 31 || /[:\\/?*[\]]/.test(name)) throw "badName";
  };
  const free = (name: string, except = -1) => {
    if (sheets.some((s, i) => i !== except && s.name.toLowerCase() === name.toLowerCase())) throw "nameTaken";
  };

  const meta = (): SheetMeta => ({
    title: `${title}${path ? ".xlsx" : ""}`,
    path,
    modified,
    sheets: sheets.map((s) => s.name),
    canUndo: undoStack.length > 0,
    canRedo: redoStack.length > 0,
    lang: lang(),
  });

  return (cmd: string, a: Record<string, unknown>): unknown => {
    const sheet = a.sheet as number;
    switch (cmd) {
      case "sheet_new":
      case "sheet_open":
        window.open(`${location.pathname}#sheet`, "_blank");
        return undefined;
      case "sheet_meta":
        return meta();
      case "sheet_view": {
        const sh = sheetAt(sheet);
        const [r1, c1, r2, c2] = a.range as SheetRange;
        const used = new Map<number, SheetStyle>();
        const cells: SheetCell[] = [];
        const spills = spillsOf(sh);
        const origins = new Map(spills.map((o) => [key(o.r, o.c), o] as const));
        const spillErr = lang() === "pt" ? "#DESPEJAR!" : "#SPILL!";
        for (const k of keysIn(sh, [r1, c1, r2, c2], (r2 - r1 + 1) * (c2 - c1 + 1) > sh.cells.size)) {
          const cell = sh.cells.get(k);
          if (!cell) continue;
          const [r, c] = unkey(k);
          if (r < r1 || r > r2 || c < c1 || c > c2) continue;
          const st = styles[cell.style] ?? {};
          if (cell.raw === "" && !cell.style) continue;
          sawCircular = false;
          const origin = origins.get(k);
          if (origin) {
            used.set(cell.style, st);
            cells.push({
              r,
              c,
              text: origin.block ? spillErr : "1",
              style: cell.style,
              formula: true,
              ...(origin.block ? { center: true, spill: origin.block } : { num: true }),
            });
            continue;
          }
          const out = cell.raw === "" ? { v: "" as Val } : evaluate(sh, r, c, new Set());
          used.set(cell.style, st);
          cells.push({
            r,
            c,
            text: textOf(out.v, st),
            style: cell.style,
            ...(typeof out.v === "number" ? { num: true } : {}),
            ...(typeof out.v === "boolean" || (typeof out.v === "string" && out.v.startsWith("#")) ? { center: true } : {}),
            ...(cell.raw.startsWith("=") ? { formula: true } : {}),
            ...(sawCircular ? { circular: true } : {}),
            ...(/^=\s*(PROCV|VLOOKUP|FILTRO|FILTER)\(/i.test(cell.raw) ? { uncalc: true } : {}),
          });
        }
        const live = spills.filter(
          (o) => !o.block && o.r <= r2 && o.r + o.rows - 1 >= r1 && o.c <= c2 && o.c + o.cols - 1 >= c1,
        );
        for (const o of live) {
          for (let r = Math.max(r1, o.r); r <= Math.min(r2, o.r + o.rows - 1); r++)
            for (let c = Math.max(c1, o.c); c <= Math.min(c2, o.c + o.cols - 1); c++) {
              if (r === o.r && c === o.c) continue;
              const n = (r - o.r) * o.cols + (c - o.c) + 1;
              cells.push({ r, c, text: String(n), style: sh.cells.get(key(r, c))?.style ?? 0, num: true });
            }
        }
        const view: SheetView = {
          spills: live.map((o) => [o.r, o.c, o.r + o.rows - 1, o.c + o.cols - 1]),
          cells,
          styles: Object.fromEntries(used),
          cols: [...sh.colW].filter(([c]) => c >= c1 && c <= c2).map(([c, w]) => ({ c, w })),
          rows: [...sh.rowH].filter(([r]) => r >= r1 && r <= r2).map(([r, h]) => ({ r, h })),
          merges: sh.merges.filter((m) => m[0] <= r2 && m[2] >= r1 && m[1] <= c2 && m[3] >= c1),
          freeze: sh.freeze,
          defaultColWidth: 8.43,
          defaultRowHeight: 15,
          lastRow: dimensions().r,
          lastCol: dimensions().c,
        };
        return view;
      }
      case "sheet_input": {
        const sh = sheetAt(sheet);
        const o = spillOriginOf(sh, a.r as number, a.c as number);
        return sh.cells.get(o ? key(o.r, o.c) : key(a.r as number, a.c as number))?.raw ?? "";
      }
      case "sheet_set": {
        const sh = sheetAt(sheet);
        const r = a.r as number;
        const c = a.c as number;
        const text = String(a.text);
        // Valida antes de registrar o desfazer.
        if (spillOriginOf(sh, r, c)) throw "blocked.spill";
        setInput(blank("x"), r, c, text);
        change(
          () => takeCells(sh, [key(r, c)]),
          () => setInput(sh, r, c, text),
        );
        return undefined;
      }
      case "sheet_clear": {
        const sh = sheetAt(sheet);
        const keys = keysIn(sh, a.range as SheetRange, true).filter((k) => !spillOriginOf(sh, ...unkey(k)));
        change(
          () => takeCells(sh, keys),
          () => {
            for (const k of keys) {
              const cell = sh.cells.get(k);
              if (cell && cell.style) sh.cells.set(k, { raw: "", style: cell.style });
              else sh.cells.delete(k);
            }
          },
        );
        return undefined;
      }
      case "sheet_format": {
        const sh = sheetAt(sheet);
        const range = a.range as SheetRange;
        const area = (Math.abs(range[2] - range[0]) + 1) * (Math.abs(range[3] - range[1]) + 1);
        if (area > 65_536) throw "tooLarge";
        const keys = keysIn(sh, range);
        change(
          () => takeCells(sh, keys),
          () => {
            for (const k of keys) {
              const cell = sh.cells.get(k) ?? { raw: "", style: 0 };
              sh.cells.set(k, { raw: cell.raw, style: styleWith(cell.style, a.change as SheetFormatChange) });
            }
          },
        );
        return undefined;
      }
      case "sheet_warnings":
        return params.has("warn") ? ["Há uma tabela dinâmica nesta aba que pode ficar desalinhada.", "Um gráfico usa células desta aba."] : [];
      case "sheet_structure": {
        const sh = sheetAt(sheet);
        const op = a.op as string;
        const at = a.at as number;
        const n = a.n as number;
        change(
          () => takeSheet(sh),
          () => shiftAxis(sh, op.endsWith("Rows") ? "row" : "col", at, n, op.startsWith("delete")),
        );
        return undefined;
      }
      case "sheet_col_width": {
        const sh = sheetAt(sheet);
        change(
          () => takeLayout(sh),
          () => {
            for (let c = a.c1 as number; c <= (a.c2 as number); c++) {
              if (a.width == null) sh.colW.delete(c);
              else sh.colW.set(c, a.width as number);
            }
          },
        );
        return undefined;
      }
      case "sheet_row_height": {
        const sh = sheetAt(sheet);
        change(
          () => takeLayout(sh),
          () => {
            if (a.height == null) sh.rowH.delete(a.r as number);
            else sh.rowH.set(a.r as number, a.height as number);
          },
        );
        return undefined;
      }
      case "sheet_freeze": {
        const sh = sheetAt(sheet);
        change(
          () => takeLayout(sh),
          () => {
            sh.freeze = (a.rows as number) > 0 || (a.cols as number) > 0 ? [a.rows as number, a.cols as number] : null;
          },
        );
        return undefined;
      }
      case "sheet_merge": {
        const sh = sheetAt(sheet);
        const g = rect(a.range as SheetRange);
        if (sh.merges.some((m) => m[0] <= g.r2 && m[2] >= g.r1 && m[1] <= g.c2 && m[3] >= g.c1)) throw "blocked.merge";
        const keys = keysIn(sh, a.range as SheetRange, true);
        change(
          () => takeSheet(sh),
          () => {
            for (const k of keys) {
              const [r, c] = unkey(k);
              if (r !== g.r1 || c !== g.c1) sh.cells.delete(k);
            }
            sh.merges.push([g.r1, g.c1, g.r2, g.c2]);
          },
        );
        return undefined;
      }
      case "sheet_unmerge": {
        const sh = sheetAt(sheet);
        const g = rect(a.range as SheetRange);
        change(
          () => takeLayout(sh),
          () => {
            sh.merges = sh.merges.filter((m) => !(m[0] <= g.r2 && m[2] >= g.r1 && m[1] <= g.c2 && m[3] >= g.c1));
          },
        );
        return undefined;
      }
      case "sheet_add_tab": {
        const name = String(a.name);
        nameOk(name);
        free(name);
        change(
          () => takeTabs(),
          () => sheets.push(blank(name)),
        );
        return sheets.length - 1;
      }
      case "sheet_rename_tab": {
        const name = String(a.name);
        nameOk(name);
        free(name, sheet);
        change(
          () => takeTabs(),
          () => (sheets[sheet].name = name),
        );
        return undefined;
      }
      case "sheet_move_tab": {
        change(
          () => takeTabs(),
          () => {
            const [s] = sheets.splice(a.from as number, 1);
            sheets.splice(a.to as number, 0, s);
          },
        );
        return undefined;
      }
      case "sheet_delete_tab": {
        if (sheets.length <= 1) throw "blocked.lastSheet";
        change(
          () => takeTabs(),
          () => sheets.splice(sheet, 1),
        );
        activeSheet = Math.min(activeSheet, sheets.length - 1);
        dim = null;
        return undefined;
      }
      case "sheet_undo":
      case "sheet_redo": {
        const from = cmd === "sheet_undo" ? undoStack : redoStack;
        const item = from.pop();
        if (!item) return false;
        (cmd === "sheet_undo" ? redoStack : undoStack).push(item);
        (cmd === "sheet_undo" ? item.undo : item.redo)();
        activeSheet = Math.min(activeSheet, sheets.length - 1);
        modified = true;
        dim = null;
        return true;
      }
      case "sheet_copy": {
        const sh = sheetAt(sheet);
        const g = rect(a.range as SheetRange);
        const lines: string[] = [];
        const items: { dr: number; dc: number; raw: string; style: number }[] = [];
        for (let r = g.r1; r <= Math.min(g.r2, g.r1 + 20_000); r++) {
          const row: string[] = [];
          for (let c = g.c1; c <= g.c2; c++) {
            const cell = sh.cells.get(key(r, c));
            const out = cell ? evaluate(sh, r, c, new Set()) : { v: "" as Val };
            row.push(textOf(out.v, styles[cell?.style ?? 0] ?? {}));
            if (cell) items.push({ dr: r - g.r1, dc: c - g.c1, raw: cell.raw, style: cell.style });
          }
          lines.push(row.join("\t"));
        }
        return { tsv: lines.join("\n"), data: JSON.stringify({ rows: g.r2 - g.r1 + 1, cols: g.c2 - g.c1 + 1, items }) };
      }
      case "sheet_paste": {
        const sh = sheetAt(sheet);
        const r0 = a.r as number;
        const c0 = a.c as number;
        let rows = 0;
        let cols = 0;
        const put: [number, number, string, number | null][] = [];
        if (a.data) {
          const d = JSON.parse(a.data as string) as { rows: number; cols: number; items: { dr: number; dc: number; raw: string; style: number }[] };
          rows = d.rows;
          cols = d.cols;
          for (const it of d.items) put.push([r0 + it.dr, c0 + it.dc, it.raw, it.style]);
        } else {
          const lines = String(a.tsv).replace(/\r/g, "").replace(/\n$/, "").split("\n");
          rows = lines.length;
          lines.forEach((line, i) =>
            line.split("\t").forEach((text, j) => {
              cols = Math.max(cols, j + 1);
              put.push([r0 + i, c0 + j, text, null]);
            }),
          );
        }
        change(
          () => takeCells(sh, put.map(([r, c]) => key(r, c))),
          () => {
            for (const [r, c, raw, style] of put) {
              setInput(sh, r, c, raw);
              if (style !== null) {
                const cell = sh.cells.get(key(r, c)) ?? { raw: "", style: 0 };
                sh.cells.set(key(r, c), { raw: cell.raw, style });
              }
            }
          },
        );
        return [r0, c0, r0 + rows - 1, c0 + cols - 1];
      }
      case "sheet_save":
      case "sheet_save_as":
        // `?csv#sheet`: documento .csv, para ver o aviso do R26.
        if (!path && new URLSearchParams(location.search).has("csv")) path = `C:\\Users\\voce\\Downloads\\${title}.csv`;
        if (path?.endsWith(".csv") && !a.csvOk) throw "csvConfirm";
        if (!path) {
          path = `C:\\Users\\voce\\Downloads\\${title}.xlsx`;
        }
        modified = false;
        return path;
      case "sheet_close":
        window.close();
        return undefined;
      default:
        return null;
    }
  };
}
