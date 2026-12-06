// Operações de edição sobre o modelo da janela de documento (spec 50
// R4–R9). Puras sobre os dados: mudam o corpo no lugar, marcam o que mudou
// (`dirty`) e devolvem a posição nova; a tela redesenha. Recusas vêm como
// `EditError` com um código (`locked`, `merged`…). `tests/writer-edit.test.mjs`.
import type { Block, Cell, Item, List, Para, Row, Table } from "./model";
import type { ParaFmt, RunFmt } from "./types";

/** Caminho até um parágrafo: `[bloco]` no corpo, `[bloco, linha, célula,
 *  bloco…]` dentro de tabelas. */
export type Path = number[];
export interface Pos {
  path: Path;
  /** Posição no parágrafo, em unidades de `itemLen`. */
  off: number;
}

export class EditError extends Error {
  readonly code: string;
  constructor(code: string) {
    super(code);
    this.code = code;
  }
}

/** Guardado só para não sumir ao gravar (`w:pgNum`...): não aparece. */
export const hiddenItem = (it: Item) => it.t === "keep" && it.item.t === "kept" && it.item.kind.startsWith("hidden:");

/** Marcador, âncora de comentário e item oculto não ocupam lugar (e
 *  sobrevivem a apagar o trecho em volta); o resto ocupa o próprio texto
 *  ou 1 (tabulação, quebra, imagem, travado, nota). */
export function itemLen(it: Item): number {
  if (it.t === "text") return it.text.length;
  if (it.t === "keep" && (it.item.t === "mark" || it.item.t === "comment")) return 0;
  if (hiddenItem(it)) return 0;
  return 1;
}

export const paraLen = (p: Para) => p.items.reduce((n, it) => n + itemLen(it), 0);

/** Lista de blocos que contém o parágrafo do caminho, e o índice nela. */
export function container(body: Block[], path: Path): { list: Block[]; index: number } {
  let list = body;
  for (let i = 0; i + 1 < path.length; i += 3) {
    const t = list[path[i]];
    // Só tabelas têm parágrafos editáveis dentro (bloco travado não).
    if (t?.t === "table") list = t.rows[path[i + 1]]?.cells[path[i + 2]]?.blocks ?? [];
    else throw new EditError("badPath");
  }
  return { list, index: path[path.length - 1] };
}

export function paraAt(body: Block[], path: Path): Para | null {
  const { list, index } = container(body, path);
  const b = list[index];
  return b?.t === "p" ? b : null;
}

const parentPath = (path: Path) => path.slice(0, -1);
const samePrefix = (a: Path, b: Path) => a.length === b.length && a.slice(0, -1).every((x, i) => x === b[i]);

/** Marca os contêineres (tabela, linha, célula) do caminho como mudados. */
export function touch(body: Block[], path: Path) {
  let list = body;
  for (let i = 0; i + 1 < path.length; i += 3) {
    const t = list[path[i]];
    if (t?.t !== "table") return;
    t.dirty = true;
    const row = t.rows[path[i + 1]];
    row.dirty = true;
    const cell = row.cells[path[i + 2]];
    cell.dirty = true;
    list = cell.blocks;
  }
}

function editable(body: Block[], path: Path): Para {
  const p = paraAt(body, path);
  if (!p) throw new EditError("badPath");
  if (p.lock) throw new EditError("locked");
  return p;
}

function changed(body: Block[], path: Path, p: Para) {
  p.dirty = true;
  touch(body, path);
}

const sameFmt = (a: RunFmt, b: RunFmt) => {
  const ka = Object.keys(a).filter((k) => a[k as keyof RunFmt] !== undefined && a[k as keyof RunFmt] !== false);
  const kb = Object.keys(b).filter((k) => b[k as keyof RunFmt] !== undefined && b[k as keyof RunFmt] !== false);
  return ka.length === kb.length && ka.every((k) => a[k as keyof RunFmt] === b[k as keyof RunFmt]);
};

/** Divide o item de texto em `off` para que haja uma fronteira ali;
 *  devolve o índice do item que começa em `off`. */
function splitAt(p: Para, off: number): number {
  let at = 0;
  for (let i = 0; i < p.items.length; i++) {
    const it = p.items[i];
    const len = itemLen(it);
    if (off === at) return i;
    if (off < at + len) {
      if (it.t !== "text") return i + 1;
      const k = off - at;
      p.items.splice(i, 1, { ...it, text: it.text.slice(0, k) }, { ...it, text: it.text.slice(k) });
      return i + 1;
    }
    at += len;
  }
  return p.items.length;
}

/** Formatação para texto digitado em `off`: a do texto antes (ou depois). */
export function fmtAt(p: Para, off: number): RunFmt {
  let at = 0;
  let last: RunFmt | undefined;
  for (const it of p.items) {
    const len = itemLen(it);
    if ((it.t === "text" || it.t === "tab") && at < off) last = it.f;
    if (at >= off && (it.t === "text" || it.t === "tab")) return last ?? it.f;
    at += len;
  }
  return last ?? p.mark;
}

