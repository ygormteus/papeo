// Testa os anexos do encaminhamento (spec 42, R27–R29, `src/lib/mail/forward.ts`): `pnpm test`.
const f = await import("../src/lib/mail/forward.ts");

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);

const listed = [
  { index: 0, name: "boleto.pdf", mime: "application/pdf", size: 4 },
  { index: 2, name: "foto.jpg", mime: "image/jpeg", size: 3 },
  { index: 3, name: "grande.zip", mime: "", size: 9 },
];
// Pelo tamanho conhecido (revisão, baixo (c)): o que passa do limite nem é
// pedido; os seguintes que ainda cabem vão.
{
  const p = f.forwardPick(
    [
      { index: 0, name: "a", mime: "", size: 10 },
      { index: 1, name: "b", mime: "", size: 30 },
      { index: 2, name: "c", mime: "", size: 15 },
    ],
    25,
  );
  check(JSON.stringify(p) === JSON.stringify({ indices: [0, 2], tooBig: [1] }), `forwardPick: ${JSON.stringify(p)}`);
  check(f.FORWARD_MAX_BYTES === 25 * 1024 * 1024, "FORWARD_MAX_BYTES");
}

const strip = (m) => m.replace(/^papeo-offline:/, "");

// Com rede: tudo vem, na ordem da mensagem, com o tipo da lista.
let r = f.forwardFiles(
  listed,
  [
    { index: 3, name: "grande.zip", data: "AAAA" },
    { index: 0, name: "boleto.pdf", data: "JVBERg==" },
    { index: 2, name: "foto.jpg", data: "AQID" },
  ],
  strip,
  "?",
);
check(r.attachments.map((a) => a.name).join() === "boleto.pdf,foto.jpg,grande.zip", "ordem da mensagem");
check(r.attachments[0].mime === "application/pdf", "tipo da lista");
check(r.attachments[2].mime === "application/octet-stream", "tipo vazio vira octet-stream");
check(r.unavailable.length === 0, "nada indisponível");

// Sem rede: o guardado vai; o não guardado e o que não voltou ficam com a razão.
r = f.forwardFiles(
  listed,
  [
    { index: 0, name: null, data: null, missing: "Não foi guardado para usar sem rede." },
    { index: 2, name: "foto.jpg", data: "AQID" },
  ],
  strip,
  "Anexo não encontrado.",
);
check(r.attachments.length === 1 && r.attachments[0].name === "foto.jpg", "guardado vai");
check(r.unavailable[0].name === "boleto.pdf" && r.unavailable[0].reason === "Não foi guardado para usar sem rede.", "razão do não guardado");
check(r.unavailable[1].name === "grande.zip" && r.unavailable[1].reason === "Anexo não encontrado.", "o que não voltou");

// A razão passa pelo tradutor de erro (marcas tiradas).
r = f.forwardFiles([listed[0]], [{ index: 0, missing: "papeo-offline:Sem conexão" }], strip, "?");
check(r.unavailable[0].reason === "Sem conexão", "marca tirada");

if (failures.length) {
  console.error("Falhas:\n- " + failures.join("\n- "));
  process.exit(1);
}
console.log("mail-forward: ok");
