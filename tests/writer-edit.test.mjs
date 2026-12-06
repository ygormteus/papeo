// Edição na janela de documento (`src/lib/writer/edit.ts`, spec 50 R4–R10):
// digitar, apagar, Enter, formatar, listas, tabelas e localizar, sempre
// com o modelo voltando ao backend como edição válida. `pnpm test`.
const E = await import("../src/lib/writer/edit.ts");
const { toEdit } = await import("../src/lib/writer/model.ts");

const failures = [];
const check = (ok, msg) => ok || failures.push(msg);
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const throws = (fn, code) => {
  try {
    fn();
    return false;
  } catch (e) {
    return e instanceof E.EditError && e.code === code;
  }
};

const fmt = E.defaultFmt();
const base = { font: "Calibri", size: 22 };
const bold = { ...base, bold: true };
const para = (id, items, extra = {}) => ({ t: "p", from: id, fmt, mark: base, items, section: false, dirty: false, ...extra });
const text = (s, f = base, from) => ({ t: "text", text: s, f, from });
const mark = (id) => ({ t: "keep", item: { t: "mark", kind: "bookmarkStart", id, src: [900 + id, 901 + id] } });
const words = (p) => p.items.map((i) => (i.t === "text" ? i.text : i.t === "keep" ? "|" : "?")).join("");

function doc() {
  return [
    para(0, [text("Olá ", base, [10, 20]), text("mundo", bold, [20, 30]), mark(1), text("!", base, [30, 40])]),
    para(1, [text("Segunda linha", base, [50, 60])]),
    para(2, [text("Travado", base, [70, 80])], { lock: "revision" }),
    para(3, [text("Fim", base, [90, 95])], { section: true }),
  ];
}

// Digitar (R4).
let b = doc();
let pos = E.insertText(b, { path: [0], off: 4 }, "querido ");
check(words(b[0]) === "Olá querido mundo|!", "digitar no meio");
check(same(pos, { path: [0], off: 12 }), "posição depois do texto");
check(b[0].items[0].from[0] === 10, "texto digitado entra no trecho de mesma formatação (mantém a origem)");
E.insertText(b, { path: [0], off: 17 }, "s");
check(words(b[0]) === "Olá querido mundos|!" && b[0].items[1].f.bold, "no fim do negrito, continua negrito");
E.insertText(b, { path: [0], off: 0 }, "Ah, ", bold);
check(b[0].items[0].text === "Ah, " && b[0].items[0].f.bold && !b[0].items[0].from, "formatação pedida cria trecho novo");
check(throws(() => E.insertText(b, { path: [2], off: 0 }, "x"), "locked"), "parágrafo travado recusa (R13)");
check(b[0].dirty && !b[1].dirty, "só o parágrafo editado muda");

// Item oculto (`w:pgNum`, revisão 2026-12): não ocupa lugar e sobrevive a
// apagar o trecho em volta.
{
  const hidden = { t: "keep", item: { t: "kept", kind: "hidden:pgNum", text: "", f: 0, src: [5, 9] }, f: base };
  const hb = [para(0, [text("ab", base, [1, 3]), hidden, text("cd", base, [9, 11])])];
  check(E.paraLen(hb[0]) === 4, "item oculto tem comprimento 0");
  E.deleteRange(hb, { path: [0], off: 1 }, { path: [0], off: 3 });
  check(hb[0].items.some((i) => i.t === "keep" && i.item.kind === "hidden:pgNum"), "apagar em volta mantém o item oculto");
}

