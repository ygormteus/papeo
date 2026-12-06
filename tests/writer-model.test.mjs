// Modelo da janela de documento (`src/lib/writer/model.ts`, `style.ts`;
// spec 50): o que não mudou volta como `keep` (R11), contagem de palavras
// (R28) e o CSS da formatação do arquivo (R3). `pnpm test`.
const { fromDoc, toEdit, countWords, paraText, paragraphs } = await import("../src/lib/writer/model.ts");
const { runStyle, paraStyle, borderCss, fontFamily, authorColor } = await import("../src/lib/writer/style.ts");

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);
const sorted = (v) => (v && typeof v === "object" && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : 1)).map(([k, x]) => [k, sorted(x)])) : Array.isArray(v) ? v.map(sorted) : v);
const same = (a, b) => JSON.stringify(sorted(a)) === JSON.stringify(sorted(b));

const fmt = { align: 0, indLeft: 0, indRight: 0, indFirst: 0, before: 0, after: 0, line: null, keepNext: false, keepLines: false, pageBreakBefore: false, widowControl: true, outline: null, shading: null, bidi: false };
const doc = {
  fmts: [{ font: "Calibri", size: 22 }, { bold: true }],
  body: [
    { t: "p", id: 0, fmt, mark: 0, items: [{ t: "text", text: "Olá mundo", f: 0, src: [10, 20] }, { t: "note", foot: true, id: 1, number: 1, f: 0, src: [20, 30] }], section: false },
    {
      t: "table", id: 1, grid: [100, 100], borders: {}, align: 0, indent: 0,
      rows: [{ src: [40, 80], header: false, cantSplit: false, gridBefore: 0, cells: [
        { src: [41, 60], span: 1, vMerge: 0, rowSpan: 1, borders: {}, vAlign: 0, blocks: [{ t: "p", id: 2, fmt, mark: 0, items: [{ t: "text", text: "célula um", f: 1, src: [45, 55] }], section: false }] },
        { src: [60, 79], span: 1, vMerge: 0, rowSpan: 1, borders: {}, vAlign: 0, blocks: [{ t: "p", id: 3, fmt, mark: 0, items: [], section: false }] },
      ] }],
    },
    { t: "kept", id: 4, kind: "textBox", blocks: [] },
    { t: "p", id: 5, fmt, mark: 0, items: [{ t: "text", text: "apagado", f: 0, rev: { insert: false, author: "Ana" }, src: [90, 95] }], lock: "revision", section: true },
  ],
  header: [], footer: [], notes: [], comments: [], styles: [], links: [], sections: [], trackRevisions: false, defaultTab: 720,
};

const body = fromDoc(doc);
check(same(toEdit(body), [{ t: "keep", id: 0 }, { t: "keep", id: 1 }, { t: "keep", id: 4 }, { t: "keep", id: 5 }]), "documento sem mudança: tudo keep");
check(body[0].items[0].f.font === "Calibri", "formatação resolvida pelo índice");
check(body[0].items[1].t === "keep" && body[0].items[1].item.t === "note", "chamada de nota vira item travado");

// Parágrafo mudado: reescrito com from; itens originais com from; nota como keep.
body[0].dirty = true;
body[0].items[0].text = "Olá";
const e = toEdit(body);
check(e[0].t === "p" && e[0].from === 0, "parágrafo mudado vai reescrito com from");
check(same(e[0].items[0].from, [10, 20]) && e[0].items[0].text === "Olá", "trecho guarda a origem");
check(same(e[0].items[1], { t: "keep", src: [20, 30] }), "nota no mesmo ponto");
check(same(e[1], { t: "keep", id: 1 }), "a tabela continua keep");

// Célula mudada: tabela, linha e célula reescritas; a outra célula keep.
const table = body[1];
table.dirty = true;
table.rows[0].dirty = true;
table.rows[0].cells[0].dirty = true;
table.rows[0].cells[0].blocks[0].dirty = true;
const te = toEdit(body)[1];
check(te.t === "table" && te.from === 1, "tabela reescrita com from");
check(te.rows[0].t === "new" && same(te.rows[0].like, [40, 80]), "linha nova copia a original");
check(te.rows[0].cells[0].t === "new" && te.rows[0].cells[0].blocks[0].t === "p", "célula mudada reescrita");
check(same(te.rows[0].cells[1], { t: "keep", src: [60, 79] }), "célula intacta keep");

// Bloco novo (sem from) e lista nova.
body.push({ t: "p", fmt, mark: {}, items: [{ t: "text", text: "novo", f: {} }], section: false, dirty: true, list: { key: 1, level: 0, bullet: true, label: "•", f: {} } });
const last = toEdit(body).at(-1);
check(last.t === "p" && last.from === null && same(last.list, { t: "new", key: 1, bullet: true, level: 0, restartOf: null }), "parágrafo novo com lista nova");

// Texto e palavras.
check(paraText(body[3]) === "", "texto excluído (revisão) não conta");
check([...paragraphs(body)].length === 5, "parágrafos inclusive nas células");
check(countWords("Olá, mundo! 2026 é-um teste") === 5, "contagem de palavras (hífen une)");
check(countWords("  ") === 0, "sem palavras");

// CSS.
check(same(runStyle({ bold: true, size: 24, underline: "double", color: "FF0000" }), { "font-weight": "bold", "font-size": "12pt", "text-decoration-line": "underline", "text-decoration-style": "double", color: "#FF0000" }), "trecho formatado");
check(runStyle({ color: "red;x" }).color === undefined, "cor inválida ignorada");
check(runStyle({ vert: 1, size: 20 })["vertical-align"] === "super", "sobrescrito");
check(same(paraStyle({ ...fmt, align: 3, indLeft: 720, indFirst: -360, before: 240, line: [480, 0] }), { "text-align": "justify", "margin-left": "36pt", "text-indent": "-18pt", "padding-top": "12pt", "line-height": "2.3" }), "parágrafo formatado");
check(borderCss({ style: "single", size: 4 }) === "0.5pt solid #000", "borda simples");
check(borderCss(undefined) === "none", "sem borda");
check(fontFamily('Ari"al') === '"Arial", "Liberation Sans", Helvetica, sans-serif', "nome de fonte sem aspas");
check(!/[;()\n:]/.test(fontFamily("x\ny; background-image:url(https://rastreador/p)")), "nome de fonte não abre outra declaração (R21)");
check(fontFamily(";;") === "sans-serif", "nome vazio depois de limpo");
check(authorColor("Ana") === authorColor("Ana"), "cor do autor estável");

if (failures.length) {
  console.error("Falhas:\n- " + failures.join("\n- "));
  process.exit(1);
}
console.log("modelo do documento ok");
