// Testa o agrupamento em conversas do leitor (spec 40, `src/lib/mail/threads.ts`): `pnpm test`.
const th = await import("../src/lib/mail/threads.ts");

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);
const DAY = 86400;
const base = 1_800_000_000;
const msg = (uid, extra = {}) => ({
  uid,
  from: { name: "A", email: "a@x" },
  to: [],
  cc: [],
  subject: "Assunto",
  date: base + uid * 60,
  seen: true,
  flagged: false,
  answered: false,
  size: 1,
  preview: "",
  hasAttachments: false,
  messageId: `<m${uid}@x>`,
  ...extra,
});
const uidsOf = (threads) => threads.map((t) => t.uids.join(","));

// groups_by_references_chain: 3 → 2 → 1 por In-Reply-To/References,
// mesmo com assuntos diferentes; 4 fica sozinha.
{
  const list = [
    msg(4, { subject: "Outro" }),
    msg(3, { subject: "Re: x", inReplyTo: "<m2@x>", references: ["<m1@x>", "<m2@x>"], seen: false }),
    msg(2, { subject: "Re: y", inReplyTo: "<m1@x>", hasAttachments: true }),
    msg(1, { subject: "z" }),
  ];
  const t = th.group(list, 7);
  check(JSON.stringify(uidsOf(t)) === JSON.stringify(["4", "3,2,1"]), `groups_by_references_chain: ${uidsOf(t)}`);
  check(t[1].unread && t[1].attachments && t[1].latest.uid === 3, "groups_by_references_chain: negrito, clipe e a mais nova");
  // Cadeia que passa por uma mensagem só citada em References.
  const chain = th.group([msg(9, { references: ["<m5@x>"] }), msg(5)]);
  check(chain.length === 1, "groups_by_references_chain: por References");
}

// groups_by_gm_thrid: o mesmo X-GM-THRID junta, mesmo sem cabeçalhos.
{
  const t = th.group([msg(3, { thread: "77", subject: "a" }), msg(2, { thread: "88", subject: "a" }), msg(1, { thread: "77", subject: "b" })]);
  check(JSON.stringify(uidsOf(t)) === JSON.stringify(["3,1", "2"]), `groups_by_gm_thrid: ${uidsOf(t)}`);
}

// groups_by_subject_within_30_days: sem In-Reply-To/References, assunto
// igual sem prefixos e datas a até 30 dias.
{
  const t = th.group([
    msg(3, { subject: "RES: Fatura", date: base + 20 * DAY }),
    msg(2, { subject: "Fatura", date: base }),
    msg(1, { subject: "Fatura", date: base - 40 * DAY }),
  ]);
  check(JSON.stringify(uidsOf(t)) === JSON.stringify(["3,2", "1"]), `groups_by_subject_within_30_days: ${uidsOf(t)}`);
  // A janela conta da primeira mensagem da conversa: um assunto repetido a
  // cada 20 dias não encadeia sem fim (revisão, baixo (e)).
  const monthly = th.group([
    msg(4, { subject: "Relatório", date: base + 60 * DAY }),
    msg(3, { subject: "Relatório", date: base + 40 * DAY }),
    msg(2, { subject: "Relatório", date: base + 20 * DAY }),
    msg(1, { subject: "Relatório", date: base }),
  ]);
  check(JSON.stringify(uidsOf(monthly)) === JSON.stringify(["4,3", "2,1"]), `subject_window_from_first: ${uidsOf(monthly)}`);
  check(th.normalizeSubject("Re: RES: Fwd: ENC:  AW: Olá  mundo") === "olá mundo", "normalizeSubject");
  // Mensagem com In-Reply-To não entra pela regra do assunto.
  const t2 = th.group([msg(2, { subject: "Re: Fatura", inReplyTo: "<nao@carregada>" }), msg(1, { subject: "Fatura" })]);
  check(t2.length === 2, "groups_by_subject_within_30_days: só sem cabeçalhos");
}