// Apagar: marcador fica (R11).
b = doc();
E.deleteRange(b, { path: [0], off: 3 }, { path: [0], off: 9 });
check(words(b[0]) === "Olá|!", "apagar mantém o marcador no lugar");
// Entre parágrafos: junta e a quebra de seção passa ao primeiro.
b = doc();
E.deleteRange(b, { path: [1], off: 7 }, { path: [3], off: 1 });
check(b.length === 2 && words(b[1]) === "Segundaim" && b[1].section, "apagar entre parágrafos junta, tira o travado do meio, fica a seção");
check(b[1].from === 3 && b[1].fmtSet && toEdit(b)[1].from === 3, "o junto vem do parágrafo da quebra de seção (o sectPr mora nele)");
// Original com seção dividido e o fim juntado com outra seção: o arquivo
// fica com a quebra do primeiro (a parte de cima continua dele).
b = [para(5, [text("abcd")], { section: true }), para(6, [text("xy")], { section: true })];
E.splitPara(b, { path: [0], off: 2 });
E.deleteRange(b, { path: [1], off: 1 }, { path: [2], off: 1 });
check(b.length === 2 && b[1].from === 5 && b[1].section && !b[0].section, "parte de cima do original fica e a seção vem dele");
// Sem outra parte, o junto passa a vir do último.
b = [para(5, [text("abcd")], { section: true }), para(6, [text("xy")], { section: true })];
E.deleteRange(b, { path: [0], off: 2 }, { path: [1], off: 1 });
check(b.length === 1 && b[0].from === 6 && b[0].section, "juntar duas seções deixa uma");
// A parte com a seção some no meio: a de cima volta a ter a quebra.
b = [para(5, [text("abcd")], { section: true }), para(7, [text("zz")])];
E.splitPara(b, { path: [0], off: 2 });
E.deleteRange(b, { path: [0], off: 1 }, { path: [2], off: 1 });
check(b.length === 1 && b[0].from === 5 && b[0].section, "a quebra do original continua visível");
check(throws(() => E.deleteRange(b, { path: [0], off: 0 }, { path: [5, 0, 0, 0], off: 0 }), "crossTable"), "seleção entrando em tabela recusa");

// Enter (R4): as duas partes vêm do mesmo original; seção na última.
b = doc();
pos = E.splitPara(b, { path: [3], off: 1 });
check(b.length === 5 && words(b[3]) === "F" && words(b[4]) === "im", "Enter divide");
check(b[3].from === 3 && b[4].from === 3 && !b[3].section && b[4].section, "mesmo original, seção na última parte");
check(same(pos, { path: [4], off: 0 }), "cursor na parte nova");
const ed = toEdit(b);
check(ed[3].t === "p" && ed[4].t === "p" && ed[3].from === 3 && ed[4].from === 3, "edição com as duas partes");
check(ed[3].items[0].from[0] === 90 && ed[4].items[0].from[0] === 90, "trechos divididos mantêm a origem");
// Enter no fim de título: estilo seguinte.
b = [para(0, [text("Título", bold)], { style: "Heading1" })];
E.splitPara(b, { path: [0], off: 6 }, () => ({ style: undefined, fmt, mark: base }));
check(b[1].style === undefined && b[1].fmtSet === false && b[0].style === "Heading1", "Enter no fim do título: Normal");
// Backspace no começo junta.
b = doc();
pos = E.joinBackward(b, { path: [1], off: 0 });
check(b.length === 3 && words(b[0]) === "Olá mundo|!Segunda linha" && same(pos, { path: [0], off: 10 }), "Backspace junta com o anterior");

// Formatar (R5).
b = doc();
E.formatRange(b, { path: [0], off: 1 }, { path: [1], off: 3 }, { italic: true });
check(b[0].items[0].text === "O" && !b[0].items[0].f.italic && b[0].items[1].f.italic, "itálico do meio do trecho");
check(b[1].items[0].text === "Seg" && b[1].items[0].f.italic && !b[1].items[1].f.italic, "itálico até o meio do outro parágrafo");
E.formatRange(b, { path: [0], off: 0 }, { path: [0], off: 10 }, { italic: null });
check(b[0].items.every((i) => i.t !== "text" || !i.f.italic), "tirar itálico");
E.clearFormat(b, { path: [0], off: 0 }, { path: [0], off: 9 }, () => base);
const cleared = toEdit(b)[0].items[0];
check(cleared.f === null && cleared.from === null, "limpar formatação vai sem rPr");