/** Junta trechos vizinhos iguais (mesma formatação, link e origem). */
function normalize(p: Para) {
  const out: Item[] = [];
  for (const it of p.items) {
    if (it.t === "text" && !it.text && !it.rev) continue;
    const prev = out[out.length - 1];
    if (
      it.t === "text" &&
      prev?.t === "text" &&
      !prev.rev &&
      !it.rev &&
      prev.link === it.link &&
      !!prev.auto === !!it.auto &&
      sameSrc(prev.from, it.from) &&
      sameFmt(prev.f, it.f)
    ) {
      out[out.length - 1] = { ...prev, text: prev.text + it.text };
    } else out.push(it);
  }
  p.items = out;
}

const sameSrc = (a?: [number, number], b?: [number, number]) => (a && b ? a[0] === b[0] && a[1] === b[1] : a === b);

/** Digitar (R4): o texto entra com a formatação de `fmt` ou a do lugar. */
export function insertText(body: Block[], pos: Pos, text: string, fmt?: RunFmt): Pos {
  if (!text) return pos;
  const p = editable(body, pos.path);
  const want = fmt ?? fmtAt(p, pos.off);
  // Dentro de um trecho com a mesma formatação: entra nele (mantém a origem).
  let at = 0;
  for (const it of p.items) {
    const len = itemLen(it);
    if (it.t === "text" && !it.rev && pos.off > at && pos.off <= at + len && sameFmt(it.f, want)) {
      // No fim de um link, o texto novo não entra no link.
      if (!(it.link !== undefined && pos.off === at + len)) {
        const k = pos.off - at;
        it.text = it.text.slice(0, k) + text + it.text.slice(k);
        changed(body, pos.path, p);
        return { path: pos.path, off: pos.off + text.length };
      }
    }
    at += len;
  }
  const i = splitAt(p, pos.off);
  p.items.splice(i, 0, { t: "text", text, f: want });
  normalize(p);
  changed(body, pos.path, p);
  return { path: pos.path, off: pos.off + text.length };
}

/** Item que não é texto (tabulação, quebra, imagem) na posição. */
export function insertItem(body: Block[], pos: Pos, item: Item): Pos {
  const p = editable(body, pos.path);
  const i = splitAt(p, pos.off);
  p.items.splice(i, 0, item);
  changed(body, pos.path, p);
  return { path: pos.path, off: pos.off + itemLen(item) };
}

/** Tira `[s, e)` do parágrafo. Marcadores e âncoras ficam (R11); travados
 *  inteiros dentro do trecho saem (R12). */
function cut(p: Para, s: number, e: number): Item[] {
  if (e <= s) return [];
  const a = splitAt(p, s);
  const b = splitAt(p, e);
  const removed: Item[] = [];
  const kept: Item[] = [];
  for (const it of p.items.slice(a, b)) (itemLen(it) === 0 ? kept : removed).push(it);
  p.items.splice(a, b - a, ...kept);
  normalize(p);
  return removed;
}

export function comparePos(a: Pos, b: Pos): number {
  const n = Math.min(a.path.length, b.path.length);
  for (let i = 0; i < n; i++) if (a.path[i] !== b.path[i]) return a.path[i] - b.path[i];
  if (a.path.length !== b.path.length) return a.path.length - b.path.length;
  return a.off - b.off;
}

/** Apagar a seleção (R4). Entre parágrafos do mesmo contêiner, junta o
 *  primeiro com o último e tira os blocos do meio (tabelas e travados
 *  inteiros também). Seleção que entra numa tabela pela metade: recusa
 *  (`crossTable`). */
export function deleteRange(body: Block[], a: Pos, b: Pos): Pos {
  if (comparePos(a, b) > 0) [a, b] = [b, a];
  if (!samePrefix(a.path, b.path)) throw new EditError("crossTable");
  const first = editable(body, a.path);
  if (a.path.at(-1) === b.path.at(-1)) {
    cut(first, a.off, b.off);
    changed(body, a.path, first);
    return a;
  }
  const last = editable(body, b.path);
  const { list } = container(body, a.path);
  const i = a.path.at(-1)!;
  const j = b.path.at(-1)!;
  // A quebra de seção mora nas propriedades do original e o backend a põe
  // na última parte de cada original (as partes de um dividido ficam
  // juntas). Vale o que o arquivo vai ter: a do original do primeiro, se
  // ele continua o último com essa origem; senão a do último parágrafo, e
  // aí o junto passa a vir dele (com a formatação do primeiro inteira).
  const old = first.from;
  const oldHad = old !== undefined && list.some((x) => x.t === "p" && x.from === old && x.section);
  cut(first, a.off, paraLen(first));
  cut(last, 0, b.off);
  first.items.push(...last.items);
  list.splice(i + 1, j - i);
  const twins = old !== undefined && list.some((x) => x !== first && x.t === "p" && x.from === old);
  if (last.section && last.from !== old && !(oldHad && twins)) {
    first.from = last.from;
    first.fmtSet = true;
    first.section = true;
  } else {
    // Continua do mesmo original: é a última parte dele (as do meio saíram).
    first.section = oldHad || (last.section && last.from === old);
  }
  normalize(first);
  changed(body, a.path, first);
  return a;
}

