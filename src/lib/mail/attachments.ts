// Linha recolhida dos anexos do editor (spec 63). Puro, sem Svelte (testado
// em `tests/mail-attachments.test.mjs`).

/** Quantos dos primeiros itens cabem em `room`, com `gap` entre eles. Se
 * algum ficar de fora, sobra lugar para o "+N" (`more`). */
export function fitting(widths: number[], room: number, gap: number, more: number): number {
  const all = widths.reduce((n, w) => n + w, 0) + gap * Math.max(0, widths.length - 1);
  if (all <= room) return widths.length;
  let used = more;
  let count = 0;
  for (const w of widths) {
    used += w + gap;
    if (used > room) break;
    count++;
  }
  return count;
}
