// Tela dividida (specs 30 e 44): cálculo dos painéis (o mesmo de
// `Split::rects` em `src-tauri/src/state.rs`) e proporções guardadas neste
// computador (`localStorage`, fora do backup e da sincronização).

export type SplitDir = "columns" | "rows";
export type SplitSide = "left" | "right" | "top" | "bottom";

/** Largura do divisor (px). */
export const SPLIT_GAP = 6;
/** Faixa de foco no alto de cada painel (px). */
export const SPLIT_BAR = 3;
export const SPLIT_MAX_PANES = 3;
const MIN_SHARE = 0.2;
const MIN_PX: Record<SplitDir, number> = { columns: 320, rows: 240 };

export const LAYOUT_KEY = "papeo.splitLayout";
/** Proporção da spec 30 (só 2 colunas); ainda escrita para versões antigas. */
export const RATIO_KEY = "papeo.splitRatio";

export const sideDir = (side: SplitSide): SplitDir => (side === "left" || side === "right" ? "columns" : "rows");
export const comboKey = (dir: SplitDir, n: number) => `${dir}${n}`;

/** Divisão igual para `n` painéis. */
export function equalRatios(n: number): number[] {
  return Array.from({ length: Math.max(0, n - 1) }, (_, i) => (i + 1) / n);
}

function clampShares(ratios: number[], min: number): number[] {
  const n = ratios.length + 1;
  if (min * n > 1) return equalRatios(n);
  let prev = 0;
  return ratios.map((r, i) => {
    const hi = 1 - (n - 1 - i) * min;
    prev = Math.min(Math.max(r, prev + min), hi);
    return prev;
  });
}

/** Proporções válidas para `n` painéis (finitas, cada painel ≥ 20%); senão, a divisão igual. */
export function fitRatios(ratios: unknown, n: number): number[] {
  if (!Array.isArray(ratios) || ratios.length + 1 !== n || !ratios.every((r) => typeof r === "number" && Number.isFinite(r))) {
    return equalRatios(n);
  }
  return clampShares(ratios as number[], MIN_SHARE);
}

function minShare(dir: SplitDir, n: number, length: number): number {
  const usable = Math.max(1, length - SPLIT_GAP * (n - 1));
  return Math.max(MIN_SHARE, MIN_PX[dir] / usable);
}

/** A área não comporta os painéis com o mínimo de cada um (R12). */
export function isCollapsed(dir: SplitDir, n: number, length: number): boolean {
  return length < n * MIN_PX[dir] + (n - 1) * SPLIT_GAP;
}

/** Proporções valendo na área: com o mínimo em pixels de cada painel (R6). */
export function clampRatios(dir: SplitDir, ratios: number[], n: number, length: number): number[] {
  const min = minShare(dir, n, length);
  const fit = fitRatios(ratios, n);
  return min * n > 1 ? fit : clampShares(fit, min);
}

/** Início e tamanho de cada painel no eixo da divisão (px, a partir da borda do conteúdo). */
export function paneSpans(dir: SplitDir, ratios: number[], n: number, length: number): { start: number; size: number }[] {
  const usable = Math.max(0, length - SPLIT_GAP * (n - 1));
  const fit = clampRatios(dir, ratios, n, length);
  const out: { start: number; size: number }[] = [];
  let start = 0;
  for (let i = 0; i < n; i++) {
    const end = i < fit.length ? Math.round(usable * fit[i]) + i * SPLIT_GAP : length;
    out.push({ start, size: Math.max(0, end - start) });
    start = end + SPLIT_GAP;
  }
  return out;
}

/**
 * Proporção do divisor `index` com o ponteiro em `pos` (px desde a borda),
 * dentro dos limites dos vizinhos (R6).
 */
export function dragRatio(dir: SplitDir, ratios: number[], n: number, length: number, index: number, pos: number): number[] {
  const usable = Math.max(1, length - SPLIT_GAP * (n - 1));
  const next = [...clampRatios(dir, ratios, n, length)];
  next[index] = (pos - index * SPLIT_GAP - SPLIT_GAP / 2) / usable;
  return clampRatios(dir, keepOthers(next, index, minShare(dir, n, length)), n, length);
}

