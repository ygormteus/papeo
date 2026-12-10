// Testa as etiquetas em mensagens do leitor do WhatsApp (spec 57;
// `src/lib/whatsapp/labels.ts`): `pnpm test`.
const p = await import("../src/lib/whatsapp/labels.ts");

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);

const ana = "5511987654321@s.whatsapp.net";
const fam = "120363000000000001@g.us";
const label = (name, at, chat, msg, more = {}) => ({
  key: `k${at}`,
  chat,
  name,
  at,
  msg: { id: `m${at}`, fromMe: false, ts: at - 100, kind: "text", ...msg },
  chatName: chat === ana ? "Ana Souza" : "Família",
  group: chat === fam,
  locked: false,
  audioMissing: false,
  ...more,
});
const labels = [
  label("ISS", 100, ana, { kind: "voice", seconds: 14 }),
  label("Folha de pagamento", 300, ana, { text: "Fechamento da folha até dia 5" }, { note: "conferir com o RH" }),
  label("iss", 200, fam, { text: "Guia do imposto de março" }),
  label("Orçamento", 50, fam, { kind: "document", fileName: "Proposta.pdf" }),
];

// R1: nome limpo e dentro do limite.
check(p.cleanName("  ISS \n de   março ") === "ISS de março", `cleanName: ${p.cleanName("  ISS \n de   março ")}`);
check([...p.cleanName("x".repeat(60))].length === p.LABEL_NAME_MAX, "cleanName corta em 40");
check(p.cleanName(" \n ") === "", "cleanName vazio");
check(p.LABEL_NAME_MAX === 40 && p.LABEL_NOTE_MAX === 500, "limites");
check(p.sameName("ISS", " iss ") && p.sameName("Orçamento", "orcamento") && !p.sameName("ISS", "ICMS"), "sameName");

// R1: sugestões, da usada por último para trás, sem repetir (grafia mais recente).
check(p.labelNames(labels).join("|") === "Folha de pagamento|iss|Orçamento", `labelNames: ${p.labelNames(labels).join("|")}`);
check(JSON.stringify(p.labelCounts(labels)) === JSON.stringify([{ name: "Folha de pagamento", count: 1 }, { name: "iss", count: 2 }, { name: "Orçamento", count: 1 }]), `labelCounts: ${JSON.stringify(p.labelCounts(labels))}`);
check(p.labelNames([]).length === 0, "labelNames vazio");

// R2: as marcas da conversa aberta.
{
  const of = p.labelsOf(labels, ana);
  check(of.size === 2 && of.get("m100")?.name === "ISS" && !of.has("m200"), "labelsOf");
  check(p.labelsOf(labels, null).size === 0, "labelsOf sem conversa");
}

// R3: lista das mais novas para as mais antigas, com os filtros.
{
  const ids = (list) => list.map((l) => l.at).join();
  check(ids(p.filterLabels(labels, {})) === "300,200,100,50", `ordem: ${ids(p.filterLabels(labels, {}))}`);
  check(ids(p.filterLabels(labels, { name: "ISS" })) === "200,100", "filtro por nome (sem caixa)");
  check(ids(p.filterLabels(labels, { chat: fam })) === "200,50", "só desta conversa");
  check(ids(p.filterLabels(labels, { name: "iss", chat: ana })) === "100", "nome e conversa");
  check(ids(p.filterLabels(labels, { query: "marco" })) === "200", "busca no texto, sem acento");
  check(ids(p.filterLabels(labels, { query: "rh" })) === "300", "busca na anotação");
  check(ids(p.filterLabels(labels, { query: "proposta" })) === "50", "busca no nome do arquivo");
  check(ids(p.filterLabels(labels, { query: "família" })) === "200,50", "busca na conversa");
  check(p.filterLabels(labels, { query: "nada disso" }).length === 0, "busca sem resultado");
  check(labels[0].at === 100, "filterLabels não muda a lista recebida");
  // Spec 58, R6: a busca acha o que está na transcrição do áudio.
  const heard = labels.map((l) => (l.at === 100 ? { ...l, msg: { ...l.msg, transcript: "A guia do ISS de março vence dia 10." } } : l));
  check(ids(p.filterLabels(heard, { query: "guia do iss" })) === "100", "busca na transcrição");
  check(p.filterLabels(labels, { query: "guia do iss" }).length === 0, "sem transcrição, não acha");
}

// R10: o que não recebe etiqueta.
check(p.canLabel({}), "canLabel comum");
check(!p.canLabel({ viewOnce: true }) && !p.canLabel({ revoked: true }) && !p.canLabel({ pending: true }), "canLabel recusa");
check(!p.canLabel({ call: { outcome: "missed" } }), "canLabel chamada");
check(p.isAudio({ kind: "voice" }) && p.isAudio({ kind: "audio" }) && !p.isAudio({ kind: "video" }), "isAudio");

// Spec 58, R4, e spec 59, R7: o que a tela oferece transcrever (voz e
// áudio; o formato é decidido pelo backend).
check(p.canTranscribe({ kind: "voice", mime: "audio/ogg; codecs=opus" }) && p.canTranscribe({ kind: "audio", mime: "audio/ogg" }), "canTranscribe Opus");
check(p.canTranscribe({ kind: "voice" }), "canTranscribe sem tipo declarado");
check(p.canTranscribe({ kind: "audio", mime: "audio/mpeg" }) && p.canTranscribe({ kind: "audio", mime: "audio/mp4" }), "canTranscribe aceita MP3 e M4A (spec 59)");
check(!p.canTranscribe({ kind: "video", mime: "video/mp4" }) && !p.canTranscribe({ kind: "text" }), "canTranscribe só áudio");
check(!p.canTranscribe({ kind: "voice", revoked: true }) && !p.canTranscribe({ kind: "voice", pending: true }), "canTranscribe apagada ou enviando");

if (failures.length) {
  console.error(`wa-labels: ${failures.length} falha(s)\n- ${failures.join("\n- ")}`);
  process.exit(1);
}
console.log("wa-labels: ok");
