// Testa quantos anexos cabem na linha recolhida (spec 63,
// `src/lib/mail/attachments.ts`): `pnpm test`.
import assert from "node:assert/strict";
const { fitting } = await import("../src/lib/mail/attachments.ts");

assert.equal(fitting([], 100, 6, 40), 0, "sem anexos");
assert.equal(fitting([100, 100], 206, 6, 40), 2, "cabem todos, sem reservar o +N");
assert.equal(fitting([100, 100], 205, 6, 40), 1, "falta 1 px: reserva o +N");
assert.equal(fitting([100, 100, 100], 252, 6, 40), 2, "dois e o +N no limite");
assert.equal(fitting([100, 100, 100], 251, 6, 40), 1, "um a menos sem lugar para o +N");
assert.equal(fitting([260, 20], 120, 6, 40), 0, "o primeiro não cabe: não pula para o próximo");
assert.equal(fitting([50], 0, 6, 40), 0, "sem largura");

console.log("anexos do editor ok");
