// Adiar um e-mail (spec 68, `src/lib/communication/snooze.ts`): `pnpm test`.
import assert from "node:assert/strict";
const { badSnooze, snoozeKey, snoozeTimes, snoozedIn, splitSnoozed, SNOOZE_MAX } = await import("../src/lib/communication/snooze.ts");

const at = (y, m, d, h, min = 0) => new Date(y, m - 1, d, h, min).getTime();
const times = (d) => snoozeTimes(new Date(d)).map((t) => t.at);
// Quarta às 10h20: hoje 13h, amanhã 8h, segunda 8h.
assert.deepEqual(times(at(2026, 12, 30, 10, 20)), [at(2026, 12, 30, 13), at(2026, 12, 31, 8), at(2027, 1, 4, 8)]);
// Tarde da noite: sem "mais tarde hoje".
assert.deepEqual(times(at(2026, 12, 30, 19)), [at(2026, 12, 31, 8), at(2027, 1, 4, 8)]);
// Domingo: a segunda já é o amanhã; oferece a seguinte.
assert.deepEqual(times(at(2027, 1, 3, 20)), [at(2027, 1, 4, 8), at(2027, 1, 11, 8)]);

assert.equal(badSnooze(1000, 999), null);
assert.ok(badSnooze(999, 999) && badSnooze(NaN, 0) && badSnooze(SNOOZE_MAX + 1, 0));

const row = (uid, due, extra = {}, key = snoozeKey(String(uid))) => ({
  key,
  revision: 1,
  data: {
    kind: "follow",
    origin: { kind: "mail", folder: "INBOX", uid, validity: 7, messageId: null, peer: null },
    title: "x",
    person: "",
    labels: [],
    state: "snoozed",
    due,
    created: 0,
    ...extra,
  },
});
const rows = [
  row(3, 300),
  row(1, 100),
  row(2, 200),
  row(4, 50, { state: "done" }),
  row(5, 50, {}, "manual"), // Pendência adiada à mão: a mensagem fica na lista.
  { key: "snooze-t", revision: 1, data: { kind: "template", title: "", subject: "", body: "" } },
];
const uids = (list) => list.map((s) => s.data.origin.uid);
assert.deepEqual(uids(snoozedIn(rows, "INBOX", 7)), [1, 2, 3]);
// Outra geração, outra pasta ou geração desconhecida: nada escondido (R5).
assert.deepEqual(snoozedIn(rows, "INBOX", 8), []);
assert.deepEqual(snoozedIn(rows, "INBOX", null), []);
assert.deepEqual(snoozedIn(rows, "Outra", 7), []);
// Voltam na hora certa, a mais recente no topo (R3).
const { back, waiting } = splitSnoozed(snoozedIn(rows, "INBOX", 7), 200);
assert.deepEqual([uids(back), uids(waiting)], [[2, 1], [3]]);
console.log("mail-snooze: ok");
