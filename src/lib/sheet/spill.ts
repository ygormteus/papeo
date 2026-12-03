// Áreas derramadas das matrizes dinâmicas (spec 45, R11, R13): a origem fica
// no canto superior esquerdo; as outras células são só de leitura.

/** [r1, c1, r2, c2], 0-based. */
export type SpillArea = [number, number, number, number];

/** Área que contém a célula (a origem também conta). */
export function spillAt(spills: readonly SpillArea[], r: number, c: number): SpillArea | undefined {
  for (const a of spills) if (r >= a[0] && r <= a[2] && c >= a[1] && c <= a[3]) return a;
  return undefined;
}

/** Origem `[r, c]` quando a célula é derramada (não a própria origem). */
export function spillOrigin(spills: readonly SpillArea[], r: number, c: number): [number, number] | null {
  const a = spillAt(spills, r, c);
  return a && (a[0] !== r || a[1] !== c) ? [a[0], a[1]] : null;
}

/** Junta áreas recebidas em trechos diferentes, sem repetir. */
export function mergeSpills(into: SpillArea[], more: readonly SpillArea[]): SpillArea[] {
  const seen = new Set(into.map((a) => a.join(",")));
  for (const a of more) {
    const k = a.join(",");
    if (!seen.has(k)) {
      seen.add(k);
      into.push(a);
    }
  }
  return into;
}
