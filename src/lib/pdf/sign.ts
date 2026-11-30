// Cálculos puros da assinatura visual (spec 37 R17): traço desenhado no
// quadro vira pontos de 0 a 1 num retângulo de proporção fixa, e o carimbo
// ganha posição e tamanho na página mantendo a proporção.

import type { PdfBox, PdfMark, PdfPoint } from "../api";

/** Proporção (largura/altura) do retângulo de um traço guardado. */
export const INK_ASPECT = 3;
/** Largura inicial do carimbo (pontos) e a menor aceita. */
export const STAMP_WIDTH = 160;
export const MIN_STAMP = 12;
/** Pontos da assinatura desenhada no total, e traços (o papeo-pdf soma os
 *  pontos de todos os carimbos da lista, até 200 000). */
export const MAX_INK_TOTAL = 6_000;
export const MAX_STROKES = 200;

/** Traços no quadro (qualquer unidade) → pontos de 0 a 1 num retângulo
 *  [`INK_ASPECT`]:1 centrado no desenho, com margem. `null`: nada desenhado. */
export function normalizeInk(strokes: PdfPoint[][], margin = 0.06): PdfPoint[][] | null {
  let x0 = Infinity;
  let x1 = -Infinity;
  let y0 = Infinity;
  let y1 = -Infinity;
  for (const s of strokes) {
    for (const p of s) {
      x0 = Math.min(x0, p.x);
      x1 = Math.max(x1, p.x);
      y0 = Math.min(y0, p.y);
      y1 = Math.max(y1, p.y);
    }
  }
  if (x0 === Infinity) return null;
  // Um ponto só ainda vira um retângulo.
  let w = Math.max(x1 - x0, 1);
  let h = Math.max(y1 - y0, 1);
  // Cresce o lado curto até a proporção, com margem nos dois.
  if (w / h > INK_ASPECT) h = w / INK_ASPECT;
  else w = h * INK_ASPECT;
  w *= 1 + 2 * margin;
  h *= 1 + 2 * margin;
  const cx = (x0 + x1) / 2;
  const cy = (y0 + y1) / 2;
  x0 = cx - w / 2;
  y0 = cy - h / 2;
  x1 = x0 + w;
  y1 = y0 + h;
  const unit = (v: number) => Math.min(1, Math.max(0, v));
  return strokes
    .filter((s) => s.length)
    .map((s) => s.map((p) => ({ x: unit((p.x - x0) / (x1 - x0)), y: unit((p.y - y0) / (y1 - y0)) })));
}

/** Retângulo do carimbo com centro em `at`, dentro da página. */
export function placeStamp(at: PdfPoint, aspect: number, page: { w: number; h: number }, width = STAMP_WIDTH): PdfBox {
  let w = Math.min(width, page.w);
  let h = w / aspect;
  if (h > page.h) {
    h = page.h;
    w = h * aspect;
  }
  const x = Math.min(Math.max(at.x - w / 2, 0), page.w - w);
  const y = Math.min(Math.max(at.y - h / 2, 0), page.h - h);
  return { x, y, w, h };
}

/** Carimbo arrastado de `start` a `cur`: a largura vem do arrasto, a altura
 *  da proporção (dentro da página). `null` se o arrasto foi pequeno. */
export function dragStamp(start: PdfPoint, cur: PdfPoint, aspect: number, page: { w: number; h: number }): PdfBox | null {
  let w = Math.abs(cur.x - start.x);
  if (w < MIN_STAMP) return null;
  const x = Math.min(start.x, cur.x);
  const top = cur.y >= start.y ? start.y : undefined;
  w = Math.min(w, page.w - x);
  let h = w / aspect;
  const room = top !== undefined ? page.h - top : start.y;
  if (h > room) {
    h = room;
    w = h * aspect;
  }
  if (w < MIN_STAMP || h <= 0) return null;
  const y = top ?? start.y - h;
  return { x, y, w, h };
}

/** Traço de 0 a 1 → atributo `points` de cada `<polyline>` num quadro
 *  `w`×`h`. */
export function inkPolylines(mark: Extract<PdfMark, { type: "ink" }>, w: number, h: number): string[] {
  return mark.strokes.map((s) => s.map((p) => `${(p.x * w).toFixed(2)},${(p.y * h).toFixed(2)}`).join(" "));
}

/** Nome digitado aceito: uma linha, sem espaços nas pontas, até 200
 *  caracteres (o papeo-pdf recusa o resto). */
export function cleanTyped(text: string): string {
  return [...text.replace(/[\r\n\t]+/g, " ").trim()].slice(0, 200).join("");
}

/** Texto em base64 de um `data:image/png;base64,…`. */
export function pngBase64(dataUrl: string): string | null {
  const m = /^data:image\/png;base64,([A-Za-z0-9+/=]+)$/.exec(dataUrl);
  return m ? m[1] : null;
}