/** Enter (R4): divide o parágrafo. As duas partes vêm do mesmo original
 *  (a abertura fica na primeira, a quebra de seção na última). No fim de
 *  um título, o parágrafo novo leva o estilo seguinte (`next`). Enter num
 *  item de lista vazio tira a lista. */
export function splitPara(body: Block[], pos: Pos, next?: (p: Para) => Pick<Para, "style" | "fmt" | "mark"> | null): Pos {
  const p = editable(body, pos.path);
  if (p.list && paraLen(p) === 0) {
    removeList(p);
    changed(body, pos.path, p);
    return pos;
  }
  const i = splitAt(p, pos.off);
  const tail = p.items.splice(i);
  const second: Para = { ...p, items: tail, dirty: true, list: p.list && { ...p.list } };
  p.section = false;
  if (pos.off >= paraLen(p) && !tail.some((it) => itemLen(it) > 0)) {
    const n = next?.(p);
    if (n) {
      Object.assign(second, n);
      second.fmtSet = false;
      second.list = undefined;
    }
  }
  const { list } = container(body, pos.path);
  list.splice(pos.path.at(-1)! + 1, 0, second);
  changed(body, pos.path, p);
  const path = [...parentPath(pos.path), pos.path.at(-1)! + 1];
  return { path, off: 0 };
}

/** Backspace no começo do parágrafo: junta com o anterior (se for
 *  parágrafo; tabela ou travado antes: nada). */
export function joinBackward(body: Block[], pos: Pos): Pos | null {
  const i = pos.path.at(-1)!;
  if (i === 0) return null;
  const { list } = container(body, pos.path);
  const prev = list[i - 1];
  if (prev.t !== "p") return null;
  const prevPath = [...parentPath(pos.path), i - 1];
  const at = { path: prevPath, off: paraLen(prev) };
  return deleteRange(body, at, { path: pos.path, off: 0 });
}

/** Delete no fim do parágrafo: junta com o seguinte. */
export function joinForward(body: Block[], pos: Pos): Pos | null {
  const i = pos.path.at(-1)!;
  const { list } = container(body, pos.path);
  const next = list[i + 1];
  if (next?.t !== "p") return null;
  return deleteRange(body, pos, { path: [...parentPath(pos.path), i + 1], off: 0 });
}

/** Parágrafos do trecho `a`–`b` (no mesmo contêiner), com o caminho. */
export function parasIn(body: Block[], a: Pos, b: Pos): { path: Path; p: Para }[] {
  if (comparePos(a, b) > 0) [a, b] = [b, a];
  if (!samePrefix(a.path, b.path)) return [{ path: a.path, p: paraAt(body, a.path)! }].filter((x) => x.p);
  const { list } = container(body, a.path);
  const out: { path: Path; p: Para }[] = [];
  for (let i = a.path.at(-1)!; i <= b.path.at(-1)!; i++) {
    const p = list[i];
    if (p?.t === "p") out.push({ path: [...parentPath(a.path), i], p });
  }
  return out;
}

/** Formatação de trecho (R5) no intervalo; `null` em `change` tira a
 *  propriedade. Parágrafos travados ficam como estão. */
export function formatRange(body: Block[], a: Pos, b: Pos, change: Partial<Record<keyof RunFmt, unknown>>) {
  if (comparePos(a, b) > 0) [a, b] = [b, a];
  for (const { path, p } of parasIn(body, a, b)) {
    if (p.lock) continue;
    const s = comparePos({ path, off: 0 }, a) < 0 ? a.off : 0;
    const e = comparePos({ path, off: Infinity }, b) > 0 ? b.off : paraLen(p);
    if (e <= s) continue;
    const i = splitAt(p, s);
    const j = splitAt(p, e);
    for (let k = i; k < j; k++) {
      const it = p.items[k];
      if (it.t === "text" || it.t === "tab") {
        it.f = withChange(it.f, change);
        it.auto = false;
      }
    }
    normalize(p);
    changed(body, path, p);
  }
}

export function withChange(f: RunFmt, change: Partial<Record<keyof RunFmt, unknown>>): RunFmt {
  const out: RunFmt = { ...f };
  for (const [k, v] of Object.entries(change)) {
    if (v === null || v === undefined || v === false) delete (out as Record<string, unknown>)[k];
    else (out as Record<string, unknown>)[k] = v;
  }
  return out;
}

/** "Limpar formatação" (R5): o trecho volta ao do estilo do parágrafo, sem
 *  formatação direta (vai sem `rPr`). */
export function clearFormat(body: Block[], a: Pos, b: Pos, base: (p: Para) => RunFmt) {
  if (comparePos(a, b) > 0) [a, b] = [b, a];
  for (const { path, p } of parasIn(body, a, b)) {
    if (p.lock) continue;
    const s = comparePos({ path, off: 0 }, a) < 0 ? a.off : 0;
    const e = comparePos({ path, off: Infinity }, b) > 0 ? b.off : paraLen(p);
    const i = splitAt(p, s);
    const j = splitAt(p, e);
    const f = base(p);
    for (let k = i; k < j; k++) {
      const it = p.items[k];
      if (it.t === "text" || it.t === "tab") {
        it.f = f;
        it.auto = true;
        it.from = undefined;
      }
    }
    normalize(p);
    changed(body, path, p);
  }
}

