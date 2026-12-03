// Cache do que a janela já recebeu do backend (spec 35, R18): só trechos da
// grade, nunca a planilha inteira. Os tamanhos de linhas e colunas ficam em
// `Axis` (esparsos) e sobrevivem às mudanças de conteúdo; as células não.

import type { SheetCell, SheetRange, SheetStyle, SheetView } from "../api";
import { Axis } from "./axis";
import { mergeSpills, spillAt, spillOrigin, type SpillArea } from "./spill";

export const MAX_ROW = 1_048_575;
export const MAX_COL = 16_383;
export const HEADER_W = 52;
export const HEADER_H = 24;
/** Largura em caracteres → px (Excel: 7 px por dígito + 5). */
export const colPx = (w: number) => Math.round(w * 7 + 5);
/** px → largura em caracteres. */
export const pxCols = (px: number) => Math.round(((px - 5) / 7) * 100) / 100;
/** Altura em pontos → px. */
export const rowPx = (h: number) => Math.round((h * 4) / 3);
/** px → altura em pontos. */
export const pxRows = (px: number) => Math.round(((px * 3) / 4) * 100) / 100;

export const cellKey = (r: number, c: number) => r * (MAX_COL + 1) + c;

export type Merge = [number, number, number, number];
export type Rect = { r1: number; c1: number; r2: number; c2: number };

/** Letras da coluna: 0 → A, 26 → AA. */
export function colLabel(c: number): string {
  let s = "";
  for (let n = c + 1; n > 0; n = Math.floor((n - 1) / 26)) s = String.fromCharCode(65 + ((n - 1) % 26)) + s;
  return s;
}

export const cellLabel = (r: number, c: number) => `${colLabel(c)}${r + 1}`;

/** `A1`, `B2:C5`, `3:3` (linha inteira), `B:B` (coluna inteira). */
export function rangeLabel(a: Rect): string {
  const wholeRows = a.c1 === 0 && a.c2 === MAX_COL;
  const wholeCols = a.r1 === 0 && a.r2 === MAX_ROW;
  if (wholeRows && wholeCols) return `A1:${cellLabel(MAX_ROW, MAX_COL)}`;
  if (wholeRows) return a.r1 === a.r2 ? `${a.r1 + 1}:${a.r1 + 1}` : `${a.r1 + 1}:${a.r2 + 1}`;
  if (wholeCols) return a.c1 === a.c2 ? `${colLabel(a.c1)}:${colLabel(a.c1)}` : `${colLabel(a.c1)}:${colLabel(a.c2)}`;
  if (a.r1 === a.r2 && a.c1 === a.c2) return cellLabel(a.r1, a.c1);
  return `${cellLabel(a.r1, a.c1)}:${cellLabel(a.r2, a.c2)}`;
}

function colIndex(letters: string): number {
  let n = 0;
  for (const ch of letters.toUpperCase()) n = n * 26 + (ch.charCodeAt(0) - 64);
  return n - 1;
}

/** Lê `A1` ou `A1:B3` (também `A:A`, `2:4`); `null` se não for uma referência. */
export function parseRef(text: string): Rect | null {
  const s = text.trim().replace(/\$/g, "");
  const cell = "([A-Za-z]{1,3})(\d{1,7})";
  let m = new RegExp(`^${cell}(?::${cell})?$`).exec(s);
  if (m) {
    const a = { r: Number(m[2]) - 1, c: colIndex(m[1]) };
    const b = m[3] ? { r: Number(m[4]) - 1, c: colIndex(m[3]) } : a;
    const out = { r1: Math.min(a.r, b.r), c1: Math.min(a.c, b.c), r2: Math.max(a.r, b.r), c2: Math.max(a.c, b.c) };
    return out.r1 < 0 || out.r2 > MAX_ROW || out.c1 < 0 || out.c2 > MAX_COL ? null : out;
  }
  m = /^([A-Za-z]{1,3})(?::([A-Za-z]{1,3}))?$/.exec(s);
  if (m) {
    const a = colIndex(m[1]);
    const b = m[2] ? colIndex(m[2]) : a;
    return a > MAX_COL || b > MAX_COL ? null : { r1: 0, c1: Math.min(a, b), r2: MAX_ROW, c2: Math.max(a, b) };
  }
  m = /^(\d{1,7})(?::(\d{1,7}))?$/.exec(s);
  if (m) {
    const a = Number(m[1]) - 1;
    const b = m[2] ? Number(m[2]) - 1 : a;
    return a < 0 || b < 0 || a > MAX_ROW || b > MAX_ROW ? null : { r1: Math.min(a, b), c1: 0, r2: Math.max(a, b), c2: MAX_COL };
  }
  return null;
}

