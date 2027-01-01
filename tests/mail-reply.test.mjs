// Testa os destinatários da resposta (spec 09, R19–R21,
// `src/lib/mail/recipients.ts`): `pnpm test`.
const { concludeAddress, replyFrom, replyRecipients } = await import("../src/lib/mail/recipients.ts");
const { replyElsewhere } = await import("../src/lib/mail/suspicious.ts");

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

// De qual endereço responder (spec 67, R2).
const from = (name, m, want) => {
  const got = replyFrom({ from: [a("bia@x.com")], to: [], cc: [], ...m }, "ana@x.com", ["loja@x.com", "fiscal@x.com"]);
  if (got !== want) failures.push(`${name}: ${got}`);
};
from("recebeu no alias", { to: [a("Loja@X.com"), a("caio@x.com")] }, "loja@x.com");
from("alias só em cópia", { to: [a("caio@x.com")], cc: [a("fiscal@x.com")] }, "fiscal@x.com");
from("principal", { to: [a("ana@x.com")], cc: [a("loja@x.com")] }, null);
from("dois dela: dúvida", { to: [a("loja@x.com"), a("fiscal@x.com")] }, null);
from("nenhum (cópia oculta)", { to: [a("lista@y.com")] }, null);
from("enviada pelo alias", { from: [a("loja@x.com")], to: [a("ana@x.com")] }, "loja@x.com");

// Resposta para outro domínio (spec 70, R3).
const away = (name, sender, to, want, extra = {}) => {
  const got = replyElsewhere({ from: [a(sender)], ...extra }, [a(to)])?.email ?? null;
  if (got !== want) failures.push(`${name}: ${got}`);
};
away("mesmo domínio", "bia@x.com", "sac@X.com", null);
away("subdomínio", "bia@mail.empresa.com.br", "sac@empresa.com.br", null);
away("subdomínio curto", "bia@mail.abc.io", "sac@abc.io", null);
away("outro .com.br", "bia@empresa.com.br", "bia@golpe.com.br", "bia@golpe.com.br");
away("outro domínio", "bia@x.com", "bia@gmail.com", "bia@gmail.com");
away("lista", "bia@x.com", "grupo@listas.org", null, { unsubscribe: "mailto:sair@listas.org" });

// Enter num campo de endereços (spec 25, R7): conclui o endereço, nunca um
// nome solto, e não repete a vírgula.
for (const [text, want] of [
  ["a@x.com", "a@x.com, "],
  ["Ana <a@x.com>, b@x.com ", "Ana <a@x.com>, b@x.com, "],
  ['"Souza, Ana" <a@x.com>', '"Souza, Ana" <a@x.com>, '],
  ["a@x.com, ", "a@x.com, "],
  ["a@x.com; ana", "a@x.com; ana"],
  ["ana", "ana"],
  ["", ""],
]) {
  const got = concludeAddress(text);
  if (got !== want) failures.push(`concludeAddress(${JSON.stringify(text)}): ${JSON.stringify(got)}`);
}

if (failures.length) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("mail-reply: ok");
