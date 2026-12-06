// Documento de exemplo para `pnpm dev` no navegador (`#writer`).
import type { BlockOut, DocOut, ParaFmt, WriterMeta } from "./types";

const para = (over: Partial<ParaFmt> = {}): ParaFmt => ({
  align: 0,
  indLeft: 0,
  indRight: 0,
  indFirst: 0,
  before: 0,
  after: 160,
  line: [259, 0],
  keepNext: false,
  keepLines: false,
  pageBreakBefore: false,
  widowControl: true,
  outline: null,
  shading: null,
  bidi: false,
  ...over,
});

/** Início de marcador no começo do parágrafo (alvo de link interno). */
function withBookmark(b: BlockOut, name: string): BlockOut {
  if (b.t === "p") b.items.unshift({ t: "mark", kind: "bookmarkStart", id: 0, name, src: src() });
  return b;
}

let at = 0;
const src = (): [number, number] => [at, (at += 10)];
let ids = 0;

function p(text: string, f = 0, over: Partial<ParaFmt> = {}, style?: string): BlockOut {
  return {
    t: "p",
    id: ids++,
    style,
    fmt: para(over),
    mark: f,
    items: text ? [{ t: "text", text, f, src: src() }] : [],
    section: false,
  };
}

export function createWriterMock() {
  const fmts = [
    { font: "Calibri", size: 22 },
    { font: "Calibri Light", size: 56, color: "1F3864" },
    { font: "Calibri Light", size: 32, color: "2F5496" },
    { font: "Calibri", size: 22, bold: true },
    { font: "Calibri", size: 22, italic: true, color: "595959" },
    { font: "Calibri", size: 22, underline: "single", color: "0563C1" },
  ];
  const cell = (text: string, bold = false) => ({
    src: src(),
    span: 1,
    vMerge: 0,
    rowSpan: 1,
    width: 3005,
    borders: {},
    vAlign: 0,
    blocks: [p(text, bold ? 3 : 0, { after: 0, line: null })],
  });
  const border = { style: "single", size: 4, color: "BFBFBF" };
  const body: BlockOut[] = [
    p("Relatório trimestral", 1, { after: 0, line: [240, 0] }, "Title"),
    withBookmark(p("Resumo", 2, { before: 240, after: 0, keepNext: true, outline: 0 }, "Heading1"), "_Resumo"),
    {
      t: "p",
      id: ids++,
      fmt: para({ align: 3 }),
      mark: 0,
      items: [
        { t: "text", text: "Este documento mostra como o Papeo desenha um ", f: 0, src: src() },
        { t: "text", text: ".docx", f: 3, src: src() },
        { t: "text", text: " com estilos, listas, tabelas e ", f: 0, src: src() },
        { t: "text", text: "links", f: 5, link: 0, src: src() },
        { t: "text", text: ". O texto entre aspas fica em itálico: ", f: 0, src: src() },
        { t: "text", text: "“sem perder nada do arquivo”", f: 4, src: src() },
        { t: "text", text: ".", f: 0, src: src() },
        { t: "note", foot: true, id: 1, number: 1, f: 0, src: src() },
      ],
      section: false,
    },
    ...["Abrir e criar documentos", "Editar sem perder formatação", "Exportar para PDF"].map(
      (text, i): BlockOut => ({
        t: "p",
        id: ids++,
        style: "ListParagraph",
        fmt: para({ indLeft: 720, indFirst: -360, after: i === 2 ? 160 : 0 }),
        mark: 0,
        list: { numId: 1, level: 0, label: `${i + 1}.`, bullet: false, f: 0 },
        items: [{ t: "text", text, f: 0, src: src() }],
        section: false,
      }),
    ),
    {
      t: "table",
      id: ids++,
      grid: [3005, 3005, 3005],
      borders: { top: border, left: border, bottom: border, right: border, insideH: border, insideV: border },
      align: 0,
      indent: 0,
      rows: [
        { src: src(), header: true, cantSplit: false, gridBefore: 0, cells: [cell("Trimestre", true), cell("Receita", true), cell("Despesa", true)] },
        { src: src(), header: false, cantSplit: false, gridBefore: 0, cells: [cell("1º"), cell("R$ 120.000"), cell("R$ 98.000")] },
        { src: src(), header: false, cantSplit: false, gridBefore: 0, cells: [cell("2º"), cell("R$ 134.500"), cell("R$ 101.200")] },
      ],
    },
    p("", 0),
    {
      t: "p",
      id: ids++,
      fmt: para(),
      mark: 0,
      items: [
        { t: "text", text: "Data de emissão: ", f: 0, src: src() },
        { t: "kept", kind: "field:DATE \\@ \"dd/MM/yyyy\"", text: "06/12/2026", f: 0, src: src() },
        { t: "text", text: " · ", f: 0, src: src() },
        { t: "kept", kind: "textBox", text: "", f: 0, src: src() },
        { t: "text", text: " · ", f: 0, src: src() },
        { t: "text", text: "voltar ao resumo", f: 5, link: 1, src: src() },
      ],
      section: false,
    },
    {
      t: "p",
      id: ids++,
      fmt: para(),
      mark: 0,
      items: [
        { t: "text", text: "Prazo revisado para ", f: 0, src: src() },
        { t: "text", text: "março", f: 0, rev: { insert: false, author: "Ana" }, src: src() },
        { t: "text", text: "abril", f: 0, rev: { insert: true, author: "Ana" }, src: src() },
        { t: "text", text: ".", f: 0, src: src() },
      ],
      lock: "revision",
      section: false,
    },
  ];
  const doc: DocOut = {
    fmts,
    body,
    header: [p("Papeo · Exemplo", 0, { align: 2, after: 0 })],
    footer: [p("Confidencial", 0, { align: 1, after: 0 })],
    notes: [{ foot: true, id: 1, blocks: [p("Nota de rodapé de exemplo.", 0, { after: 0, line: null })] }],
    comments: [{ id: 0, author: "Ana", initials: "A", date: "2026-12-01T10:00:00Z", blocks: [p("Conferir os valores do 2º trimestre.", 0)] }],
    styles: [
      { id: "Normal", name: "Normal", kind: "p", priority: 0, hidden: false, quick: true },
      { id: "Title", name: "Title", kind: "p", priority: 10, hidden: false, quick: true },
      { id: "Heading1", name: "heading 1", kind: "p", priority: 9, hidden: false, quick: true, next: "Normal" },
    ],
    links: [{ url: "https://exemplo.com" }, { anchor: "_Resumo" }],
    sections: [{ width: 11906, height: 16838, margins: [1417, 1417, 1417, 1417] }],
    trackRevisions: false,
    defaultTab: 708,
    looks: {
      "": { fmt: para(), run: 0 },
      Normal: { fmt: para(), run: 0 },
      Title: { fmt: para({ after: 0, line: [240, 0] }), run: 1 },
      Heading1: { fmt: para({ before: 240, after: 0, keepNext: true, outline: 0 }), run: 2 },
      Heading2: { fmt: para({ before: 40, after: 0, keepNext: true, outline: 1 }), run: 2 },
      Quote: { fmt: para({ before: 200, indLeft: 864, indRight: 864, align: 1 }), run: 4 },
    },
  };
  const meta: WriterMeta = {
    title: "Relatório trimestral",
    path: "C:\\Users\\Ana\\Documents\\Relatório trimestral.docx",
    modified: false,
    readOnly: false,
    attachment: false,
    trackRevisions: false,
    lang: "pt-BR",
  };
  return (cmd: string): unknown => {
    switch (cmd) {
      case "writer_meta":
        return { ...meta };
      case "writer_doc":
        return doc;
      case "writer_image":
        return new ArrayBuffer(0);
      case "writer_edit":
        meta.readOnly = false;
        return undefined;
      case "writer_save":
      case "writer_save_as":
        meta.modified = false;
        return meta.path;
      case "writer_export_pdf":
        return "C:\\Users\\Ana\\Documents\\Relatório trimestral.pdf";
      case "writer_open_export":
      case "writer_print":
        return undefined;
      case "writer_save_download":
        return "C:\\Users\\Ana\\Downloads\\Relatório trimestral.docx";
      case "writer_apply":
        meta.modified = true;
        return undefined;
      case "writer_pick_image":
        return null;
      case "writer_fonts":
        return ["Arial", "Calibri", "Calibri Light", "Cambria", "Courier New", "Georgia", "Segoe UI", "Times New Roman", "Verdana"];
      default:
        return undefined;
    }
  };
}
