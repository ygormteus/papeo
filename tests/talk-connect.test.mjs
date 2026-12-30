// Leitor do Talk (spec 29, R2): os botões da tela de conectar ficam visíveis.
// A barrinha de ações da mensagem usa a mesma classe (`actions`) e se esconde
// até o mouse passar; a regra que esconde só pode valer dentro de `.msg`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { parse } from "svelte/compiler";

const source = readFileSync(new URL("../src/lib/TalkReader.svelte", import.meta.url), "utf8");
const HIDES = { opacity: "0", "pointer-events": "none", display: "none", visibility: "hidden", position: "absolute" };

/** Seletores que escondem (ou tiram do lugar) um `.actions` fora de `.msg`. */
function leaks(code) {
  const found = [];
  let scoped = 0;
  const visit = (nodes) => {
    for (const node of nodes) {
      if (node.type === "Atrule") visit(node.block?.children ?? []);
      if (node.type !== "Rule") continue;
      const hides = node.block.children.some((d) => d.type === "Declaration" && HIDES[d.property] === d.value.trim());
      if (!hides) continue;
      for (const selector of node.prelude.children) {
        const text = code.slice(selector.start, selector.end);
        if (!/\.actions(?![\w-])/.test(text.split(/[\s>+~]+/).at(-1))) continue;
        if (/^\.msg(?![\w-])/.test(text)) scoped++;
        else found.push(text);
      }
    }
  };
  visit(parse(code, { modern: true }).css.children);
  return { found, scoped };
}

const now = leaks(source);
assert.deepEqual(now.found, [], "regra da barrinha esconde os botões de conectar");
assert.ok(now.scoped > 0, "a barrinha da mensagem continua escondida até o mouse passar");
// O teste pega a regressão da 0.31.0.
assert.deepEqual(leaks("<style>.actions { opacity: 0; pointer-events: none; }</style>").found, [".actions"]);
// A tela de conectar ainda usa a classe (senão, este teste perdeu o sentido).
assert.match(source, /<div class="actions">\s*<button class="btn btn-primary" onclick=\{connect\}>/);

console.log("talk-connect: ok");
