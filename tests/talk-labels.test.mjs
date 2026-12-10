// Etiquetas do leitor do Talk (spec 60): o que a tela decide sem o backend.
// `src/lib/talkLabels.ts`: `pnpm test`.
const { KEPT_TEXT_MAX, canLabel, keptOf, labelKey, marksOf, toShared } = await import("../src/lib/talkLabels.ts");
const { filterLabels, labelNames } = await import("../src/lib/whatsapp/labels.ts");

let failed = 0;
const check = (ok, name) => {
  if (!ok) {
    failed += 1;
    console.error(`falhou: ${name}`);
  }
};
const same = (a, b, name) => check(JSON.stringify(a) === JSON.stringify(b), `${name}: ${JSON.stringify(a)}`);

// R10: linha do sistema não recebe etiqueta.
check(canLabel({ system: false, id: 7 }), "mensagem comum");
check(!canLabel({ system: true, id: 7 }), "linha do sistema");
check(!canLabel({ system: false, id: 0 }), "sem número");

// R5: a cópia que vai para o backend.
const file = (name) => ({ id: name, name, path: `Talk/${name}`, mime: "", size: 1, preview: false });
const long = "é".repeat(KEPT_TEXT_MAX + 30);
const kept = keptOf({ id: 7, author: "Bia", own: false, time: 100, text: long, files: Array.from({ length: 14 }, (_, i) => file(`a${i}.pdf`)) });
check([...kept.text].length === KEPT_TEXT_MAX, "texto cortado por caracteres");
check(kept.files.length === 10 && kept.files[0] === "a0.pdf", "até dez nomes de arquivo");
same([kept.id, kept.author, kept.own, kept.time, kept.deleted], [7, "Bia", false, 100, false], "campos da cópia");

const label = (room, id, name, at, msg = {}, extra = {}) => ({
  room,
  roomName: "Equipe",
  name,
  note: "",
  at,
  msg: { id, author: "Bia", own: false, time: 50, text: "ISS de março", files: [], deleted: false, ...msg },
  ...extra,
});
const labels = [
  label("equipe01", 7, "ISS", 300),
  label("equipe01", 9, "Folha", 200, { text: "guia.pdf", files: ["guia.pdf"] }),
  label("carlos01", 3, "iss", 100, { author: "Carlos Lima", own: false, text: "segue a guia", files: ["guia.pdf", "recibo.pdf"] }, { roomName: "Carlos Lima", note: "pagar dia 10" }),
  label("saiu0001", 4, "Antiga", 50, { deleted: true, text: "", own: true }, { roomName: "Projeto antigo" }),
];

// R2: marcas da conversa aberta.
const marks = marksOf(labels, "equipe01");
same([...marks.keys()], [7, 9], "marcas da conversa");
check(marksOf(labels, null).size === 0, "sem conversa aberta");
check(labelKey("equipe01", 7) === "equipe01:7", "chave");

// R3: no formato da lista (spec 57).
const names = { equipe01: "Equipe fiscal", carlos01: "Carlos Lima" };
const shared = labels.map((l) => toShared(l, names[l.room]));
same(
  shared.map((l) => [l.key, l.chat, l.chatName, l.group]),
  [
    ["equipe01:7", "equipe01", "Equipe fiscal", true],
    ["equipe01:9", "equipe01", "Equipe fiscal", true],
    ["carlos01:3", "carlos01", "Carlos Lima", false],
    ["saiu0001:4", "saiu0001", "Projeto antigo", true],
  ],
  "conversa: o nome de agora, ou o guardado; a dois não repete quem enviou",
);
same([shared[0].msg.kind, shared[0].msg.text, shared[0].msg.fileName], ["text", "ISS de março", undefined], "só texto");
same([shared[1].msg.kind, shared[1].msg.text, shared[1].msg.fileName], ["document", "", "guia.pdf"], "arquivo sem legenda");
same([shared[2].msg.kind, shared[2].msg.text, shared[2].msg.fileName], ["document", "segue a guia", "guia.pdf, recibo.pdf"], "arquivos com legenda");
same([shared[2].note, shared[0].note], ["pagar dia 10", undefined], "anotação");
same([shared[3].msg.revoked, shared[3].msg.fromMe, shared[3].msg.id], [true, true, "4"], "apagada e própria");
same(labelNames(shared), ["ISS", "Folha", "Antiga"], "nomes sugeridos sem repetir");
same(filterLabels(shared, { name: "ISS" }).map((l) => l.key), ["equipe01:7", "carlos01:3"], "filtro por nome");
same(filterLabels(shared, { query: "recibo" }).map((l) => l.key), ["carlos01:3"], "busca pelo nome do arquivo");
same(filterLabels(shared, { query: "fiscal" }).map((l) => l.key), ["equipe01:7", "equipe01:9"], "busca pela conversa");
same(filterLabels(shared, { chat: "equipe01" }).map((l) => l.key), ["equipe01:7", "equipe01:9"], "só desta conversa");

if (failed) {
  console.error(`talk-labels.test: ${failed} falha(s)`);
  process.exit(1);
}
console.log("talk-labels.test: ok");
