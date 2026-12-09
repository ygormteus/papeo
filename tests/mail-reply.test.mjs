// Testa os destinatários da resposta (spec 09, R19–R21,
// `src/lib/mail/recipients.ts`): `pnpm test`.
const { replyRecipients } = await import("../src/lib/mail/recipients.ts");

const failures = [];
const a = (email) => ({ email });
const emails = (list) => list.map((x) => x.email).join(",");
const check = (name, got, to, cc) => {
  const text = `${emails(got.to)} | ${emails(got.cc)}`;
  if (text !== `${to} | ${cc}`) failures.push(`${name}: ${text}`);
};
const me = ["ana@x.com"];

// Mensagem de outra pessoa: responde a quem escreveu; "todos" leva os demais em cópia, sem a própria pessoa.
const received = { from: [a("bia@x.com")], replyTo: [], to: [a("ana@x.com"), a("caio@x.com")], cc: [a("dani@x.com")] };
check("responder", replyRecipients(received, false, me), "bia@x.com", "");
check("todos", replyRecipients(received, true, me), "bia@x.com", "caio@x.com,dani@x.com");

// O endereço da pessoa em outra caixa (maiúsculas) continua sendo ela.
check(
  "caixa",
  replyRecipients({ ...received, to: [a("Ana@X.com"), a("caio@x.com")] }, true, me),
  "bia@x.com",
  "caio@x.com,dani@x.com",
);

// Reply-To manda na resposta; quem está nele não repete em cópia, em qualquer caixa.
check(
  "reply-to",
  replyRecipients({ ...received, replyTo: [a("Lista@x.com")], to: [a("lista@x.com"), a("ana@x.com")] }, true, me),
  "Lista@x.com",
  "dani@x.com",
);

// Mensagem que a própria pessoa enviou (Enviados, ou a dela na conversa):
// vai para quem recebeu, não de volta para ela.
const sent = { from: [a("ana@x.com")], replyTo: [], to: [a("bia@x.com"), a("caio@x.com")], cc: [a("dani@x.com"), a("ana@x.com")] };
check("minha", replyRecipients(sent, false, me), "bia@x.com,caio@x.com", "");
check("minha, todos", replyRecipients(sent, true, me), "bia@x.com,caio@x.com", "dani@x.com");
// Enviada só com cópias (sem "Para"): a resposta vai para quem recebeu em cópia.
check("minha, só cc", replyRecipients({ from: [a("ana@x.com")], replyTo: [], to: [], cc: [a("bia@x.com"), a("ana@x.com")] }, true, me), "bia@x.com", "");
// Enviada só para si mesma: continua indo para ela.
check("para mim", replyRecipients({ from: [a("ana@x.com")], replyTo: [], to: [a("ana@x.com")], cc: [] }, true, me), "ana@x.com", "");

// Outros endereços da pessoa (apelidos) ficam fora da cópia e contam como "minha".
const mine = ["ana@x.com", "fiscal@x.com"];
check(
  "apelido",
  replyRecipients({ from: [a("bia@x.com")], replyTo: [], to: [a("Fiscal@x.com"), a("caio@x.com")], cc: [] }, true, mine),
  "bia@x.com",
  "caio@x.com",
);
check(
  "apelido, minha",
  replyRecipients({ from: [a("fiscal@x.com")], replyTo: [], to: [a("bia@x.com")], cc: [a("ana@x.com")] }, true, mine),
  "bia@x.com",
  "",
);

// Repetidos saem uma vez só; endereço vazio é ignorado.
check(
  "repetidos",
  replyRecipients({ from: [a("bia@x.com")], replyTo: [], to: [a("caio@x.com"), a("CAIO@x.com"), a("")], cc: [a("caio@x.com"), a("bia@x.com")] }, true, me),
  "bia@x.com",
  "caio@x.com",
);

if (failures.length) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("mail-reply: ok");
