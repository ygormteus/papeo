// Busca global (spec 47): normalizar, juntar, deduplicar, limites e fila
// de buscas no servidor. `pnpm test`.
const gs = await import("../src/lib/globalSearch.ts");

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);

const msg = (uid, subject, date, extra = {}) => ({
  uid,
  subject,
  date,
  from: { name: "Ana Souza", email: "ana@exemplo.com" },
  to: [{ name: "Você", email: "voce@exemplo.com" }],
  seen: true,
  flagged: false,
  answered: false,
  size: 1,
  preview: "Segue a proposta",
  hasAttachments: false,
  ...extra,
});

// R5: sem acento e sem caixa.
check(gs.normalize("Ação PROPOSTA") === "acao proposta", "normalize");
check(gs.matches(gs.normalize("acao"), "Reunião de AÇÃO"), "matches sem acento");
check(!gs.matches("", "qualquer"), "busca vazia não bate");

// R10: corte em 200.
check(gs.clipQuery("  " + "x".repeat(300) + "  ").length === 200, "corte em 200");

// R8: lista guardada por remetente, destinatário, assunto ou prévia.
const cache = {
  folders: [],
  lists: [
    { path: "INBOX", total: 3, validity: 7, messages: [msg(1, "Proposta revisada", 100), msg(2, "Fotos", 200), msg(3, "Outra", 50, { preview: "nada" , from: { name: "Bia", email: "bia@x.com" } })] },
    { path: "Enviados", total: 1, validity: 9, messages: [msg(5, "Re: orçamento", 300, { to: [{ name: "Carlos Lima", email: "carlos@x.com" }] })] },
  ],
};
const local = gs.mailFromCache("svc-1", cache, "PROPOSTA");
const prepared = gs.prepareMail("svc-1", cache);
for (const query of ["PROPOSTA", "Ana", "orcamento", "carlos", "  ", "x".repeat(300), "FotosSegue", "voce@"]) {
  check(JSON.stringify(prepared(query)) === JSON.stringify(gs.mailFromCache("svc-1", cache, query)), "índice local: " + query);
}
check(prepared("Fotos")[0].message === cache.lists[0].messages[1], "índice sem cópia da mensagem");
check(local.length === 3 && local.every((h) => h.source === "cache"), `cache: prévia e assunto (${local.length})`);
check(gs.mailFromCache("svc-1", cache, "carlos").length === 1, "cache: destinatário");
check(gs.mailFromCache("svc-1", cache, "orcamento")[0]?.validity === 9, "cache: geração da lista");
check(gs.mailFromCache("svc-1", cache, "   ").length === 0, "cache: vazio");

// R9: junta sem repetir, servidor vale, mais novo primeiro.
const server = [
  { serviceId: "svc-1", folder: "INBOX", validity: 8, message: msg(1, "Proposta revisada", 100), source: "server" },
  { serviceId: "svc-1", folder: "INBOX", validity: 8, message: msg(9, "Proposta nova", 900), source: "server" },
  { serviceId: "svc-2", folder: "INBOX", validity: 8, message: msg(1, "Proposta de outra conta", 10), source: "server" },
];
const merged = gs.mergeMail(local, server);
check(merged.length === 5, `merge sem duplicar (${merged.length})`);
check(merged[0].message.uid === 9, "mais novo primeiro");
check(merged.find((h) => h.serviceId === "svc-1" && h.message.uid === 1)?.source === "server", "servidor vale");

// R3: limite de 5 e "ver mais".
const ten = Array.from({ length: 10 }, (_, i) => i);
const lim = gs.limitGroup(ten, false);
check(lim.shown.length === 5 && lim.more === 5, "limite 5");
check(gs.limitGroup(ten, true).shown.length === 10, "ver mais");
check(gs.limitGroup([1, 2], false).more === 0, "sem ver mais");
check(gs.GROUPS.join() === "mail,talk,docs,tasks,notes", "ordem dos grupos");

// R14: salas pelo nome e pela última mensagem.
const rooms = [
  { token: "a", name: "Equipe", activity: 1, last: { author: "Bia", text: "Subi o relatório", own: false } },
  { token: "b", name: "Relatórios", activity: 5, last: null },
  { token: "c", name: "Carlos", activity: 9, last: { author: "C", text: "oi", own: false } },
];
const talk = gs.talkMatches(rooms, "relatorio");
check(talk.map((r) => r.token).join() === "b,a", "talk: nome e última mensagem, mais recente primeiro");

// R6: documentos pelo nome.
const docs = [
  { path: "/a/Orçamento.xlsx", name: "Orçamento.xlsx", dir: "/a", at: 1, exists: true, kind: "sheet" },
  { path: "/b/contrato.pdf", name: "contrato.pdf", dir: "/b", at: 2, exists: false, kind: "pdf" },
];
check(gs.docMatches(docs, "orcamento").length === 1, "docs sem acento");
check(gs.docMatches(docs, "CONTRATO")[0]?.exists === false, "docs: o que sumiu também aparece");

// R9: mínimo de 3 letras para o servidor.
check(!gs.wantsServer(" ab ") && gs.wantsServer("abc"), "mínimo de 3");

// R12: no máximo 2 ao mesmo tempo; cancelar descarta as que não começaram.
const q = gs.taskQueue(2);
let peak = 0;
let started = 0;
const resolvers = [];
for (let i = 0; i < 5; i++) {
  q.push(
    () =>
      new Promise((resolve) => {
        started++;
        peak = Math.max(peak, q.running);
        resolvers.push(resolve);
      }),
  );
}
check(q.running === 2 && q.waiting === 3 && started === 2, "fila: 2 correndo, 3 esperando");
resolvers.shift()();
await new Promise((r) => setTimeout(r, 0));
check(started === 3, "fila: a próxima começa quando uma termina");
q.cancel();
resolvers.splice(0).forEach((r) => r());
await new Promise((r) => setTimeout(r, 0));
check(started === 3 && peak <= 2, "fila: cancelar descarta as que não começaram");

if (failures.length) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("busca global ok");