/** Move o divisor `index` em `delta` (fração), sem empurrar os outros. */
export function nudgeRatio(dir: SplitDir, ratios: number[], n: number, length: number, index: number, delta: number): number[] {
  const next = [...clampRatios(dir, ratios, n, length)];
  next[index] += delta;
  return clampRatios(dir, keepOthers(next, index, minShare(dir, n, length)), n, length);
}

/** Leva o divisor `index` ao extremo (`end` = o máximo) que os vizinhos deixam. */
export function edgeRatio(dir: SplitDir, ratios: number[], n: number, length: number, index: number, end: boolean): number[] {
  return nudgeRatio(dir, ratios, n, length, index, end ? 1 : -1);
}

/** Divisão igual dos dois painéis vizinhos do divisor `index` (R8). */
export function evenNeighbors(dir: SplitDir, ratios: number[], n: number, length: number, index: number): number[] {
  const next = [...clampRatios(dir, ratios, n, length)];
  const lo = index > 0 ? next[index - 1] : 0;
  const hi = index + 1 < next.length ? next[index + 1] : 1;
  next[index] = (lo + hi) / 2;
  return clampRatios(dir, next, n, length);
}

// Um divisor não passa por cima do vizinho: os outros ficam onde estão e
// o movido para no limite dele.
function keepOthers(next: number[], index: number, min: number): number[] {
  const lo = (index > 0 ? next[index - 1] : 0) + min;
  const hi = (index + 1 < next.length ? next[index + 1] : 1) - min;
  next[index] = Math.min(Math.max(next[index], lo), hi);
  return next;
}

export interface SplitLayout {
  v: 1;
  /** Última orientação usada (R2). */
  dir: SplitDir;
  /** Proporções por combinação: `columns2`, `columns3`, `rows2`, `rows3`. */
  ratios: Record<string, number[]>;
}

const COMBOS = ["columns2", "columns3", "rows2", "rows3"];

/**
 * Lê a preferência guardada (R7, R19): a chave nova validada; sem ela, a
 * proporção antiga como 2 colunas. Ilegível vale a divisão igual.
 */
export function parseLayout(raw: string | null, legacy: string | null): SplitLayout {
  const layout: SplitLayout = { v: 1, dir: "columns", ratios: {} };
  let data: unknown = null;
  try {
    data = raw ? JSON.parse(raw) : null;
  } catch {
    data = null;
  }
  if (data && typeof data === "object" && (data as { v?: unknown }).v === 1) {
    const d = data as { dir?: unknown; ratios?: unknown };
    if (d.dir === "columns" || d.dir === "rows") layout.dir = d.dir;
    const saved = d.ratios && typeof d.ratios === "object" ? (d.ratios as Record<string, unknown>) : {};
    for (const combo of COMBOS) {
      const n = Number(combo.slice(-1));
      const value = saved[combo];
      if (Array.isArray(value) && value.length + 1 === n && value.every((r) => typeof r === "number" && Number.isFinite(r))) {
        layout.ratios[combo] = fitRatios(value, n);
      }
    }
    return layout;
  }
  const old = legacy === null || legacy.trim() === "" ? NaN : Number(legacy);
  if (Number.isFinite(old) && old > 0 && old < 1) layout.ratios.columns2 = fitRatios([old], 2);
  return layout;
}

/** Proporções guardadas para a combinação (ou a divisão igual). */
export function savedRatios(layout: SplitLayout, dir: SplitDir, n: number): number[] {
  return fitRatios(layout.ratios[comboKey(dir, n)], n);
}

type Store = { getItem(k: string): string | null; setItem(k: string, v: string): void };

export function loadLayout(store: Store | null): SplitLayout {
  try {
    return parseLayout(store?.getItem(LAYOUT_KEY) ?? null, store?.getItem(RATIO_KEY) ?? null);
  } catch {
    return parseLayout(null, null);
  }
}

/** Guarda as proporções e a orientação; 2 colunas também na chave antiga. */
export function saveLayout(store: Store | null, layout: SplitLayout, dir: SplitDir, ratios: number[]): SplitLayout {
  const n = ratios.length + 1;
  const next: SplitLayout = { ...layout, dir, ratios: { ...layout.ratios, [comboKey(dir, n)]: fitRatios(ratios, n) } };
  try {
    store?.setItem(LAYOUT_KEY, JSON.stringify(next));
    if (dir === "columns" && n === 2) store?.setItem(RATIO_KEY, String(next.ratios.columns2[0]));
  } catch {
    /* preferência local apenas */
  }
  return next;
}
