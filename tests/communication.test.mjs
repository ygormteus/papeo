// Casos sintéticos. Nenhum login, envio, modelo ou acesso de rede.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { networks, destination, isChannel } from "../src/lib/social.ts";
import { recentText, cleanTask, MAX_INPUT } from "../src/lib/communication/assist.ts";
import {
  editingAccount,
  fingerprint,
  protectEditor,
  equalOrigin,
  labelList,
  scopeOf,
  matchesScope,
  sameIdentity,
  items,
  createItem,
  phaseAt,
} from "../src/lib/communication/records.ts";
import {
  conversation,
  defaults,
  forgotAttachment,
  mailHits,
  mailOrigin,
  matchesRule,
  replyTo,
  restoreFilters,
  selectMail,
} from "../src/lib/communication/mail.ts";
import { instant, invitationTime } from "../src/lib/mail/invitation.ts";

const account = {
  id: "svc-a",
  session: "part-1",
  name: "Equipe",
  url: "https://mail.example.org/",
  inMode: true,
  mail: { user: "ana@example.org", host: "imap.example.org", port: 993, aliases: ["ana+loja@example.org"] },
};
const other = { ...account, id: "svc-b", mail: { ...account.mail, user: "equipe@example.org" } };
const owner = scopeOf(account);
protectEditor(account.id, fingerprint(account));
assert(editingAccount(account.id));
assert(editingAccount(account.id, { ...account, inMode: false }));
assert(!editingAccount(account.id, { ...account, mail: other.mail }));
assert(!editingAccount(account.id, { ...account, session: "part-2" }));
protectEditor(account.id, null);
assert(!editingAccount(account.id));
assert.equal(matchesScope(account, owner), true);
// O modo suprime ações enquanto o editor continua preso à sua conta.
assert.equal(sameIdentity({ ...account, inMode: false }, owner), true);
assert.equal(sameIdentity({ ...account, session: "part-2", inMode: false }, owner), false);
assert.equal(sameIdentity({ ...account, mail: other.mail }, owner), false);
for (const change of [
  other,
  { ...account, inMode: false },
  { ...account, url: "https://example.org/" },
  { ...account, session: "part-2" },
  ...["host", "user", "port"].map((key) => ({
    ...account,
    mail: { ...account.mail, [key]: key === "port" ? 143 : "outro" },
  })),
])
  assert.equal(matchesScope(change, owner), false);

const ana = { name: "Ana", email: account.mail.user };
const peer = { name: "João", email: "joao@loja.example.org" };
const date = Math.floor(new Date(2026, 11, 25, 23, 59, 59).getTime() / 1000);
const original = {
  uid: 42,
  from: ana,
  to: [peer],
  subject: "Orçamento",
  date: date - 5,
  size: 4000,
  seen: true,
  answered: false,
  flagged: true,
  preview: "Rever preço",
  hasAttachments: false,
  messageId: "<sent@example.org>",
};
const answer = {
  ...original,
  from: peer,
  to: [ana],
  date,
  size: 6 * 1024,
  subject: "Re: Orçamento",
  seen: false,
  hasAttachments: true,
  inReplyTo: original.messageId,
  messageId: "<reply@loja.example.org>",
  automated: false,
};
const folders = [
  { path: "INBOX", role: "inbox" },
  { path: "Saída", role: "sent" },
  { path: "Geral", role: "all" },
];
const cache = {
  folders,
  lists: [
    {
      path: "INBOX",
      validity: 9,
      messages: [
        answer,
        {
          ...answer,
          uid: 90,
          date: date + 1,
          subject: "Re: Orçamento",
          messageId: "<sem-vinculo@teste>",
          inReplyTo: null,
        },
      ],
    },
    { path: "Saída", validity: 7, messages: [original] },
    { path: "Geral", validity: 5, messages: [{ ...answer, uid: 33 }] },
  ],
};
const before = structuredClone(cache);
const rule = { field: "domain", pattern: "@loja.example.org", label: "Loja" };
const hits = mailHits(account, cache, [rule, rule]);
const all = hits.concat(mailHits(other, cache, []));
assert.equal(new Set(all.map((h) => h.key)).size, 8);
assert.deepEqual(cache, before);
assert.equal(matchesRule(answer, { ...rule, pattern: "example.org" }), false);
assert.equal(matchesRule(answer, { ...rule, pattern: "joao@loja.example.org", field: "sender" }), true);
assert.equal(matchesRule(answer, { ...rule, pattern: "orcaMENTO", field: "subject" }), true);
assert.deepEqual(hits[0].tags, ["Loja"]);
const f = {
  ...defaults(),
  query: "orcamento preco",
  person: "@loja.example.org",
  files: true,
  from: "2026-12-25",
  until: "2026-12-25",
  status: "unread",
  minKb: "6",
  maxKb: "6",
  tag: "Loja",
};
assert.deepEqual(selectMail(all, f), [hits[0]]);
assert.deepEqual(selectMail(all, { ...f, person: "@example.org.evil" }), []);
assert.equal(selectMail(all, { ...defaults(), folder: "/Saída" }).length, 2);
assert.deepEqual(restoreFilters(JSON.stringify(f)), f);
for (const broken of [
  "{",
  "null",
  "[]",
  JSON.stringify({ ...f, status: "inventado" }),
  JSON.stringify({ ...f, files: "false" }),
])
  assert.equal(restoreFilters(broken), null);