/** Formatação de parágrafo (R6): alinhamento, recuo, espaçamento. */
export function formatParas(body: Block[], a: Pos, b: Pos, change: (f: ParaFmt) => Partial<ParaFmt>) {
  for (const { path, p } of parasIn(body, a, b)) {
    if (p.lock) continue;
    p.fmt = { ...p.fmt, ...change(p.fmt) };
    p.fmtSet = true;
    changed(body, path, p);
  }
}

/** Estilo de parágrafo (R6): a formatação passa a ser a do estilo; trechos
 *  sem formatação direta (iguais à base do estilo antigo) ficam sem ela. */
export function setStyle(
  body: Block[],
  a: Pos,
  b: Pos,
  style: string | undefined,
  look: (style: string | undefined) => { fmt: ParaFmt; run: RunFmt },
) {
  for (const { path, p } of parasIn(body, a, b)) {
    if (p.lock) continue;
    const old = look(p.style);
    const neu = look(style);
    for (const it of p.items) {
      if ((it.t === "text" || it.t === "tab") && (it.auto || sameFmt(it.f, old.run))) {
        it.f = neu.run;
        it.auto = true;
        it.from = undefined;
      }
    }
    p.style = style;
    p.fmt = p.list ? { ...neu.fmt, indLeft: p.fmt.indLeft, indFirst: p.fmt.indFirst } : neu.fmt;
    p.mark = neu.run;
    p.fmtSet = false;
    normalize(p);
    changed(body, path, p);
  }
}

// ---- listas (R6) ----

const BULLETS = ["•", "o", "▪"];

function removeList(p: Para) {
  if (!p.list) return;
  p.fmt = { ...p.fmt, indLeft: Math.max(0, p.fmt.indLeft - 720 * (p.list.level + 1)), indFirst: 0 };
  p.list = undefined;
}

/** Liga ou desliga a lista nos parágrafos. Todos já na lista do mesmo
 *  tipo: tira. Senão, entram numa lista nova (ou na do parágrafo anterior
 *  do mesmo tipo, que continua). */
export function toggleList(body: Block[], a: Pos, b: Pos, bullet: boolean, newKey: () => number) {
  const paras = parasIn(body, a, b).filter((x) => !x.p.lock);
  if (!paras.length) return;
  if (paras.every((x) => x.p.list && x.p.list.bullet === bullet)) {
    for (const { path, p } of paras) {
      removeList(p);
      changed(body, path, p);
    }
    renumber(body);
    return;
  }
  // Continua a lista do parágrafo logo antes, se for do mesmo tipo.
  const { list } = container(body, paras[0].path);
  const before = list[paras[0].path.at(-1)! - 1];
  const base: List =
    before?.t === "p" && before.list && before.list.bullet === bullet
      ? { ...before.list, level: 0 }
      : { key: newKey(), level: 0, bullet, label: "", f: paras[0].p.mark };
  for (const { path, p } of paras) {
    const level = p.list?.level ?? 0;
    if (!p.list) p.fmt = { ...p.fmt, indLeft: p.fmt.indLeft + 720, indFirst: -360 };
    p.list = { ...base, level, f: p.mark };
    p.fmtSet = true;
    changed(body, path, p);
  }
  renumber(body);
}

/** Sobe ou desce de nível (Tab, Shift+Tab num item de lista). */
export function shiftLevel(body: Block[], a: Pos, b: Pos, delta: 1 | -1): boolean {
  let any = false;
  for (const { path, p } of parasIn(body, a, b)) {
    if (p.lock || !p.list) continue;
    const level = Math.min(8, Math.max(0, p.list.level + delta));
    if (level === p.list.level) continue;
    p.fmt = { ...p.fmt, indLeft: Math.max(0, p.fmt.indLeft + 360 * (level - p.list.level)) };
    p.list = { ...p.list, level };
    p.fmtSet = true;
    changed(body, path, p);
    any = true;
  }
  if (any) renumber(body);
  return any;
}

const ROMAN: [number, string][] = [[1000, "m"], [900, "cm"], [500, "d"], [400, "cd"], [100, "c"], [90, "xc"], [50, "l"], [40, "xl"], [10, "x"], [9, "ix"], [5, "v"], [4, "iv"], [1, "i"]];
const roman = (n: number) => ROMAN.reduce((s, [v, r]) => { while (n >= v) { s += r; n -= v; } return s; }, "");
const alpha = (n: number) => { let s = ""; while (n > 0) { n--; s = String.fromCharCode(97 + (n % 26)) + s; n = Math.floor(n / 26); } return s; };

/** Rótulos das listas como a tela os mostra. Listas novas: números por
 *  nível (1., a., i.) ou marcadores. Listas do arquivo: a numeração do
 *  arquivo é mantida e só os itens que entraram nela (sem rótulo) ou
 *  mudaram de lugar ganham o número seguinte ao do item anterior quando o
 *  rótulo é um número. */