// O assunto sozinho não identifica o cliente. Nomes, aliases próprios e
// encaminhamentos não devem produzir uma seleção coletiva acidental.
{
  const ana = { name: "Ana", email: "ana@example.com" };
  const outra = { ...ana, email: "ana@outro.example" };
  const eu = { name: "Eu", email: "eu@example.com" };
  const alias = { ...eu, email: "loja@example.com" };
  const own = [eu.email, alias.email];
  const original = msg(1, { subject: "Orçamento", from: ana, to: [eu] });
  const count = (extra) => th.group([msg(2, { ...original, uid: 2, messageId: "<b@x>", ...extra }), original], 5, own).length;
  check(count({ from: outra }) === 2, "separa clientes homônimos");
  check(count({ from: alias, to: [ana], subject: "Re: Orçamento" }) === 1, "resposta pelo alias");
  check(count({ from: alias, to: [outra] }) === 2, "separa enviados a clientes distintos");
  check(count({ to: [eu, outra] }) === 2, "não junta listas de destinatários diferentes");
  check(count({ from: { name: "Ana", email: "" } }) === 2, "sem endereço confiável");
  check(count({ subject: "Enc: Orçamento" }) === 2, "encaminhamento sem vínculo");
  check(count({ incompleteParticipants: true }) === 2, "não mistura remetentes com coautores diferentes");
  check(count({ incompleteParticipants: true, inReplyTo: original.messageId }) === 1, "coautoria preserva referências explícitas");
  check(count({ cc: [outra] }) === 2, "a pessoa em cópia mudou");
  check(count({ cc: [alias] }) === 1, "cópia para o próprio alias");
  check(count({ cc: undefined }) === 2, "lista antiga sem Cc não presume participantes");
  check(count({ cc: new Array(100).fill(ana) }) === 2, "Cc no limite pode ter sido cortado");
  for (const prefix of ["Re[2]: Fwd:", "RE：RES[3]：enc：", "Antw: WG:", "Re: Sv: Tr [9]:"]) {
    check(count({ subject: prefix + " Orçamento" }) === 2, "encaminhamento combinado " + prefix);
    check(th.normalizeSubject(prefix + " Orçamento") === "orçamento", "normalização " + prefix);
  }
  check(count({ from: outra, inReplyTo: original.messageId }) === 1, "referência explícita tem precedência");
}

// empty_subject_never_groups.
{
  const t = th.group([msg(2, { subject: "" }), msg(1, { subject: "Re:" })]);
  check(t.length === 2, "empty_subject_never_groups");
}

// Lista guardada sem os campos novos (R17): não agrupa.
{
  const old = (uid) => {
    const m = msg(uid);
    delete m.messageId;
    return m;
  };
  check(th.group([old(2), old(1)]).length === 2, "lista sem os campos novos fica plana");
}

// new_generation_drops_groups: a chave leva a geração; a mesma conversa em
// outra geração nunca tem a mesma chave.
{
  const list = [msg(2, { inReplyTo: "<m1@x>" }), msg(1)];
  const a = th.group(list, 7);
  const b = th.group(list, 8);
  check(a.length === 1 && b.length === 1 && a[0].key !== b[0].key, "new_generation_drops_groups");
}

// Mais levas (R11): a mais antiga entra na conversa já mostrada, sem mudar a
// ordem nem repetir mensagem.
{
  const first = [msg(10, { inReplyTo: "<m3@x>" }), msg(9, { subject: "B" })];
  const before = th.group(first);
  const after = th.group([...first, msg(3)]);
  check(before[0].latest.uid === 10 && after[0].latest.uid === 10, "mais levas: a ordem fica");
  check(JSON.stringify(uidsOf(after)) === JSON.stringify(["10,3", "9"]), `mais levas: ${uidsOf(after)}`);
  check(new Set(after.flatMap((t) => t.uids)).size === 3, "mais levas: sem repetir");
}

if (failures.length) {
  console.error("Falhas:\n- " + failures.join("\n- "));
  process.exit(1);
}
console.log("mail-threads: ok");
