// Cálculos puros das anotações (spec 37 R9–R11): limites, mover,
// redimensionar, cores e retângulos da seleção de texto. Tudo em pontos da
// página como aparece na tela (origem no topo, com /Rotate), o mesmo
// referencial das operações e da camada de texto.

import type { PdfAnnotKind, PdfBox, PdfPoint, PdfRect, PdfRgb } from "../api";

/** Lado do ícone da nota (igual ao `NOTE_SIZE` do papeo-pdf). */
export const NOTE_SIZE = 18;
/** Folga do clique para pegar uma anotação fina (linha, sublinhado). */
export const HIT_SLOP = 4;
/** Menor caixa desenhada; abaixo disso o arrasto vira clique. */
export const MIN_BOX = 4;

/** Retângulo `[x0, y0, x1, y1]` que cobre a anotação, com a espessura. */
export function kindBounds(k: PdfAnnotKind): PdfRect {
  switch (k.type) {
    case "markup":
      return union(k.rects.map(boxRect));
    case "note":
      return [k.at.x, k.at.y, k.at.x + NOTE_SIZE, k.at.y + NOTE_SIZE];
    case "textBox":
    case "shape":
      return boxRect(k.rect);
    case "ink":
      return grow(pointsRect(k.strokes.flat()), k.width / 2);
    case "line":
      return grow(pointsRect([k.from, k.to]), k.arrow ? Math.max(3 * k.width, 6) : k.width / 2);
  }
}

export function boxRect(b: PdfBox): PdfRect {
  return [b.x, b.y, b.x + b.w, b.y + b.h];
}

export function rectBox(r: PdfRect): PdfBox {
  return { x: r[0], y: r[1], w: r[2] - r[0], h: r[3] - r[1] };
}

function pointsRect(ps: PdfPoint[]): PdfRect {
  if (!ps.length) return [0, 0, 0, 0];
  let r: PdfRect = [Infinity, Infinity, -Infinity, -Infinity];
  for (const p of ps) r = [Math.min(r[0], p.x), Math.min(r[1], p.y), Math.max(r[2], p.x), Math.max(r[3], p.y)];
  return r;
}

export function union(rs: PdfRect[]): PdfRect {
  if (!rs.length) return [0, 0, 0, 0];
  return rs.reduce((a, b) => [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[2], b[2]), Math.max(a[3], b[3])]);
}

function grow(r: PdfRect, d: number): PdfRect {
  return [r[0] - d, r[1] - d, r[2] + d, r[3] + d];
}

export function contains(r: PdfRect, x: number, y: number, slop = 0): boolean {
  return x >= r[0] - slop && x <= r[2] + slop && y >= r[1] - slop && y <= r[3] + slop;
}

/** Retângulo normalizado entre dois cantos. */
export function between(a: PdfPoint, b: PdfPoint): PdfRect {
  return [Math.min(a.x, b.x), Math.min(a.y, b.y), Math.max(a.x, b.x), Math.max(a.y, b.y)];
}

const mapPoint = (p: PdfPoint, f: (p: PdfPoint) => PdfPoint) => f(p);

/** A anotação com todos os pontos passados por `f`. */
function mapKind(k: PdfAnnotKind, f: (p: PdfPoint) => PdfPoint): PdfAnnotKind {
  const box = (b: PdfBox): PdfBox => {
    const a = f({ x: b.x, y: b.y });
    const c = f({ x: b.x + b.w, y: b.y + b.h });
    return rectBox(between(a, c));
  };
  switch (k.type) {
    case "markup":
      return { ...k, rects: k.rects.map(box) };
    case "note":
      return { ...k, at: mapPoint(k.at, f) };
    case "textBox":
    case "shape":
      return { ...k, rect: box(k.rect) };
    case "ink":
      return { ...k, strokes: k.strokes.map((s) => s.map(f)) };
    case "line":
      return { ...k, from: f(k.from), to: f(k.to) };
  }
}

/** Move a anotação; o deslocamento é limitado para ela ficar na página. */
export function translate(k: PdfAnnotKind, dx: number, dy: number, page: { w: number; h: number }): PdfAnnotKind {
  const b = kindBounds(k);
  const cx = Math.min(page.w - b[2], Math.max(-b[0], dx));
  const cy = Math.min(page.h - b[3], Math.max(-b[1], dy));
  return mapKind(k, (p) => ({ x: p.x + cx, y: p.y + cy }));
}