export function renumber(body: Block[]) {
  const counters = new Map<string, number[]>();
  for (const p of allParas(body)) {
    const l = p.list;
    if (!l) continue;
    const id = l.key !== undefined ? `k${l.key}` : `n${l.numId}`;
    const c = counters.get(id) ?? [];
    counters.set(id, c);
    c.length = l.level + 1;
    if (l.key !== undefined) {
      c[l.level] = (c[l.level] ?? 0) + 1;
      const n = c[l.level];
      l.label = l.bullet ? BULLETS[l.level % 3] : `${[String(n), alpha(n), roman(n)][l.level % 3]}.`;
      continue;
    }
    const m = /^(\D*)(\d+)(\D*)$/.exec(l.label);
    const prev = c[l.level];
    if (m && prev !== undefined) {
      const n = prev + 1;
      l.label = `${m[1]}${n}${m[3]}`;
      c[l.level] = n;
    } else if (m) c[l.level] = Number(m[2]);
    else if (!l.label && prev !== undefined) l.label = `${prev + 1}.`;
  }
}

/** Renumera depois de uma operação que pode ter mudado a ordem das listas
 *  (Enter, apagar, colar…); devolve os blocos de cima cujo rótulo mudou. */
export function renumberChanged(body: Block[]): Block[] {
  const before = new Map<Para, string>();
  for (const p of allParas(body)) if (p.list) before.set(p, p.list.label);
  if (!before.size) return [];
  renumber(body);
  return body.filter((b) => {
    for (const p of allParas([b])) if (p.list && before.get(p) !== p.list.label) return true;
    return false;
  });
}

function* allParas(blocks: Block[]): Generator<Para> {
  for (const b of blocks) {
    if (b.t === "p") yield b;
    else if (b.t === "table") for (const r of b.rows) for (const c of r.cells) yield* allParas(c.blocks);
    else yield* allParas(b.blocks);
  }
}

// ---- tabelas (R7, R8) ----

const emptyPara = (look: { fmt: ParaFmt; run: RunFmt }): Para => ({
  t: "p",
  fmt: { ...look.fmt },
  mark: look.run,
  items: [],
  section: false,
  dirty: true,
});

/** Insere uma tabela `rows`×`cols` depois do parágrafo, com colunas
 *  iguais na largura `width` (twips). Um parágrafo vazio vem depois se a
 *  tabela ficaria por último. Devolve o caminho da primeira célula. */
export function insertTable(body: Block[], at: Path, rows: number, cols: number, width: number, look: { fmt: ParaFmt; run: RunFmt }): Pos {
  rows = Math.min(Math.max(rows, 1), 100);
  cols = Math.min(Math.max(cols, 1), 63);
  const w = Math.max(Math.floor(width / cols), 200);
  const border = { style: "single", size: 4 };
  const cellLook = { fmt: { ...look.fmt, after: 0, before: 0, indLeft: 0, indRight: 0, indFirst: 0 }, run: look.run };
  const table: Table = {
    t: "table",
    grid: Array(cols).fill(w),
    borders: { top: border, left: border, bottom: border, right: border, insideH: border, insideV: border },
    align: 0,
    indent: 0,
    dirty: true,
    rows: Array.from({ length: rows }, (): Row => ({
      header: false,
      gridBefore: 0,
      dirty: true,
      cells: Array.from({ length: cols }, (): Cell => ({
        span: 1,
        vMerge: 0,
        rowSpan: 1,
        width: w,
        borders: {},
        vAlign: 0,
        blocks: [emptyPara(cellLook)],
        dirty: true,
      })),
    })),
  };
  const { list, index } = container(body, at);
  list.splice(index + 1, 0, table);
  if (index + 2 >= list.length) list.splice(index + 2, 0, emptyPara(look));
  touch(body, at);
  return { path: [...parentPath(at), index + 1, 0, 0, 0], off: 0 };
}

/** Tabela e célula do caminho de um parágrafo dentro dela. */
export function tableOf(body: Block[], path: Path): { table: Table; tablePath: Path; r: number; c: number } | null {
  if (path.length < 4) return null;
  const tablePath = path.slice(0, -3);
  const { list, index } = container(body, tablePath);
  const table = list[index];
  if (table?.t !== "table") return null;
  return { table, tablePath, r: path.at(-3)!, c: path.at(-2)! };
}

/** Coluna da grade onde a célula `c` da linha começa. */
const gridCol = (row: Row, c: number) => row.gridBefore + row.cells.slice(0, c).reduce((n, x) => n + x.span, 0);

/** Célula que cobre a coluna `g` da grade na linha (ou -1). */
function cellAt(row: Row, g: number): number {
  let at = row.gridBefore;
  if (g < at) return -1;
  for (let i = 0; i < row.cells.length; i++) {
    if (g < at + row.cells[i].span) return i;
    at += row.cells[i].span;
  }
  return -1;
}

function markTable(body: Block[], tablePath: Path, t: Table) {
  t.dirty = true;
  touch(body, tablePath);
}

/** Linha nova acima ou abaixo da linha `r` (R7); recusa se cortar uma
 *  mescla vertical (R8). */