// Estilo (R6): trechos sem formatação direta seguem o estilo novo.
b = doc();
const looks = { Heading1: { fmt: { ...fmt, before: 240 }, run: { font: "Calibri Light", size: 32 } } };
E.setStyle(b, { path: [0], off: 0 }, { path: [0], off: 0 }, "Heading1", (s) => looks[s] ?? { fmt, run: base });
check(b[0].style === "Heading1" && b[0].items[0].auto && b[0].items[0].f.size === 32, "trecho comum segue o estilo");
check(!b[0].items[1].auto && b[0].items[1].f.bold, "negrito direto fica");
check(toEdit(b)[0].fmt === null, "parágrafo vai sem formatação direta");

// Listas (R6).
b = doc();
let key = 0;
E.toggleList(b, { path: [0], off: 0 }, { path: [1], off: 0 }, false, () => ++key);
check(b[0].list.label === "1." && b[1].list.label === "2." && b[0].list.key === 1, "lista numerada nova");
const listEdit = toEdit(b)[0].list;
check(same(listEdit, { t: "new", key: 1, bullet: false, level: 0, restartOf: null }), "lista nova na edição");
E.shiftLevel(b, { path: [1], off: 0 }, { path: [1], off: 0 }, 1);
check(b[1].list.level === 1 && b[1].list.label === "a.", "descer de nível");
E.toggleList(b, { path: [0], off: 0 }, { path: [0], off: 0 }, false, () => ++key);
check(!b[0].list, "tirar da lista");
// Enter em item vazio tira a lista.
b = [para(0, [], { list: { numId: 4, level: 0, bullet: true, label: "•", f: base } })];
E.splitPara(b, { path: [0], off: 0 });
check(b.length === 1 && !b[0].list, "Enter no item vazio sai da lista");
// Lista do arquivo continua a numeração.
b = [para(0, [text("a")], { list: { numId: 4, level: 0, bullet: false, label: "3.", f: base } }), para(1, [text("b")], { list: { numId: 4, level: 0, bullet: false, label: "4.", f: base } })];
E.splitPara(b, { path: [0], off: 1 });
E.renumber(b);
check(same(b.map((p) => p.list.label), ["3.", "4.", "5."]), "item novo numa lista do arquivo");
b = [para(0, [text("a")], { list: { numId: 4, level: 0, bullet: false, label: "1.", f: base } }), para(1, [text("b")], { list: { numId: 4, level: 0, bullet: false, label: "2.", f: base } })];
E.splitPara(b, { path: [0], off: 1 });
const relabeled = E.renumberChanged(b);
check(same(b.map((p) => p.list.label), ["1.", "2.", "3."]) && relabeled.length === 2 && relabeled[0] === b[1], "Enter na lista renumera os de baixo");

