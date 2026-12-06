// Desenho do modelo em HTML (spec 50 R3). Monta os nós pelo DOM, nunca por
// HTML do arquivo: texto entra como texto. Cada bloco guarda o índice no
// pai (`data-b`) e cada item o índice no parágrafo (`data-i`), para a
// edição achar o modelo a partir da seleção.
import type { Block, Cell, Item, Para, Table } from "./model";
import { authorColor, borderCss, emuPt, paraStyle, pt, runStyle } from "./style";
import type { Borders, RunFmt } from "./types";

export interface RenderCtx {
  /** Nome do bloco travado (`textBox`, `field:PAGE`…) no idioma (R12). */
  kindLabel: (kind: string) => string;
  /** Rótulos fixos já traduzidos. */
  text: { pageBreak: string; sectionBreak: string; columnBreak: string; locked: Record<string, string> };
  /** Alvo do link `i` para a dica (`title`). */
  linkTitle: (i: number) => string;
  /** Número mostrado da chamada de nota pelo id. */
  noteNumber?: (foot: boolean, id: number) => number;
}

const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls?: string) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  return e;
};

/** Cada propriedade pelo CSSOM (nunca texto de `style` montado). */
const styled = (e: HTMLElement, s: Record<string, string>) => {
  for (const [k, v] of Object.entries(s)) e.style.setProperty(k, v);
  return e;
};

export function renderBlocks(blocks: Block[], ctx: RenderCtx): HTMLElement[] {
  return blocks.map((b, i) => {
    const e = renderBlock(b, ctx);
    e.dataset.b = String(i);
    return e;
  });
}

export function renderBlock(b: Block, ctx: RenderCtx): HTMLElement {
  switch (b.t) {
    case "p":
      return renderPara(b, ctx);
    case "table":
      return renderTable(b, ctx);
    case "kept": {
      const box = el("div", "w-kept-block");
      box.contentEditable = "false";
      box.dataset.kind = b.kind;
      const tag = el("span", "w-kept-tag");
      tag.textContent = ctx.kindLabel(b.kind);
      box.append(tag, ...renderBlocks(b.blocks, ctx));
      return box;
    }
  }
}

function renderPara(p: Para, ctx: RenderCtx): HTMLElement {
  // A marca de parágrafo dá a fonte (e a altura) da linha vazia.
  const box = styled(styled(el("p", "w-p"), runStyle(p.mark)), paraStyle(p.fmt));
  if (p.style) box.dataset.style = p.style;
  if (p.lock) {
    box.classList.add("w-locked");
    box.contentEditable = "false";
    box.title = ctx.text.locked[p.lock] ?? "";
  }
  if (p.list) {
    const label = styled(el("span", "w-list"), runStyle(p.list.f));
    label.contentEditable = "false";
    label.textContent = p.list.label;
    // O rótulo ocupa o deslocamento da primeira linha (como no Word).
    if (p.fmt.indFirst < 0) label.style.minWidth = pt(-p.fmt.indFirst);
    box.append(label);
  }
  let link: HTMLAnchorElement | null = null;
  let linkIdx: number | undefined;
  p.items.forEach((it, i) => {
    const node = renderItem(it, ctx);
    node.dataset.i = String(i);
    const target = itemLink(it);
    if (target === undefined) {
      link = null;
      linkIdx = undefined;
      box.append(node);
      return;
    }
    if (!link || linkIdx !== target) {
      link = el("a", "w-link");
      link.dataset.link = String(target);
      link.title = ctx.linkTitle(target);
      linkIdx = target;
      box.append(link);
    }
    link.append(node);
  });
  if (!p.items.some(visible)) box.append(el("br"));
  if (p.section) {
    const mark = el("span", "w-section");
    mark.contentEditable = "false";
    mark.textContent = ctx.text.sectionBreak;
    box.append(mark);
  }
  return box;
}

const itemLink = (it: Item) => (it.t === "text" || it.t === "img" ? it.link : undefined);

/** O item ocupa espaço na linha? (parágrafo só com marcadores é vazio). */
const visible = (it: Item) =>
  it.t === "text"
    ? it.text.length > 0 && !it.f.hidden
    : it.t !== "keep" || (it.item.t === "kept" && !it.item.kind.startsWith("hidden:")) || it.item.t === "note";

function run(f: RunFmt, cls: string, tag: "span" | "ins" | "del" = "span"): HTMLElement {
  const e = styled(el(tag, cls), runStyle(f));
  // Idioma do trecho para o corretor do sistema (R25).
  if (f.lang && /^[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8})*$/.test(f.lang)) e.lang = f.lang;
  return e;
}

