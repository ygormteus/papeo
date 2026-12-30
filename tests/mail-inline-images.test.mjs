// Imagens no texto do e-mail e arquivos colados (spec 64).
import assert from "node:assert/strict";
import { InlineImages, isInlineImage, pastedFiles } from "../src/lib/mail/inlineImages.ts";

const png = "data:image/png;base64,AAAA";
const images = new InlineImages();
const a = images.add(png);
const b = images.add("data:image/jpeg;base64,AAA=");
const html = `<div>oi <img src="${images.mark(a)}" width="10"></div><img src="${images.mark(b)}"><img src="${images.mark(a)}">`;
assert.ok(!html.includes("base64"));
assert.equal(images.expand(html).split(png).length - 1, 2);
assert.ok(images.expand(html).includes('src="data:image/jpeg;base64,AAA="'));
// 3 bytes + 2 bytes; a repetida conta uma vez e a que saiu do texto não conta.
assert.equal(images.bytes(html), 5);
assert.equal(images.bytes("<div>sem</div>"), 0);
assert.equal(images.mark("9"), null);

assert.ok(isInlineImage(png));
for (const bad of ["https://x.com/a.png", "data:image/svg+xml;base64,AAAA", "data:text/html;base64,AAAA", 'data:image/png;base64,AA"onerror=', "blob:x"])
  assert.ok(!isInlineImage(bad), bad);

const shot = { name: "image.png", type: "image/png" };
const pdf = { name: "conta.pdf", type: "application/pdf" };
const photo = { name: "praia.jpg", type: "image/jpeg" };
assert.deepEqual(pastedFiles([shot], ""), { text: false, inline: [shot], attach: [] });
// Planilha: texto e figura do mesmo trecho.
assert.deepEqual(pastedFiles([shot], "a\tb\n1\t2"), { text: true, inline: [], attach: [] });
// Arquivos copiados: o texto é só o nome (ou o caminho) deles.
assert.deepEqual(pastedFiles([pdf, photo], "conta.pdf\npraia.jpg"), { text: false, inline: [], attach: [pdf, photo] });
assert.deepEqual(pastedFiles([pdf], "/Users/ana/conta.pdf"), { text: false, inline: [], attach: [pdf] });
assert.deepEqual(pastedFiles([{ name: "image.tiff", type: "image/tiff" }], "").attach.length, 1);
assert.equal(pastedFiles([], "texto").text, true);
console.log("mail-inline-images ok");
