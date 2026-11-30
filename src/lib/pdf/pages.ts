// Cálculos puros das miniaturas editáveis (spec 37 R24): seleção de várias
// páginas, destino de arrastar e mover por teclado.

/** Seleção depois de um clique em `i`: só ela, alternar (Ctrl/⌘) ou o
 *  intervalo desde a âncora (Shift). Sempre em ordem, sem repetição. */
export function pick(sel: number[], anchor: number, i: number, mode: "one" | "toggle" | "range"): number[] {
  if (mode === "toggle") {
    return sel.includes(i) ? sel.filter((p) => p !== i) : [...sel, i].sort((a, b) => a - b);
  }
  if (mode === "range" && anchor >= 0) {
    const [a, b] = anchor < i ? [anchor, i] : [i, anchor];
    return Array.from({ length: b - a + 1 }, (_, k) => a + k);
  }
  return [i];
}

/** Posição `to` de `movePages` para soltar antes da página `drop` (0 a
 *  `n`, contada com as escolhidas ainda no lugar). */
export function dropTo(sel: number[], drop: number): number {
  return drop - sel.filter((p) => p < drop).length;
}

/** Mover para `to` não muda nada: as páginas já estão juntas ali. */
export function isNoop(sel: number[], to: number): boolean {
  return sel.every((p, k) => p === to + k);
}

/** Destino de "mover para cima/baixo" (uma posição, as páginas juntas);
 *  `null` se não há para onde. `n` é o total de páginas. */
export function stepTo(sel: number[], n: number, dir: -1 | 1): number | null {
  if (!sel.length) return null;
  const first = sel[0];
  const to = dir < 0 ? first - 1 : first + 1;
  if (to < 0 || to > n - sel.length) return null;
  // Separadas: juntar no lugar da primeira já é mover.
  return isNoop(sel, to) ? null : to;
}

/** Posições das páginas movidas, depois do movimento. */
export function moved(sel: number[], to: number): number[] {
  return sel.map((_, k) => to + k);
}

/** Página sob o ponto `y` da lista (topos e alturas das miniaturas):
 *  soltar antes dela; `n` no fim. */
export function dropAt(tops: number[], heights: number[], y: number): number {
  for (let i = 0; i < tops.length; i++) if (y < tops[i] + heights[i] / 2) return i;
  return tops.length;
}
