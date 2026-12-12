// Texto e links de uma página, prontos para a camada de texto (spec 36 R5, R7).
// Uma entrada por página pedida, com teto: as páginas longe da vista saem.

import { pdfApi, type PdfLink, type PdfRect, type PdfText } from "../api";

/** Palavra posicionada. `txt` já traz o separador (" " entre palavras, "\n" no
 *  fim da linha) para a cópia nativa sair com espaços e quebras. */
export interface TextRow {
  txt: string;
  r: PdfRect;
  /** Fator horizontal para o texto medido ocupar a largura do retângulo. */
  k: number;
  rtl: boolean;
}

export interface PageData {
  rows: TextRow[];
  links: PdfLink[];
}

let ctx: CanvasRenderingContext2D | null | undefined;
/** Largura de `s` a 100px em sans-serif (a fonte da camada de texto). */
function width100(s: string): number {
  if (ctx === undefined) {
    ctx = typeof document === "undefined" ? null : document.createElement("canvas").getContext("2d");
    if (ctx) ctx.font = "100px sans-serif";
  }
  return ctx ? ctx.measureText(s).width : s.length * 55;
}

/** Fator de `scaleX` para a palavra, com `font-size` igual à altura do retângulo. */
export function wordScale(t: string, r: PdfRect): number {
  const h = r[3] - r[1];
  const want = r[2] - r[0];
  const natural = (width100(t) * h) / 100;
  if (!(natural > 0) || !(want > 0)) return 1;
  return Math.min(20, Math.max(0.05, want / natural));
}

export function buildRows(text: PdfText): TextRow[] {
  const rows: TextRow[] = [];
  const lines = text.lines.length ? text.lines : [{ from: 0, to: text.words.length, rtl: false }];
  for (const ln of lines) {
    const to = Math.min(ln.to, text.words.length);
    for (let i = Math.max(0, ln.from); i < to; i++) {
      const w = text.words[i];
      rows.push({ txt: w.t + (i + 1 < to ? " " : "\n"), r: w.r, k: wordScale(w.t, w.r), rtl: ln.rtl });
    }
  }
  return rows;
}

/** Cache LRU de páginas (texto + links), com pedidos repetidos compartilhados. */
export function createPageData(max = 60): (page: number) => Promise<PageData> {
  const cache = new Map<number, Promise<PageData>>();
  return (page) => {
    let p = cache.get(page);
    if (p) {
      cache.delete(page);
      cache.set(page, p);
      return p;
    }
    // Links depois do texto: o texto passa pela fila do trabalhador (pode
    // vir `busy`, e a página tenta de novo); os links não, então só saem
    // para páginas cujo texto já entrou.
    p = pdfApi.text(page).then(async (text) => ({
      rows: buildRows(text),
      links: await pdfApi.links(page).catch(() => [] as PdfLink[]),
    }));
    cache.set(page, p);
    p.catch(() => { if (cache.get(page) === p) cache.delete(page); });
    while (cache.size > max) {
      const oldest = cache.keys().next();
      if (oldest.done) break;
      cache.delete(oldest.value);
    }
    return p;
  };
}