/** Tipos que mudam de tamanho (marcação segue o texto, nota tem tamanho fixo). */
export function resizable(k: PdfAnnotKind): boolean {
  return k.type === "textBox" || k.type === "shape" || k.type === "ink" || k.type === "line";
}

/** Leva a caixa da anotação (sem a espessura) para `to`, escalando os pontos. */
export function resize(k: PdfAnnotKind, to: PdfRect): PdfAnnotKind {
  const from = coreBounds(k);
  const sx = from[2] - from[0] > 1e-6 ? (to[2] - to[0]) / (from[2] - from[0]) : 1;
  const sy = from[3] - from[1] > 1e-6 ? (to[3] - to[1]) / (from[3] - from[1]) : 1;
  return mapKind(k, (p) => ({ x: to[0] + (p.x - from[0]) * sx, y: to[1] + (p.y - from[1]) * sy }));
}

/** Limites dos pontos, sem a espessura do traço. */
export function coreBounds(k: PdfAnnotKind): PdfRect {
  if (k.type === "ink") return pointsRect(k.strokes.flat());
  if (k.type === "line") return pointsRect([k.from, k.to]);
  return kindBounds(k);
}

// ---- cores ----

export function toHex(c: PdfRgb): string {
  const h = (v: number) =>
    Math.round(Math.min(1, Math.max(0, v)) * 255)
      .toString(16)
      .padStart(2, "0");
  return `#${h(c.r)}${h(c.g)}${h(c.b)}`;
}

export function fromHex(s: string): PdfRgb | null {
  const m = /^#?([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(s.trim());
  if (!m) return null;
  const v = (i: number) => Math.round((parseInt(m[i], 16) / 255) * 1000) / 1000;
  return { r: v(1), g: v(2), b: v(3) };
}

export function sameColor(a: PdfRgb, b: PdfRgb): boolean {
  return toHex(a) === toHex(b);
}

// ---- seleção de texto → retângulos da marcação ----

/** Junta os retângulos de palavras da mesma linha (sobrepostos na vertical
 *  em mais da metade e próximos na horizontal) num retângulo por trecho. */
export function mergeLineRects(rs: PdfRect[]): PdfRect[] {
  const sorted = rs
    .filter((r) => r[2] - r[0] > 0.5 && r[3] - r[1] > 0.5)
    .sort((a, b) => a[1] - b[1] || a[0] - b[0]);
  const out: PdfRect[] = [];
  for (const r of sorted) {
    const last = out.find((o) => sameLine(o, r) && r[0] <= o[2] + (r[3] - r[1]) * 1.5 && r[2] >= o[0] - (r[3] - r[1]) * 1.5);
    if (last) {
      last[0] = Math.min(last[0], r[0]);
      last[1] = Math.min(last[1], r[1]);
      last[2] = Math.max(last[2], r[2]);
      last[3] = Math.max(last[3], r[3]);
    } else out.push([...r] as PdfRect);
  }
  return out;
}

function sameLine(a: PdfRect, b: PdfRect): boolean {
  const overlap = Math.min(a[3], b[3]) - Math.max(a[1], b[1]);
  return overlap > 0.5 * Math.min(a[3] - a[1], b[3] - b[1]);
}

// ---- tela ↔ página ----

/** Ponto dentro da caixa da página na tela (já girada `rot` graus) → pontos
 *  da página. Inversa de `boxPoint` do layout. */
export function unboxPoint(
  p: { w: number; h: number },
  zoom: number,
  rot: number,
  bx: number,
  by: number,
): PdfPoint {
  const swap = rot % 180 !== 0;
  const bw = (swap ? p.h : p.w) * zoom;
  const bh = (swap ? p.w : p.h) * zoom;
  const a = (rot * Math.PI) / 180;
  const c = Math.round(Math.cos(a));
  const s = Math.round(Math.sin(a));
  const X = bx - bw / 2;
  const Y = by - bh / 2;
  const dx = c * X + s * Y;
  const dy = -s * X + c * Y;
  return { x: (dx + (p.w * zoom) / 2) / zoom, y: (dy + (p.h * zoom) / 2) / zoom };
}

export function clampPoint(p: PdfPoint, page: { w: number; h: number }): PdfPoint {
  return { x: Math.min(page.w, Math.max(0, p.x)), y: Math.min(page.h, Math.max(0, p.y)) };
}
