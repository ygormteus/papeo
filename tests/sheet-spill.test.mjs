// Áreas derramadas na janela de planilha (`src/lib/sheet/spill.ts`, spec 45
// R11, R13): qual célula é derramada e qual é a origem. `pnpm test`.
const { spillAt, spillOrigin, mergeSpills } = await import("../src/lib/sheet/spill.ts");

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

const areas = [
  [1, 1, 3, 2],
  [0, 5, 0, 7],
];
check(same(spillAt(areas, 2, 2), [1, 1, 3, 2]), "célula dentro da área");
check(spillAt(areas, 4, 1) === undefined, "célula fora das áreas");
check(spillOrigin(areas, 1, 1) === null, "a origem não é derramada (continua editável)");
check(same(spillOrigin(areas, 3, 2), [1, 1]), "derramada aponta a origem");
check(same(spillOrigin(areas, 0, 7), [0, 5]), "área em linha");
check(spillOrigin([], 0, 0) === null, "sem áreas");

const merged = mergeSpills([[1, 1, 3, 2]], [[1, 1, 3, 2], [5, 5, 6, 5]]);
check(same(merged, [[1, 1, 3, 2], [5, 5, 6, 5]]), "trechos diferentes não repetem a área");

if (failures.length) {
  console.error(failures.map((f) => `✗ ${f}`).join("\n"));
  process.exit(1);
}
console.log("sheet-spill: ok");