const sent = hits[2];
assert.deepEqual(conversation(sent, all), [sent, hits[0]]);
const o = mailOrigin(sent);
assert.equal(o.peer, peer.email);
assert.equal(mailOrigin({ ...sent, validity: 0 }), null);
assert.ok(!equalOrigin(o, { ...o, validity: o.validity + 1 }));
assert.ok(!equalOrigin(o, { ...o, folder: "outra" }));
assert.ok(!equalOrigin({ kind: "site" }, { kind: "site" }));

const waiting = { state: "waiting", origin: o, due: 1000 };
assert.equal(forgotAttachment("Re: Segue anexo", "Recebido", 0), false);
assert.equal(forgotAttachment("Re: Segue anexo", "Segue em anexo a nova versão.", 0), true);
for (const patch of [
  { url: "https://outro.example.org/" },
  { inMode: false },
  { mail: { ...account.mail, user: "outra@example.org" } },
  { mail: { ...account.mail, host: "outro.example.org" } },
]) {
  const stale = mailHits({ ...account, ...patch }, cache, []);
  assert.equal(replyTo(account, waiting, stale), undefined);
  assert.equal(replyTo(account, waiting, [sent, stale[0]]), undefined);
  assert.deepEqual(conversation(sent, [sent, ...stale]), [sent]);
}
assert.equal(replyTo(account, waiting, all), hits[0]);
assert.equal(replyTo(account, { ...waiting, origin: { ...o, validity: 17 } }, all), undefined);
assert.equal(replyTo(account, waiting, mailHits(other, cache, [])), undefined);
assert.equal(replyTo(account, waiting, mailHits({ ...account, session: "nova" }, cache, [])), undefined);
for (const patch of [
  { automated: true },
  { automated: undefined },
  { subject: "Out of office" },
  { subject: "Resposta automática: orçamento" },
  { from: ana },
  { from: { email: "outra@loja.example.org" } },
  { inReplyTo: null },
  { date: date - 100 },
  { messageId: original.messageId },
])
  assert.equal(replyTo(account, waiting, [sent, { ...hits[0], message: { ...answer, ...patch } }]), undefined);
