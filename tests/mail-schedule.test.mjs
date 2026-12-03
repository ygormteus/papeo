// Testa as horas do envio agendado (spec 41, `src/lib/mail/schedule.ts`): `pnpm test`.
const s = await import("../src/lib/mail/schedule.ts");

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);
const secs = (d) => Math.floor(d.getTime() / 1000);

// Quarta, 25 nov. 2026, 14:10 (hora local).
const wed = new Date(2026, 10, 25, 14, 10);
const list = s.scheduleTimes(wed);
check(list.length === 3, `três atalhos: ${list.length}`);
check(list[0].at === secs(new Date(2026, 10, 25, 20, 0)), "hoje à noite 20h");
check(list[1].at === secs(new Date(2026, 10, 26, 8, 0)), "amanhã 8h");
check(list[2].at === secs(new Date(2026, 10, 30, 8, 0)), "segunda 8h");
// Às 19h50: "hoje à noite" já não faz sentido.
check(s.scheduleTimes(new Date(2026, 10, 25, 19, 50)).length === 2, "sem hoje à noite perto das 20h");
// Domingo: a segunda de amanhã já é o "amanhã"; o atalho vai para a outra.
const sun = s.scheduleTimes(new Date(2026, 10, 29, 10, 0));
check(sun.at(-1).at === secs(new Date(2026, 11, 7, 8, 0)), "domingo: segunda da outra semana");

// R2: limites da hora.
const now = secs(wed);
check(s.badTime(now + 30, now) !== null, "menos de 1 min: recusa");
check(s.badTime(now + 60, now) === null, "1 min: ok");
check(s.badTime(now + s.MAX_AHEAD + 1, now) !== null, "mais de 1 ano: recusa");
check(s.badTime(Number.NaN, now) !== null, "hora inválida: recusa");

if (failures.length) {
  console.error("Falhas:\n- " + failures.join("\n- "));
  process.exit(1);
}
console.log("mail-schedule: ok");
