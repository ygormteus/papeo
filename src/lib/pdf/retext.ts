// Cálculos puros da troca de texto (spec 37 R21, R22): qual trecho está
// sob o ponteiro e se o texto novo cabe na fonte do trecho.

import type { PdfPoint, PdfTextRun } from "../api";

/** Teto do texto novo (o papeo-pdf recusa mais). */
export const MAX_REPLACE = 1000;

/** Trecho sob o ponto (o menor que o contém, com folga de `slop`). */
export function runAt(list: PdfTextRun[], p: PdfPoint, slop = 1): PdfTextRun | null {
  let best: PdfTextRun | null = null;
  let area = Infinity;
  for (const r of list) {
    const [x0, y0, x1, y1] = r.rect;
    if (p.x < x0 - slop || p.x > x1 + slop || p.y < y0 - slop || p.y > y1 + slop) continue;
    const a = (x1 - x0) * (y1 - y0);
    if (a < area) {
      area = a;
      best = r;
    }
  }
  return best;
}

/** Texto novo de uma linha: sem quebras, até o teto. */
export function cleanLine(text: string): string {
  return [...text.replace(/[\r\n]+/g, " ")].slice(0, MAX_REPLACE).join("");
}

/** Primeiro caractere que a fonte do trecho não desenha (espaço sempre
 *  passa: vira avanço). `null` se todos cabem. */
export function missingChar(run: PdfTextRun, text: string): string | null {
  const have = new Set(run.chars);
  for (const c of text) {
    if (c === " " || c === "\t") continue;
    if (!have.has(c)) return c;
  }
  return null;
}

/** O que impede a troca na mesma fonte: motivo do trecho, caractere que
 *  falta ou `null` (dá para trocar). */
export function blocker(run: PdfTextRun, text: string): { reason: string } | { char: string } | null {
  if (run.refusal) return { reason: run.refusal };
  const c = missingChar(run, text);
  return c === null ? null : { char: c };
}