assert.equal(
  replyTo(account, waiting, [
    sent,
    { ...hits[0], message: { ...answer, inReplyTo: null, references: [o.messageId] } },
  ])?.key,
  hits[0].key,
);
assert.equal(
  replyTo({ ...account, mail: { ...account.mail, aliases: [peer.email] } }, waiting, all),
  undefined,
);
assert.equal(phaseAt(waiting, 999), "waiting");
assert.equal(phaseAt(waiting, 1000), "reply");
assert.equal(phaseAt({ ...waiting, state: "snoozed" }, 1001), "reply");
assert.equal(phaseAt({ ...waiting, state: "done" }, 1001), "done");
assert.deepEqual(labelList("Loja, urgente, Loja, , "), ["Loja", "urgente"]);
assert.equal(items([createItem({ kind: "inbox", included: false }, "inbox")], "inbox")[0].data.included, false);
assert.equal(forgotAttachment("", "Em anexo envio o PDF.", 0), true);
assert.equal(forgotAttachment("", "I attached the proposal.", 1), false);
assert.equal(forgotAttachment("", "Vou verificar.\n> Segue o anexo.\n-- \nAnexos", 0), false);
assert.equal(forgotAttachment("", "ok\nEm 02/02, Ana escreveu:\nSegue anexo.", 0), false);

assert.equal(networks.length, 7);
for (const n of networks) {
  assert.equal(destination({ kind: "custom", url: n.url }), n);
  assert.equal(destination({ kind: "custom", url: n.url + "?via=outro" }), undefined);
}
assert.equal(
  destination({ kind: "discord", url: "https://discord.com/app" }).url,
  "https://discord.com/channels/@me",
);
assert.equal(isChannel("https://discord.com/channels/@me/1234567"), true);
assert.equal(isChannel("https://discord.com/channels/456/123"), true);
for (const bad of [
  "http://discord.com/channels/1/2",
  "https://discord.com.evil.test/channels/1/2",
  "https://discord.com/channels/0/1",
  "https://discord.com/channels/1/2?q=x",
  "https://discord.com/channels/@me/2/3",
  "https://discord.com/channels/@me/2#x",
  "https://discord.com/channels/12/123456789012345678901",
])
  assert.equal(isChannel(bad), false);
assert.equal(instant("20270106T093000", "America/Fortaleza").toISOString(), "2027-01-06T12:30:00.000Z");
assert.equal(instant("20270706T093000", "Europe/Paris").toISOString(), "2027-07-06T07:30:00.000Z");
assert.equal(instant("20270106T093000Z", "").toISOString(), "2027-01-06T09:30:00.000Z");
assert.equal(instant("20260308T023000", "America/New_York"), null);
assert.equal(instant("20270230", ""), null);
assert.equal(instant("20270106T093000", "Fuso/Inventado"), null);
assert.equal(
  invitationTime({ start: "20261225", end: "20261226" }, "pt-BR"),
  invitationTime({ start: "20261225" }, "pt-BR"),
);
const transcript = recentText(
  [
    { text: "a", fromMe: true, sender: "555555", quote: { text: "privado" } },
    { text: "privado", revoked: true },
    { text: "privado", files: [{}] },
    { text: "privado", system: true },
    { text: "privado", viewOnce: true },
    { text: "privado", kind: "image" },
    { text: "b", kind: "text" },
  ],
  "Eu",
  "Participante",
);
assert.equal(transcript, "Eu: a\nParticipante: b");
assert.equal(recentText([{ text: "x".repeat(10_000) }], "a", "b").length, MAX_INPUT);
assert.equal(
  recentText(
    Array.from({ length: 99 }, (_, i) => ({ text: String(i) })),
    "a",
    "b",
  ).split("\n").length,
  20,
);
assert.equal(cleanTask("  1. Enviar a proposta "), "Enviar a proposta");
const transport = readFileSync(new URL("../src-tauri/src/assistant.rs", import.meta.url), "utf8");
assert.deepEqual(
  [...transport.matchAll(/https?:\/\/[^"]+/g)].map((v) => v[0]).sort(),
  ["generate", "show", "tags"].map((path) => "http://127.0.0.1:11434/api/" + path),
);
for (const name of [
  "no_proxy()",
  "Policy::none()",
  "retry::never()",
  "models.contains(model)",
  "bounded(",
  "Abortable::new",
])
  assert.ok(transport.includes(name), name);
console.log("Comunicação: contas, filtros, prazos, vínculos, anexos, calendário, redes e assistente local OK");