function renderItem(it: Item, ctx: RenderCtx): HTMLElement {
  switch (it.t) {
    case "text": {
      const tag = it.rev ? (it.rev.insert ? "ins" : "del") : "span";
      const e = run(it.f, "w-r", tag);
      if (it.rev) {
        e.style.color = authorColor(it.rev.author);
        e.title = it.rev.author;
      }
      e.textContent = it.text;
      return e;
    }
    case "tab": {
      const e = run(it.f, "w-tab");
      e.textContent = "\t";
      return e;
    }
    case "br": {
      if (it.kind === "line") return el("br");
      const e = el("span", it.kind === "page" ? "w-page-break" : "w-col-break");
      e.contentEditable = "false";
      e.textContent = it.kind === "page" ? ctx.text.pageBreak : ctx.text.columnBreak;
      return e;
    }
    case "img": {
      const e = el("img", it.floating ? "w-img floating" : "w-img");
      e.dataset.part = it.part;
      e.alt = it.alt;
      e.draggable = false;
      e.style.width = emuPt(it.w);
      e.style.height = emuPt(it.h);
      return e;
    }
    case "keep":
      return renderKept(it, ctx);
  }
}

function renderKept(it: Extract<Item, { t: "keep" }>, ctx: RenderCtx): HTMLElement {
  const k = it.item;
  let e: HTMLElement;
  switch (k.t) {
    case "note": {
      e = run(it.f ?? {}, "w-note", "span");
      const sup = el("sup");
      sup.textContent = String(ctx.noteNumber?.(k.foot, k.id) ?? k.number);
      e.append(sup);
      break;
    }
    case "comment":
      e = el("span", "w-comment-ref");
      e.dataset.comment = String(k.id);
      break;
    case "mark":
      e = el("span", "w-mark");
      if (k.kind === "commentStart" || k.kind === "commentEnd") e.dataset.comment = String(k.id ?? "");
      // Alvo dos links internos (R21).
      if (k.kind === "bookmarkStart" && k.name) e.dataset.bookmark = k.name;
      break;
    case "kept":
      e = run(it.f ?? {}, "w-kept", "span");
      e.dataset.kind = k.kind;
      e.title = ctx.kindLabel(k.kind);
      // Guardado só para não sumir ao gravar (`w:pgNum`...): nada aparece.
      if (k.kind.startsWith("hidden:")) break;
      // Sem resultado gravado: um quadro com o nome do tipo (R12).
      e.textContent = k.text || `[${ctx.kindLabel(k.kind)}]`;
      if (!k.text) e.classList.add("empty");
      break;
  }
  e.contentEditable = "false";
  return e;
}

function renderTable(t: Table, ctx: RenderCtx): HTMLElement {
  const table = el("table", "w-table");
  if (t.lock) {
    table.classList.add("w-locked");
    table.contentEditable = "false";
    table.title = ctx.text.locked[t.lock] ?? "";
  }
  if (t.align === 1) table.style.margin = "0 auto";
  else if (t.align === 2) table.style.marginLeft = "auto";
  else if (t.indent) table.style.marginLeft = pt(t.indent);
  const cols = el("colgroup");
  for (const w of t.grid) {
    const c = el("col");
    c.style.width = pt(w);
    cols.append(c);
  }
  table.append(cols);
  const body = el("tbody");
  const rows = t.rows.length;
  t.rows.forEach((r, ri) => {
    const tr = el("tr");
    tr.dataset.r = String(ri);
    if (r.height) tr.style.height = pt(r.height[0]);
    if (r.gridBefore) {
      const pad = el("td", "w-grid-before");
      pad.colSpan = r.gridBefore;
      pad.contentEditable = "false";
      tr.append(pad);
    }
    let col = r.gridBefore;
    r.cells.forEach((c, ci) => {
      const at = col;
      col += c.span;
      // Continuação de mescla vertical: a célula de cima ocupa o lugar.
      if (c.vMerge === 2) return;
      const td = renderCell(c, ctx, {
        top: ri === 0,
        bottom: ri + Math.max(c.rowSpan, 1) >= rows,
        left: at === 0,
        right: col >= t.grid.length,
        table: t.borders,
      });
      td.dataset.c = String(ci);
      tr.append(td);
    });
    body.append(tr);
  });
  table.append(body);
  return table;
}

interface Edge {
  top: boolean;
  bottom: boolean;
  left: boolean;
  right: boolean;
  table: Borders;
}

function renderCell(c: Cell, ctx: RenderCtx, e: Edge): HTMLElement {
  const td = el("td", "w-cell");
  if (c.span > 1) td.colSpan = c.span;
  if (c.vMerge === 1 && c.rowSpan > 1) td.rowSpan = c.rowSpan;
  if (c.width) td.style.width = pt(c.width);
  if (c.shading && /^[0-9a-fA-F]{6}$/.test(c.shading)) td.style.backgroundColor = `#${c.shading}`;
  td.style.verticalAlign = ["top", "middle", "bottom"][c.vAlign] ?? "top";
  // Borda da célula; sem, a da tabela (externa na beirada, interna dentro).
  const b = c.borders;
  td.style.borderTop = borderCss(b.top ?? (e.top ? e.table.top : e.table.insideH));
  td.style.borderBottom = borderCss(b.bottom ?? (e.bottom ? e.table.bottom : e.table.insideH));
  td.style.borderLeft = borderCss(b.left ?? (e.left ? e.table.left : e.table.insideV));
  td.style.borderRight = borderCss(b.right ?? (e.right ? e.table.right : e.table.insideV));
  td.append(...renderBlocks(c.blocks, ctx));
  return td;
}
