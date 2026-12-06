// Seleção da tela ↔ posição no modelo (spec 50 R4). O desenho (`render.ts`)
// marca cada bloco com o índice no pai (`data-b`), linhas e células com
// `data-r`/`data-c` e cada item com o índice no parágrafo (`data-i`).
import { itemLen, type Path, type Pos } from "./edit";
import type { Block, Para } from "./model";

/** Parágrafo editável que contém o nó (nunca dentro de bloco travado). */
export function paraElOf(node: Node | null, root: HTMLElement): HTMLElement | null {
  const el = node instanceof Element ? node : (node?.parentElement ?? null);
  const p = el?.closest<HTMLElement>(".w-p") ?? null;
  if (!p || !root.contains(p) || p.closest(".w-kept-block")) return null;
  return p;
}

/** Caminho do parágrafo pelo DOM (ver `edit.ts`). */
export function pathOf(p: HTMLElement, root: HTMLElement): Path | null {
  const path: number[] = [];
  let el: HTMLElement | null = p;
  while (el && el !== root) {
    if (el.dataset.b !== undefined) path.unshift(Number(el.dataset.b));
    else if (el.tagName === "TD" && el.dataset.c !== undefined) path.unshift(Number(el.dataset.c));
    else if (el.tagName === "TR" && el.dataset.r !== undefined) path.unshift(Number(el.dataset.r));
    el = el.parentElement;
  }
  return el === root && path.every((n) => Number.isInteger(n)) ? path : null;
}

/** Elemento do parágrafo do caminho. */
export function paraEl(root: HTMLElement, path: Path): HTMLElement | null {
  let el: Element | null | undefined = root;
  for (let i = 0; i < path.length; i++) {
    const step = (i % 3) as 0 | 1 | 2;
    if (step === 0) el = [...el!.children].find((c) => (c as HTMLElement).dataset.b === String(path[i]));
    else if (step === 1) el = el!.querySelector(`:scope > tbody > tr[data-r="${path[i]}"]`);
    else el = el!.querySelector(`:scope > td[data-c="${path[i]}"]`);
    if (!el) return null;
  }
  return el as HTMLElement;
}

/** Início de cada item, em unidades de `itemLen`. */
const starts = (p: Para) => {
  const out: number[] = [];
  let at = 0;
  for (const it of p.items) {
    out.push(at);
    at += itemLen(it);
  }
  out.push(at);
  return out;
};

/** Item (índice) do elemento, subindo até o filho com `data-i`. */
function itemIndex(node: Node, pEl: HTMLElement): number | null {
  let el = node instanceof Element ? node : node.parentElement;
  while (el && el !== pEl) {
    const i = (el as HTMLElement).dataset?.i;
    if (i !== undefined) return Number(i);
    el = el.parentElement;
  }
  return null;
}

/** Primeiro item dentro (ou a partir) do nó. */
function firstItemIn(node: Node): number | null {
  if (node instanceof HTMLElement) {
    if (node.dataset.i !== undefined) return Number(node.dataset.i);
    const inner = node.querySelector<HTMLElement>("[data-i]");
    if (inner) return Number(inner.dataset.i);
  }
  return null;
}

/** Ponto do DOM → posição no modelo. */
export function toPos(root: HTMLElement, body: Block[], node: Node, offset: number, para: (path: Path) => Para | null): Pos | null {
  const pEl = paraElOf(node, root);
  if (!pEl) return null;
  const path = pathOf(pEl, root);
  if (!path) return null;
  const p = para(path);
  if (!p) return null;
  const st = starts(p);
  const end = st[st.length - 1];
  const i = itemIndex(node, pEl);
  if (i !== null) {
    const it = p.items[i];
    if (!it) return { path, off: end };
    if (it.t === "text" && node.nodeType === Node.TEXT_NODE) return { path, off: st[i] + Math.min(offset, it.text.length) };
    // Dentro de um item que não é texto: antes ou depois dele.
    return { path, off: offset > 0 ? st[i] + itemLen(it) : st[i] };
  }
  // Entre filhos de um elemento (parágrafo ou link).
  const kids = node.childNodes;
  for (let k = offset; k < kids.length; k++) {
    const j = firstItemIn(kids[k]);
    if (j !== null) return { path, off: st[j] };
  }
  // Depois do último item do contêiner: o fim do item anterior.
  for (let k = Math.min(offset, kids.length) - 1; k >= 0; k--) {
    const kid = kids[k];
    if (kid instanceof HTMLElement) {
      const all = kid.dataset.i !== undefined ? [kid] : [...kid.querySelectorAll<HTMLElement>("[data-i]")];
      const last = all[all.length - 1];
      if (last) {
        const j = Number(last.dataset.i);
        return { path, off: st[j] + itemLen(p.items[j]) };
      }
    }
  }
  return { path, off: node === pEl && offset === 0 ? 0 : node === pEl ? end : 0 };
}

/** Posição no modelo → ponto do DOM. No limite entre dois itens, o fim do
 *  texto anterior (a formatação de quem digita segue a dele). */
export function toDom(root: HTMLElement, p: Para, pos: Pos): { node: Node; offset: number } | null {
  const pEl = paraEl(root, pos.path);
  if (!pEl) return null;
  const st = starts(p);
  const itemEl = (i: number) => pEl.querySelector<HTMLElement>(`[data-i="${i}"]`);
  let fallback: { node: Node; offset: number } | null = null;
  for (let i = 0; i < p.items.length; i++) {
    const it = p.items[i];
    const s = st[i];
    const e = st[i + 1];
    if (it.t === "text" && pos.off >= s && pos.off <= e && it.text.length > 0) {
      const el = itemEl(i);
      const t = el?.firstChild;
      if (t && t.nodeType === Node.TEXT_NODE) {
        // No começo de um texto, prefira o fim do texto anterior.
        if (pos.off === s && fallback) return fallback;
        return { node: t, offset: pos.off - s };
      }
    }
    if (pos.off === s && itemLen(it) > 0) {
      const el = itemEl(i);
      if (el?.parentNode) return fallback ?? { node: el.parentNode, offset: [...el.parentNode.childNodes].indexOf(el) };
    }
    if (it.t === "text" && pos.off === e && it.text.length > 0) {
      const t = itemEl(i)?.firstChild;
      fallback = t && t.nodeType === Node.TEXT_NODE ? { node: t, offset: it.text.length } : null;
    } else if (itemLen(it) > 0) fallback = null;
  }
  if (fallback) return fallback;
  // Fim do parágrafo: depois do último item (antes do `<br>` e da marca de seção).
  const lastEl = p.items.length ? itemEl(p.items.length - 1) : null;
  if (lastEl?.parentNode) {
    const parent = lastEl.parentNode;
    return { node: parent, offset: [...parent.childNodes].indexOf(lastEl) + 1 };
  }
  // Parágrafo vazio: depois do rótulo da lista, se houver.
  const label = pEl.querySelector(":scope > .w-list");
  return { node: pEl, offset: label ? 1 : 0 };
}

/** Põe a seleção da janela no trecho `a`–`b`. */
export function select(root: HTMLElement, para: (path: Path) => Para | null, a: Pos, b: Pos = a) {
  const pa = para(a.path);
  const pb = para(b.path);
  if (!pa || !pb) return;
  const da = toDom(root, pa, a);
  const db = toDom(root, pb, b);
  if (!da || !db) return;
  const sel = window.getSelection();
  if (!sel) return;
  sel.setBaseAndExtent(da.node, da.offset, db.node, db.offset);
}