export function insertRow(body: Block[], path: Path, below: boolean, look: { fmt: ParaFmt; run: RunFmt }) {
  const at = tableOf(body, path);
  if (!at) return;
  const { table: t, r } = at;
  if (t.lock) throw new EditError("locked");
  const ref = t.rows[r];
  // A linha que fica logo depois da nova não pode continuar uma mescla.
  const after = t.rows[below ? r + 1 : r];
  if (after && after.cells.some((c) => c.vMerge === 2)) throw new EditError("merged");
  const row: Row = {
    src: undefined,
    like: ref.src,
    header: false,
    gridBefore: ref.gridBefore,
    dirty: true,
    cells: ref.cells.map((c) => ({
      like: c.src,
      span: c.span,
      vMerge: 0,
      rowSpan: 1,
      width: c.width,
      shading: c.shading,
      borders: c.borders,
      vAlign: c.vAlign,
      blocks: [emptyPara({ fmt: firstPara(c)?.fmt ?? look.fmt, run: firstPara(c)?.mark ?? look.run })],
      dirty: true,
    })),
  };
  t.rows.splice(below ? r + 1 : r, 0, row);
  markTable(body, at.tablePath, t);
}

const firstPara = (c: Cell) => c.blocks.find((b): b is Para => b.t === "p");

/** Exclui a linha `r`; recusa com mescla vertical (R8). Última linha:
 *  exclui a tabela. */
export function deleteRow(body: Block[], path: Path): "row" | "table" {
  const at = tableOf(body, path);
  if (!at) return "row";
  const { table: t, r } = at;
  if (t.lock) throw new EditError("locked");
  if (t.rows.length === 1) {
    deleteTable(body, path);
    return "table";
  }
  if (t.rows[r].cells.some((c) => c.vMerge !== 0)) throw new EditError("merged");
  t.rows.splice(r, 1);
  markTable(body, at.tablePath, t);
  return "row";
}

/** Coluna nova à esquerda ou à direita da célula (R7): a coluna da grade
 *  se divide em duas (a tabela não muda de largura). Recusa se cortar uma
 *  célula mesclada na horizontal ou com recuo de grade (R8). */
export function insertCol(body: Block[], path: Path, right: boolean, look: { fmt: ParaFmt; run: RunFmt }) {
  const at = tableOf(body, path);
  if (!at) return;
  const { table: t, r, c } = at;
  if (t.lock) throw new EditError("locked");
  const ref = t.rows[r].cells[c];
  const g = gridCol(t.rows[r], c) + (right ? ref.span - 1 : 0);
  // Célula de cada linha na coluna `g`, achada antes de mexer na grade.
  const cols = t.rows.map((row) => {
    if (row.gridBefore > g) throw new EditError("merged");
    const k = cellAt(row, g);
    if (k < 0) return k;
    const start = gridCol(row, k);
    // A coluna nova encosta na borda da célula do lado escolhido.
    const edge = right ? start + row.cells[k].span - 1 === g : start === g;
    if (!edge) throw new EditError("merged");
    return k;
  });
  const w = t.grid[g];
  const half = Math.max(Math.floor(w / 2), 100);
  t.grid.splice(g + (right ? 1 : 0), 0, half);
  t.grid[right ? g : g + 1] = Math.max(w - half, 100);
  t.rows.forEach((row, ri) => {
    const k = cols[ri];
    if (k < 0) return;
    const cell = row.cells[k];
    const neu: Cell = {
      like: cell.src,
      span: 1,
      vMerge: 0,
      rowSpan: 1,
      width: half,
      shading: cell.shading,
      borders: cell.borders,
      vAlign: cell.vAlign,
      blocks: [emptyPara({ fmt: firstPara(cell)?.fmt ?? look.fmt, run: firstPara(cell)?.mark ?? look.run })],
      dirty: true,
    };
    if (cell.width !== undefined) cell.width = Math.max(cell.width - half, 100);
    cell.dirty = true;
    row.cells.splice(right ? k + 1 : k, 0, neu);
    row.dirty = true;
  });
  markTable(body, at.tablePath, t);
}

/** Exclui a coluna da célula (R7); recusa se uma célula da coluna for
 *  mesclada na horizontal (R8). Última coluna: exclui a tabela. */
export function deleteCol(body: Block[], path: Path): "col" | "table" {
  const at = tableOf(body, path);
  if (!at) return "col";
  const { table: t, r, c } = at;
  if (t.lock) throw new EditError("locked");
  if (t.grid.length === 1) {
    deleteTable(body, path);
    return "table";
  }
  const g = gridCol(t.rows[r], c);
  if (t.rows[r].cells[c].span > 1) throw new EditError("merged");
  for (const row of t.rows) {
    if (row.gridBefore > g) throw new EditError("merged");
    const k = cellAt(row, g);
    if (k >= 0 && row.cells[k].span > 1) throw new EditError("merged");
  }
  t.grid.splice(g, 1);
  for (const row of t.rows) {
    const k = cellAt(row, g);
    if (k < 0) continue;
    row.cells.splice(k, 1);
    row.dirty = true;
  }
  t.rows = t.rows.filter((row) => row.cells.length > 0);
  markTable(body, at.tablePath, t);
  return "col";
}

