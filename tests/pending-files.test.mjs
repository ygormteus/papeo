// Testa a espera dos arquivos colados ou arrastados (spec 29, R18–R20;
// spec 52, R47; `src/lib/pendingFiles.ts`): `pnpm test`.
const p = await import("../src/lib/pendingFiles.ts");

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);
const f = (name, size = 1, type = "") => ({ name, size, type });

// Só os arquivos; texto colado não vira arquivo.
check(p.filesOf(null).length === 0, "filesOf(null)");
check(p.filesOf({ files: [f("a"), f("b")] }).length === 2, "filesOf");

// Texto colado junto com a imagem do trecho (planilha): vale o texto.
{
  const img = f("image.png", 9, "image/png");
  const data = (text, files) => ({ files, getData: (type) => (type === "text/plain" ? text : "") });
  check(p.pastedFiles(data("a\tb", [img])).length === 0, "pastedFiles: texto com imagem sem nome");
  check(p.pastedFiles(data("", [img])).length === 1, "pastedFiles: recorte de tela");
  check(p.pastedFiles(data("  ", [img])).length === 1, "pastedFiles: texto em branco");
  check(p.pastedFiles(data("nome", [f("relatorio.pdf", 9, "application/pdf")])).length === 1, "pastedFiles: arquivo com nome");
  check(p.pastedFiles({ files: [img] }).length === 1, "pastedFiles: sem getData");
  check(p.pastedFiles(null).length === 0, "pastedFiles(null)");
}

// Teto de quantidade e de tamanho, sem perder os que já esperam.
{
  const r = p.addPending([f("a")], [f("b"), f("grande", 11), f("c"), f("d")], 3, 10);
  check(r.kept.map((x) => x.name).join() === "a,b,c", `addPending kept: ${r.kept.map((x) => x.name)}`);
  check(r.tooBig === 1 && r.overflow === 1, `addPending: ${r.tooBig}/${r.overflow}`);
  const full = p.addPending([f("a"), f("b"), f("c")], [f("d")], 3, 10);
  check(full.kept.length === 3 && full.overflow === 1, "addPending cheio");
  check(p.PENDING_MAX === 30 && p.PENDING_BYTES_MAX === 100 * 1024 * 1024, "tetos");
}

// Imagem colada (sem nome próprio) ganha nome com a hora; arquivo com nome fica.
{
  const now = new Date(2026, 11, 9, 14, 5, 7);
  check(p.sendName(f("image.png", 1, "image/png"), "Imagem colada", now) === "Imagem colada 2026-12-09 14.05.07.png", "sendName png");
  check(p.sendName(f("", 1, "image/jpeg"), "Pasted image", now) === "Pasted image 2026-12-09 14.05.07.jpg", "sendName sem nome");
  check(p.sendName(f("relatorio.pdf", 1, "application/pdf"), "x", now) === "relatorio.pdf", "sendName pdf");
  check(p.sendName(f("foto da obra.png", 1, "image/png"), "x", now) === "foto da obra.png", "sendName com nome");
  check(p.sendName(f("", 1, ""), "x", now) === "arquivo", "sendName vazio");
  check(p.unnamed(f("image.png")) && p.unnamed(f("")) && p.unnamed(f("IMAGE.JPG")) && !p.unnamed(f("image (2).png")) && !p.unnamed(f("foto.png")), "unnamed");
}

// De quem é o colar.
{
  const field = { id: "campo" };
  const el = (editable) => ({ closest: () => editable });
  const base = { handled: false, field, inside: false, lastClickInside: false, dialogOpen: false, visible: true };
  check(p.pasteIsHere({ ...base, target: el(field), inside: true }), "no campo da conversa");
  check(p.pasteIsHere({ ...base, target: el(null), inside: true }), "dentro do leitor, sem campo");
  check(p.pasteIsHere({ ...base, target: el(null), lastClickInside: true }), "sem foco, último clique no leitor");
  check(!p.pasteIsHere({ ...base, target: el(null) }), "sem foco, clique fora");
  check(!p.pasteIsHere({ ...base, target: el({ id: "busca" }), inside: true }), "outro campo do leitor");
  check(!p.pasteIsHere({ ...base, target: el({ id: "outro" }), lastClickInside: true }), "campo de fora");
  check(!p.pasteIsHere({ ...base, target: el(field), inside: true, handled: true }), "já tratado");
  check(!p.pasteIsHere({ ...base, target: el(null), inside: true, dialogOpen: true }), "diálogo aberto");
  check(p.pasteIsHere({ ...base, target: null, lastClickInside: true }), "sem alvo");
  check(!p.pasteIsHere({ ...base, target: el(null), lastClickInside: true, visible: false }), "leitor fora da tela");
}

if (failures.length) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("pending-files: ok");