const inside = (outer: Rect, r: Rect) => r.r1 >= outer.r1 && r.r2 <= outer.r2 && r.c1 >= outer.c1 && r.c2 <= outer.c2;
const touches = (a: Rect, b: Rect) => a.r1 <= b.r2 && a.r2 >= b.r1 && a.c1 <= b.c2 && a.c2 >= b.c1;
const asRect = (r: SheetRange): Rect => ({ r1: r[0], c1: r[1], r2: r[2], c2: r[3] });
export const asRange = (r: Rect): SheetRange => [r.r1, r.c1, r.r2, r.c2];

export class SheetData {
  cells = new Map<number, SheetCell>();
  styles = new Map<number, SheetStyle>();
  cols = new Axis(colPx(8.43));
  rows = new Axis(rowPx(15));
  merges: Merge[] = [];
  /** Áreas derramadas recebidas (spec 45). */
  spills: SpillArea[] = [];
  freeze: [number, number] | null = null;
  lastRow = 0;
  lastCol = 0;
  /** Trechos já recebidos (com a folga). */
  covered: Rect[] = [];
  private mergeKeys = new Set<string>();

  /** Descarta as células (depois de uma mudança); `layout` também larguras e alturas. */
  invalidate(layout = false) {
    this.cells.clear();
    this.styles.clear();
    this.merges = [];
    this.spills = [];
    this.mergeKeys.clear();
    this.covered = [];
    if (layout) {
      this.cols.clear();
      this.rows.clear();
    }
  }

  /** O trecho `want` já está todo num trecho recebido? */
  has(want: Rect): boolean {
    return this.covered.some((w) => inside(w, want));
  }

  ingest(view: SheetView, range: SheetRange) {
    const rect = asRect(range);
    for (const cell of view.cells) this.cells.set(cellKey(cell.r, cell.c), cell);
    for (const [k, v] of Object.entries(view.styles)) this.styles.set(Number(k), v);
    this.cols.setDefault(colPx(view.defaultColWidth));
    this.rows.setDefault(rowPx(view.defaultRowHeight));
    this.cols.clearRange(rect.c1, rect.c2);
    for (const { c, w } of view.cols) this.cols.set(c, colPx(w));
    this.rows.clearRange(rect.r1, rect.r2);
    for (const { r, h } of view.rows) this.rows.set(r, rowPx(h));
    for (const m of view.merges) {
      const k = m.join(",");
      if (!this.mergeKeys.has(k)) {
        this.mergeKeys.add(k);
        this.merges.push(m);
      }
    }
    mergeSpills(this.spills, view.spills ?? []);
    this.freeze = view.freeze && (view.freeze[0] > 0 || view.freeze[1] > 0) ? view.freeze : null;
    this.lastRow = view.lastRow;
    this.lastCol = view.lastCol;
    this.covered.push(rect);
  }

  /** Mantém só os trechos que ainda interessam (a rolagem longa acumula). */
  prune(keep: Rect[]) {
    if (this.covered.length <= 8) return;
    const kept = this.covered.filter((w) => keep.some((k) => touches(w, k)));
    this.covered = kept;
    for (const [k, cell] of this.cells) {
      if (!kept.some((w) => cell.r >= w.r1 && cell.r <= w.r2 && cell.c >= w.c1 && cell.c <= w.c2)) this.cells.delete(k);
    }
  }

  cell(r: number, c: number): SheetCell | undefined {
    return this.cells.get(cellKey(r, c));
  }

  styleOf(r: number, c: number): SheetStyle {
    const cell = this.cell(r, c);
    return (cell && this.styles.get(cell.style)) || {};
  }

  hasText(r: number, c: number): boolean {
    return (this.cell(r, c)?.text ?? "") !== "";
  }

  /** Área derramada que contém a célula. */
  spillAt(r: number, c: number): SpillArea | undefined {
    return spillAt(this.spills, r, c);
  }

  /** Origem, se a célula é derramada (só de leitura; spec 45, R11). */
  spillOrigin(r: number, c: number): [number, number] | null {
    return spillOrigin(this.spills, r, c);
  }

  /** Mescla que contém a célula. */
  mergeAt(r: number, c: number): Merge | undefined {
    for (const m of this.merges) if (r >= m[0] && r <= m[2] && c >= m[1] && c <= m[3]) return m;
    return undefined;
  }

  /** Retângulo da seleção ampliado para não cortar mesclas. */
  grow(a: Rect): Rect {
    let out = { ...a };
    for (let again = true; again; ) {
      again = false;
      for (const m of this.merges) {
        if (!touches(out, { r1: m[0], c1: m[1], r2: m[2], c2: m[3] })) continue;
        const next = {
          r1: Math.min(out.r1, m[0]),
          c1: Math.min(out.c1, m[1]),
          r2: Math.max(out.r2, m[2]),
          c2: Math.max(out.c2, m[3]),
        };
        if (next.r1 !== out.r1 || next.c1 !== out.c1 || next.r2 !== out.r2 || next.c2 !== out.c2) {
          out = next;
          again = true;
        }
      }
    }
    return out;
  }
}