/** Exclui a tabela do parágrafo; devolve a posição logo depois. */
export function deleteTable(body: Block[], path: Path): Pos {
  const at = tableOf(body, path);
  if (!at) return { path, off: 0 };
  const { list, index } = container(body, at.tablePath);
  list.splice(index, 1);
  touch(body, at.tablePath);
  // Fica um parágrafo no lugar se a lista esvaziar ou se não houver um depois.
  if (!list[index] || list[index].t !== "p") {
    const near = list[index - 1]?.t === "p" ? (list[index - 1] as Para) : undefined;
    list.splice(index, 0, emptyPara({ fmt: near?.fmt ?? defaultFmt(), run: near?.mark ?? {} }));
  }
  return { path: [...at.tablePath], off: 0 };
}

export const defaultFmt = (): ParaFmt => ({
  align: 0,
  indLeft: 0,
  indRight: 0,
  indFirst: 0,
  before: 0,
  after: 0,
  line: null,
  keepNext: false,
  keepLines: false,
  pageBreakBefore: false,
  widowControl: true,
  outline: null,
  shading: null,
  bidi: false,
});

// ---- localizar e substituir (R10) ----

export interface Hit {
  path: Path;
  start: number;
  end: number;
}

/** Texto do parágrafo nas unidades de `itemLen` (o que não é texto vira
 *  um caractere que não casa com nada). */
export function flatText(p: Para): string {
  let s = "";
  for (const it of p.items) {
    if (it.t === "text") s += it.text;
    else if (itemLen(it) === 1) s += it.t === "tab" ? "\t" : "￼";
  }
  return s;
}

function* parasWithPath(blocks: Block[], prefix: Path = []): Generator<{ path: Path; p: Para }> {
  for (let i = 0; i < blocks.length; i++) {
    const b = blocks[i];
    if (b.t === "p") yield { path: [...prefix, i], p: b };
    else if (b.t === "table")
      for (let r = 0; r < b.rows.length; r++)
        for (let c = 0; c < b.rows[r].cells.length; c++) yield* parasWithPath(b.rows[r].cells[c].blocks, [...prefix, i, r, c]);
  }
}

const escapeRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** Todas as ocorrências (R10), no máximo `limit`. */
export function findAll(body: Block[], query: string, opts: { matchCase: boolean; wholeWord: boolean }, limit = 5000): Hit[] {
  if (!query) return [];
  const flags = opts.matchCase ? "gu" : "giu";
  const core = escapeRe(query);
  const re = new RegExp(opts.wholeWord ? `(?<![\\p{L}\\p{N}_])${core}(?![\\p{L}\\p{N}_])` : core, flags);
  const out: Hit[] = [];
  for (const { path, p } of parasWithPath(body)) {
    const text = flatText(p);
    for (const m of text.matchAll(re)) {
      out.push({ path, start: m.index, end: m.index + m[0].length });
      if (out.length >= limit) return out;
    }
  }
  return out;
}

/** Substitui uma ocorrência; o texto novo leva a formatação do começo dela. */
export function replaceHit(body: Block[], hit: Hit, text: string): Pos {
  const p = editable(body, hit.path);
  const f = fmtAt(p, hit.start + 1);
  const pos = deleteRange(body, { path: hit.path, off: hit.start }, { path: hit.path, off: hit.end });
  return insertText(body, pos, text, f);
}

// ---- imagens (R9) ----

/** Muda o tamanho da imagem em `off` (EMU), mantendo a proporção. */
export function resizeImage(body: Block[], pos: Pos, w: number) {
  const p = editable(body, pos.path);
  let at = 0;
  for (const it of p.items) {
    if (at === pos.off && it.t === "img") {
      const h = Math.max(1, Math.round((it.h * w) / it.w));
      it.w = Math.max(1, Math.round(w));
      it.h = h;
      changed(body, pos.path, p);
      return;
    }
    at += itemLen(it);
  }
}

/** Item na posição exata (o que começa em `off`). */
export function itemAt(p: Para, off: number): Item | undefined {
  let at = 0;
  for (const it of p.items) {
    if (at === off && itemLen(it) > 0) return it;
    at += itemLen(it);
    if (at > off) return undefined;
  }
  return undefined;
}

// ---- área de transferência ----

/** Trecho copiado: parágrafos com estilo e itens (sem origem nem
 *  travados: colados, viram conteúdo novo). */
export interface Slice {
  paras: { style?: string; items: Item[] }[];
}

function copyItem(it: Item): Item | null {
  switch (it.t) {
    case "text":
      return it.rev && !it.rev.insert ? null : { t: "text", text: it.text, f: it.f, link: it.link };
    case "tab":
      return { t: "tab", f: it.f };
    case "br":
      return { ...it };
    case "img":
      // A cópia aponta para a mesma parte, como imagem nova.
      return { t: "img", part: it.part, w: it.w, h: it.h, alt: it.alt };
    case "keep":
      // Travado colado vira o texto que mostra.
      return it.item.t === "kept" && it.item.text && !hiddenItem(it) ? { t: "text", text: it.item.text, f: it.f ?? {} } : null;
  }
}

