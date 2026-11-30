// Troca de texto do editor de PDF (`src/lib/pdf/retext.ts`, spec 37 R21,
// R22): trecho sob o ponteiro, texto de uma linha e o que impede a troca.
// `pnpm test`.
const { runAt, cleanLine, missingChar, blocker, MAX_REPLACE } = await import("../src/lib/pdf/retext.ts");

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);

const run = (over) => ({
  index: 0,
  text: "abc",
  rect: [10, 10, 110, 30],
  at: { x: 10, y: 12 },
  size: 14,
  color: { r: 0, g: 0, b: 0 },
  upright: true,
  chars: "abc",
  refusal: null,
  background: { r: 1, g: 1, b: 1 },
  ...over,
});

// Ponteiro: o menor trecho que contém o ponto; folga nas bordas.
{
  const big = run({ index: 1, rect: [0, 0, 300, 100] });
  const small = run({ index: 2, rect: [20, 20, 60, 40] });
  check(runAt([big, small], { x: 30, y: 30 })?.index === 2, "menor trecho");
  check(runAt([big, small], { x: 200, y: 50 })?.index === 1, "trecho grande");
  check(runAt([small], { x: 60.5, y: 30 })?.index === 2, "folga na borda");
  check(runAt([small], { x: 70, y: 30 }) === null, "fora de tudo");
}

// Texto novo: uma linha, com teto.
check(cleanLine("a\nb\r\nc") === "a b c", "quebras viram espaço");
check([...cleanLine("x".repeat(MAX_REPLACE + 50))].length === MAX_REPLACE, "teto");

// Caracteres: espaço sempre passa (vira avanço); o resto precisa estar na
// fonte.
check(missingChar(run(), "cab ba") === null, "todos na fonte");
check(missingChar(run(), "abz") === "z", "caractere que falta");
check(missingChar(run({ chars: "Ωμ" }), "μΩ") === null, "fora do ASCII");

// O que impede: motivo do trecho primeiro, depois o caractere.
check(JSON.stringify(blocker(run({ refusal: "fontNotEmbedded" }), "abc")) === '{"reason":"fontNotEmbedded"}', "motivo");
check(JSON.stringify(blocker(run(), "abx")) === '{"char":"x"}', "caractere");
check(blocker(run(), "cba") === null, "dá para trocar");

if (failures.length) {
  console.error("Falhas:\n- " + failures.join("\n- "));
  process.exit(1);
}
console.log("pdf-retext ok");
