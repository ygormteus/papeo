// Miniaturas editáveis do editor de PDF (`src/lib/pdf/pages.ts`, spec 37
// R24): seleção, arrastar e mover por teclado. `pnpm test`.
const { pick, dropTo, isNoop, stepTo, moved, dropAt } = await import("../src/lib/pdf/pages.ts");

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

// Seleção.
check(same(pick([1, 4], 1, 3, "one"), [3]), "clique simples escolhe só uma");
check(same(pick([4, 1].sort(), 1, 3, "toggle"), [1, 3, 4]), "Ctrl acrescenta em ordem");
check(same(pick([1, 3, 4], 1, 3, "toggle"), [1, 4]), "Ctrl tira");
check(same(pick([], 5, 2, "range"), [2, 3, 4, 5]), "Shift faz o intervalo da âncora");
check(same(pick([], -1, 2, "range"), [2]), "Shift sem âncora escolhe uma");

// Arrastar: soltar antes da página `drop`.
check(dropTo([0], 3) === 2, "uma página para baixo");
check(dropTo([2, 3], 0) === 0, "duas para o começo");
check(dropTo([1, 4], 6) === 4, "separadas para o fim");
check(isNoop([2, 3], dropTo([2, 3], 2)) && isNoop([2, 3], dropTo([2, 3], 4)), "soltar no lugar não muda");
check(!isNoop([1, 3], dropTo([1, 3], 2)), "juntar separadas muda");

// Mover por teclado.
check(stepTo([0], 5, -1) === null, "a primeira não sobe");
check(stepTo([4], 5, 1) === null, "a última não desce");
check(stepTo([2], 5, -1) === 1 && stepTo([2], 5, 1) === 3, "uma posição");
check(stepTo([3, 4], 5, 1) === null, "o bloco no fim não desce");
check(stepTo([1, 3], 5, 1) === 2, "separadas descem juntas");
check(same(moved([1, 3], 2), [2, 3]), "posições depois de mover");

// Ponto da lista.
check(dropAt([0, 100, 200], [100, 100, 100], 40) === 0, "metade de cima: antes");
check(dropAt([0, 100, 200], [100, 100, 100], 160) === 2, "metade de baixo: depois");
check(dropAt([0, 100, 200], [100, 100, 100], 290) === 3, "fim da lista");

if (failures.length) {
  console.error(`pdf-pages: ${failures.length} falha(s):\n- ${failures.join("\n- ")}`);
  process.exit(1);
}
console.log("pdf-pages: ok");