/** Copia o trecho `a`–`b` (mesmo contêiner). */
export function sliceOf(body: Block[], a: Pos, b: Pos): Slice {
  if (comparePos(a, b) > 0) [a, b] = [b, a];
  const paras: Slice["paras"] = [];
  for (const { path, p } of parasIn(body, a, b)) {
    const s = comparePos({ path, off: 0 }, a) < 0 ? a.off : 0;
    const e = comparePos({ path, off: Infinity }, b) > 0 ? b.off : paraLen(p);
    const items: Item[] = [];
    let at = 0;
    for (const it of p.items) {
      const len = itemLen(it);
      const from = Math.max(s, at);
      const to = Math.min(e, at + len);
      if (len > 0 && to > from) {
        const c = it.t === "text" ? copyItem({ ...it, text: it.text.slice(from - at, to - at) }) : copyItem(it);
        if (c) items.push(c);
      }
      at += len;
    }
    paras.push({ style: p.style, items });
  }
  return { paras };
}

const FMT_STR = ["font", "underline", "color", "highlight", "lang", "style"] as const;
const FMT_BOOL = ["bold", "italic", "strike", "dstrike", "caps", "smallCaps", "hidden"] as const;

function cleanFmt(raw: unknown): RunFmt {
  const f: RunFmt = {};
  if (!raw || typeof raw !== "object") return f;
  const r = raw as Record<string, unknown>;
  for (const k of FMT_STR) if (typeof r[k] === "string") f[k] = r[k] as string;
  for (const k of FMT_BOOL) if (typeof r[k] === "boolean") f[k] = r[k] as boolean;
  if (typeof r.size === "number" && Number.isInteger(r.size) && r.size > 0) f.size = r.size;
  if (r.vert === 1 || r.vert === 2) f.vert = r.vert;
  return f;
}

/** Trecho lido da área de transferência (pode ter vindo de outro programa
 *  com o mesmo tipo): só texto, tabulação, quebra e, no mesmo documento,
 *  links e imagens; nunca itens guardados nem origens. `null` se não é
 *  um trecho. */
export function cleanSlice(raw: unknown, same: boolean): Slice | null {
  const paras = (raw as { paras?: unknown } | null)?.paras;
  if (!Array.isArray(paras)) return null;
  const nat = (v: unknown) => typeof v === "number" && Number.isInteger(v) && v >= 0;
  const out: Slice = { paras: [] };
  for (const sp of paras) {
    const items = (sp as { items?: unknown } | null)?.items;
    if (!Array.isArray(items)) return null;
    const style = (sp as { style?: unknown }).style;
    const clean: Item[] = [];
    for (const raw of items as Record<string, unknown>[]) {
      if (!raw || typeof raw !== "object") return null;
      const f = cleanFmt(raw.f);
      const link = same && nat(raw.link) ? (raw.link as number) : undefined;
      if (raw.t === "text" && typeof raw.text === "string" && raw.text) clean.push({ t: "text", text: raw.text, f, link });
      else if (raw.t === "tab") clean.push({ t: "tab", f });
      else if (raw.t === "br" && (raw.kind === "line" || raw.kind === "page" || raw.kind === "column")) clean.push({ t: "br", kind: raw.kind });
      else if (same && raw.t === "img" && typeof raw.part === "string" && nat(raw.w) && nat(raw.h) && (raw.w as number) > 0 && (raw.h as number) > 0)
        clean.push({ t: "img", part: raw.part, w: raw.w as number, h: raw.h as number, alt: typeof raw.alt === "string" ? raw.alt : "", link });
    }
    out.paras.push({ style: typeof style === "string" ? style : undefined, items: clean });
  }
  return out.paras.length ? out : null;
}

/** Texto simples do trecho (um parágrafo por linha). */
export function sliceText(s: Slice): string {
  return s.paras
    .map((p) => p.items.map((it) => (it.t === "text" ? it.text : it.t === "tab" ? "\t" : it.t === "br" ? "\n" : "")).join(""))
    .join("\n");
}

/** Texto colado de fora: uma linha por parágrafo, tabulações mantidas. */
export function sliceFromText(text: string, f: RunFmt): Slice {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  return {
    paras: lines.map((line) => ({
      items: line.split("\t").flatMap((part, i): Item[] => [...(i ? [{ t: "tab", f } as Item] : []), ...(part ? [{ t: "text", text: part, f } as Item] : [])]),
    })),
  };
}

/** Cola o trecho na posição (R4): o primeiro parágrafo entra no atual, os
 *  outros viram parágrafos novos depois dele. */
export function insertSlice(body: Block[], pos: Pos, slice: Slice): Pos {
  let at = pos;
  slice.paras.forEach((sp, k) => {
    if (k > 0) at = splitPara(body, at);
    for (const it of sp.items) {
      at = it.t === "text" ? insertText(body, at, it.text, it.f) : insertItem(body, at, { ...it });
      if (it.t === "text" && it.link !== undefined) {
        // O link vem junto (mesmo documento: o índice vale).
        const p = paraAt(body, at.path)!;
        const i = splitAt(p, at.off - it.text.length);
        const j = splitAt(p, at.off);
        for (let x = i; x < j; x++) {
          const t = p.items[x];
          if (t.t === "text") t.link = it.link;
        }
      }
    }
  });
  return at;
}
