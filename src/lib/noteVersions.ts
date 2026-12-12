// O Vite substitui Object.keys(import.meta.glob(...)) só pelos nomes.
// Configurações pode decidir se mostra o histórico sem importar o texto.
const versions = Object.keys(import.meta.glob("../../release-notes/*.md", { query: "?raw" }))
  .map((path) => path.replace(/^.*\/|\.md$/g, ""))
  .sort((a, b) => compareVersions(b, a));

/** Compara "0.10.0" e "0.9.1" pelos números (negativo: `a` é mais antiga). */
function compareVersions(a: string, b: string): number {
  const pa = a.split(".").map((n) => parseInt(n, 10) || 0);
  const pb = b.split(".").map((n) => parseInt(n, 10) || 0);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const d = (pa[i] ?? 0) - (pb[i] ?? 0);
    if (d) return d;
  }
  return 0;
}

export function noteVersions(upTo: string): string[] {
  return versions.filter((version) => compareVersions(version, upTo) <= 0);
}