// Tabelas (R7, R8).
const look = { fmt, run: base };
b = [para(0, [text("antes")])];
pos = E.insertTable(b, [0], 2, 3, 9000, look);
check(b.length === 3 && b[1].t === "table" && b[2].t === "p", "tabela nova com parágrafo depois");
check(b[1].grid.length === 3 && b[1].grid[0] === 3000 && same(pos.path, [1, 0, 0, 0]), "colunas iguais, cursor na 1ª célula");
const te = toEdit(b)[1];
check(te.t === "table" && te.from === null && te.rows.length === 2 && te.rows[0].cells.length === 3, "tabela nova na edição");
E.insertRow(b, [1, 0, 0, 0], true, look);
check(b[1].rows.length === 3, "linha abaixo");
E.insertCol(b, [1, 0, 1, 0], true, look);
check(b[1].grid.length === 4 && b[1].rows.every((r) => r.cells.length === 4) && b[1].grid.reduce((a, x) => a + x, 0) === 9000, "coluna à direita sem mudar a largura");
check(E.deleteCol(b, [1, 0, 2, 0]) === "col" && b[1].grid.length === 3, "excluir coluna");
{
  const t = b[1];
  const was = t.rows.map((r) => r.cells[0]);
  E.insertCol(b, [1, 0, 0, 0], false, look);
  check(t.grid.length === 4 && t.rows.every((r, i) => r.cells.length === 4 && r.cells[1] === was[i] && r.cells[0].dirty && !r.cells[0].src), "coluna à esquerda entra antes da célula");
  check(t.grid[0] + t.grid[1] === 3000, "a coluna dividida é a da célula");
  E.deleteCol(b, [1, 0, 0, 0]);
  const last = t.grid.length - 1;
  E.insertCol(b, [1, 0, last, 0], false, look);
  check(t.rows.every((r) => r.cells.length === 4), "coluna à esquerda da última coluna");
  E.deleteCol(b, [1, 0, last, 0]);
}
check(E.deleteRow(b, [1, 1, 0, 0]) === "row" && b[1].rows.length === 2, "excluir linha");
// Mesclas recusam (R8).
const cell = (extra = {}) => ({ span: 1, vMerge: 0, rowSpan: 1, borders: {}, vAlign: 0, blocks: [para(undefined, [])], dirty: false, src: [1, 2], ...extra });
const merged = () => [
  {
    t: "table", from: 7, grid: [100, 100, 100], borders: {}, align: 0, indent: 0, dirty: false,
    rows: [
      { src: [1, 9], header: false, gridBefore: 0, dirty: false, cells: [cell({ span: 2 }), cell({ vMerge: 1, rowSpan: 2 })] },
      { src: [10, 19], header: false, gridBefore: 0, dirty: false, cells: [cell(), cell(), cell({ vMerge: 2 })] },
    ],
  },
  para(9, []),
];
b = merged();
check(throws(() => E.deleteCol(b, [0, 1, 0, 0]), "merged"), "excluir coluna atravessando mescla horizontal");
check(throws(() => E.insertCol(b, [0, 1, 0, 0], true, look), "merged"), "inserir coluna dentro de mescla horizontal");
check(throws(() => E.deleteRow(b, [0, 1, 0, 0]), "merged"), "excluir linha com mescla vertical");
check(throws(() => E.insertRow(b, [0, 0, 0, 0], true, look), "merged"), "inserir linha cortando mescla vertical");
check(same(b, merged()), "recusa não muda a tabela");
E.insertCol(b, [0, 1, 2, 0], true, look);
const keepCells = toEdit(b)[0].rows[0].cells;
check(keepCells[0].t === "keep" && keepCells[1].t === "new" && keepCells[2].t === "new", "coluna nova: células intocadas continuam keep");
check(E.deleteTable(b, [0, 0, 0, 0]) && b.length === 1 && b[0].t === "p", "excluir tabela");

// Localizar e substituir (R10).
b = [para(0, [text("Casa, casa e casarão.")]), para(1, [text("Outra CASA")])];
check(E.findAll(b, "casa", { matchCase: false, wholeWord: false }).length === 4, "sem diferenciar maiúsculas");
check(E.findAll(b, "casa", { matchCase: true, wholeWord: false }).length === 2, "diferenciando maiúsculas");
check(E.findAll(b, "casa", { matchCase: false, wholeWord: true }).length === 3, "palavra inteira");
const hits = E.findAll(b, "casa", { matchCase: true, wholeWord: true });
E.replaceHit(b, hits[0], "lar");
check(words(b[0]) === "Casa, lar e casarão.", "substituir");

// Colar do próprio tipo: só o que o editor cria (R4, R21).
{
  const raw = { paras: [{ style: "Heading1", items: [
    { t: "text", text: "oi", f: { bold: true, evil: "x" }, link: 2, from: [1, 2] },
    { t: "keep", item: { t: "mark", kind: "bookmarkStart" }, src: [3, 4] },
    { t: "img", part: "word/media/a.png", w: 10, h: 10, alt: "a", src: [5, 6] },
    { t: "br", kind: "page" },
  ] }] };
  const other = E.cleanSlice(raw, false);
  check(same(other.paras[0].items, [{ t: "text", text: "oi", f: { bold: true } }, { t: "br", kind: "page" }]), "de outro documento: sem link, imagem, guardado nem origem");
  const own = E.cleanSlice(raw, true);
  check(own.paras[0].items.length === 3 && own.paras[0].items[0].link === 2 && own.paras[0].items[1].t === "img" && !("src" in own.paras[0].items[1]), "do mesmo documento: link e imagem nova");
  check(E.cleanSlice({ paras: "x" }, true) === null && E.cleanSlice(null, true) === null, "lixo não cola");
}

if (failures.length) {
  console.error("Falhas:\n- " + failures.join("\n- "));
  process.exit(1);
}
console.log("edição do documento ok");
