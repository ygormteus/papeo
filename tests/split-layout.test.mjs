// Tela dividida (`src/lib/splitLayout.ts`, spec 44): o mesmo cálculo de
// `Split::rects` no Rust e as proporções guardadas. `pnpm test`.
const L = await import("../src/lib/splitLayout.ts");

const failures = [];
const same = (a, b, msg) => JSON.stringify(a) === JSON.stringify(b) || failures.push(`${msg}: ${JSON.stringify(a)}`);
const near = (a, b) => Math.abs(a - b) < 1e-9;

// R18: duas colunas iguais às da spec 30 (1006 px → 500 + 6 + 500).
same(L.paneSpans("columns", [0.5], 2, 1006), [{ start: 0, size: 500 }, { start: 506, size: 500 }], "2 colunas");
// Três colunas iguais e duas linhas, como nos testes do Rust.
same(
  L.paneSpans("columns", [], 3, 1212),
  [{ start: 0, size: 400 }, { start: 406, size: 400 }, { start: 812, size: 400 }],
  "3 colunas iguais",
);
same(L.paneSpans("rows", [0.5], 2, 606), [{ start: 0, size: 300 }, { start: 306, size: 300 }], "2 linhas");
// R6: mínimo de 320 px por coluna e 20% por painel.
check(L.paneSpans("columns", [0.2], 2, 1006)[0].size >= 320, "mínimo em px");
same(L.fitRatios([0.1, 0.15], 3), [0.2, 0.4], "mínimo de 20%");
same(L.fitRatios([NaN], 2), [0.5], "inválida vale igual");
same(L.fitRatios("x", 3), L.equalRatios(3), "não lista vale igual");

// R12/R13: janela mínima (~700×540) comporta 2, recolhe 3.
check(!L.isCollapsed("columns", 2, 700) && !L.isCollapsed("rows", 2, 540), "2 painéis cabem na janela mínima");
check(L.isCollapsed("columns", 3, 700) && L.isCollapsed("rows", 3, 540), "3 painéis recolhem na janela mínima");

// R9: teclado move 2% sem passar do vizinho; Home/End vão aos limites.
const moved = L.nudgeRatio("columns", [1 / 3, 2 / 3], 3, 1500, 0, 0.02);
check(near(moved[0], 1 / 3 + 0.02) && near(moved[1], 2 / 3), `seta move só o divisor: ${moved}`);
const end = L.edgeRatio("columns", [1 / 3, 2 / 3], 3, 1500, 0, true);
check(end[0] <= 2 / 3 - 0.2 + 1e-9 && near(end[1], 2 / 3), `End para antes do vizinho: ${end}`);
const home = L.edgeRatio("columns", [0.5], 2, 1006, 0, false);
check(near(home[0], 320 / 1000), `Home vai ao mínimo: ${home}`);
// R8: duplo clique/Enter divide igual entre os vizinhos.
const even = L.evenNeighbors("columns", [0.25, 0.75], 3, 1500, 1);
check(near(even[1], 0.625) && near(even[0], 0.25), `vizinhos iguais: ${even}`);
// Arraste no eixo (posição do ponteiro).
const drag = L.dragRatio("rows", [0.5], 2, 1006, 0, 303);
check(near(drag[0], 0.3), `arraste: ${drag}`);
same(L.dragRatio("rows", [0.5], 2, 606, 0, 203), [0.4], "arraste para no mínimo de 240 px");

// R7/R19: chave nova validada; a antiga vale como 2 colunas; lixo vale igual.
same(L.parseLayout(null, "0.6").ratios, { columns2: [0.6] }, "proporção antiga");
same(L.parseLayout(null, "abc").ratios, {}, "antiga ilegível");
same(L.parseLayout(null, "").ratios, {}, "antiga vazia");
same(L.parseLayout("{", "0.6").ratios, { columns2: [0.6] }, "nova ilegível usa a antiga");
const saved = L.parseLayout(
  JSON.stringify({ v: 1, dir: "rows", ratios: { rows3: [0.3, 0.6], columns2: [2], columns3: [0.5], rows2: "x" } }),
  "0.7",
);
same(saved.dir, "rows", "orientação guardada");
same(saved.ratios, { columns2: [0.8], rows3: [0.3, 0.6] }, "só combinações válidas (limitadas)");
same(L.savedRatios(saved, "columns", 3), L.equalRatios(3), "combinação sem guardar vale igual");
same(L.parseLayout(JSON.stringify({ v: 2, dir: "rows" }), null).dir, "columns", "versão desconhecida: padrão");

// Gravar: a chave nova e, em 2 colunas, também a antiga.
const mem = new Map();
const store = { getItem: (k) => mem.get(k) ?? null, setItem: (k, v) => mem.set(k, v) };
let layout = L.loadLayout(store);
same(layout, { v: 1, dir: "columns", ratios: {} }, "primeira vez: lado a lado");
layout = L.saveLayout(store, layout, "columns", [0.4]);
same(mem.get(L.RATIO_KEY), "0.4", "2 colunas também na chave antiga");
layout = L.saveLayout(store, layout, "rows", [0.3, 0.6]);
same(L.loadLayout(store), { v: 1, dir: "rows", ratios: { columns2: [0.4], rows3: [0.3, 0.6] } }, "relida");
same(mem.get(L.RATIO_KEY), "0.4", "linhas não mexem na chave antiga");
same(L.loadLayout({ getItem: () => { throw new Error("x"); } }), { v: 1, dir: "columns", ratios: {} }, "armazenamento indisponível");

function check(ok, msg) {
  if (!ok) failures.push(msg);
}

if (failures.length) {
  console.error("split-layout:\n- " + failures.join("\n- "));
  process.exit(1);
}
console.log("split-layout: ok");
