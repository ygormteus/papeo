// Conferência antes de enviar (spec 72) e lembrete do convite (spec 74): `pnpm test`.
import assert from "node:assert/strict";
const { checkSend, CROWD } = await import("../src/lib/mail/check.ts");
const { eventTask } = await import("../src/lib/mail/invitation.ts");

const mail = (o) => ({ from: "eu@empresa.com.br", subject: "Oi", to: [], cc: [], bcc: [], ...o });
const people = (n, d = "empresa.com.br") => Array.from({ length: n }, (_, i) => `p${i}@${d}`);

// R1: assunto vazio ou só espaços.
assert.equal(checkSend(mail({ subject: "  ", to: ["a@x.com"] })).noSubject, true);
assert.equal(checkSend(mail({ to: ["a@x.com"] })).noSubject, false);

// R2: conta Para e Cc, sem repetidos, sem a própria pessoa; Cco não conta.
assert.equal(checkSend(mail({ to: people(CROWD - 1), cc: ["P0@empresa.com.br", "eu@empresa.com.br"] })).crowd, 0);
assert.equal(checkSend(mail({ to: people(CROWD - 1), cc: ["Ana <ana@empresa.com.br>"] })).crowd, CROWD);
assert.equal(checkSend(mail({ bcc: people(30) })).crowd, 0);

// R3: colegas e gente de fora no mesmo e-mail (também em Cco).
const mixed = mail({ to: ["Bia <bia@filial.empresa.com.br>"], bcc: ["cli@outra.com.br"] });
assert.deepEqual(checkSend(mixed).outside, ["cli@outra.com.br"]);
assert.deepEqual(checkSend(mail({ to: ["cli@outra.com.br"] })).outside, []);
assert.deepEqual(checkSend(mail({ to: ["eu2@empresa.com.br", "cli@outra.com.br"] }), [], ["eu2@empresa.com.br"]).outside, []);
for (const from of ["eu@gmail.com", "eu@yahoo.com.br", "eu@outlook.com", "eu@uol.com.br"])
  assert.deepEqual(checkSend(mail({ from, to: [`b@${from.split("@")[1]}`, "cli@outra.com.br"] })).outside, [], from);

// R4: quem já estava na conversa não é novidade; o acrescentado é.
assert.deepEqual(checkSend(mixed, ["CLI@outra.com.br"]).outside, []);
assert.deepEqual(checkSend(mail({ to: ["bia@empresa.com.br", "a@outra.com", "b@nova.com"] }), ["a@outra.com"]).outside, ["b@nova.com"]);
assert.equal(checkSend(mail({ to: people(20) }), people(20)).crowd, 0);

// Lembrete do convite (spec 74, R4 e R5).
const inv = (o) => ({ title: "Reunião", location: "", start: "20270105T100000", zone: "", end: "", endZone: "", recurring: false, cancelled: false, ...o });
const now = new Date(2027, 0, 5, 8);
const at = (h, m) => new Date(2027, 0, 5, h, m).getTime() / 1000;
const task = (o, when = now) => eventTask(inv(o), "(sem título)", when);
assert.deepEqual(task({}), { text: "Reunião", due: "2027-01-05", remindAt: at(9, 45) });
assert.equal(task({}, new Date(2027, 0, 5, 9, 50)).remindAt, at(10, 0));
assert.equal(task({}, new Date(2027, 0, 5, 10, 0)), null);
assert.equal(task({ cancelled: true }), null);
assert.equal(task({ start: "20270105T100000", zone: "Fuso Estranho" }), null);
assert.deepEqual(task({ title: " ", start: "20270105" }), { text: "(sem título)", due: "2027-01-05" });
assert.equal(task({ start: "20270104" }), null);

console.log("Conferência antes de enviar: ok");
