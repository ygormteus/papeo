// Cálculos puros do leitor de PDF (spec 36 R1, R15, R17): faixa de escala da
// imagem, alturas acumuladas e busca da página por deslocamento.

export const SCALES = [0.5, 1, 1.5, 2, 3, 4] as const;
export const MIN_ZOOM = 0.25;
export const MAX_ZOOM = 8;
export const GAP = 14;
export const PAD = 16;

export interface PageSize {
  w: number;
  h: number;
}

export const clampZoom = (z: number) => Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, z));

/** Teto do desenho no papeo-pdf (`MAX_PIXELS` e lado de 16 bits). */
export const MAX_PIXELS = 40_000_000;
const MAX_SIDE = 65_535;

/** Menor faixa >= zoom × dpr (máximo 4) que caiba no teto de pixels da página
 *  `p` (pontos); página enorme usa a maior que caiba, esticada. */
export function scaleBand(zoom: number, dpr: number, p?: PageSize): number {
  const fits = (s: number) =>
    !p || (Math.ceil(p.w * s) * Math.ceil(p.h * s) <= MAX_PIXELS && Math.ceil(Math.max(p.w, p.h) * s) <= MAX_SIDE);
  const ok = SCALES.filter(fits);
  if (!ok.length) return SCALES[0];
  const want = zoom * dpr;
  return ok.find((s) => s >= want - 1e-9) ?? ok[ok.length - 1];
}

/** Tamanho da página na tela (pontos × zoom), trocando eixos em 90/270. */
export function pageBox(p: PageSize, zoom: number, rot: number): { w: number; h: number } {
  const swap = rot % 180 !== 0;
  return { w: (swap ? p.h : p.w) * zoom, h: (swap ? p.w : p.h) * zoom };
}

export interface Layout {
  tops: number[];
  total: number;
  maxW: number;
}

/** Topo de cada página (prefixo de alturas), altura total e largura máxima. */
export function buildLayout(pages: PageSize[], zoom: number, rot: number): Layout {
  const tops = new Array<number>(pages.length);
  let y = PAD;
  let maxW = 0;
  for (let i = 0; i < pages.length; i++) {
    const b = pageBox(pages[i], zoom, rot);
    tops[i] = y;
    y += b.h + GAP;
    if (b.w > maxW) maxW = b.w;
  }
  return { tops, total: y - GAP + PAD, maxW };
}

/** Ponto (x, y) em pontos da página → posição dentro da caixa da página na
 *  tela (já com zoom e giro de `rot` graus no sentido horário, em torno do centro). */
export function boxPoint(p: PageSize, zoom: number, rot: number, x: number, y: number): { x: number; y: number } {
  const b = pageBox(p, zoom, rot);
  const dx = x * zoom - (p.w * zoom) / 2;
  const dy = y * zoom - (p.h * zoom) / 2;
  const a = (rot * Math.PI) / 180;
  const c = Math.round(Math.cos(a));
  const s = Math.round(Math.sin(a));
  return { x: b.w / 2 + dx * c - dy * s, y: b.h / 2 + dx * s + dy * c };
}

// ---- miniaturas ----

export const THUMB_W = 120;
export const THUMB_MAX_H = 200;
/** Espaço abaixo da imagem (número da página) e entre itens. */
const THUMB_LABEL = 22;
const THUMB_GAP = 10;
const THUMB_PAD = 10;

/** Tamanho da miniatura: cabe em THUMB_W × THUMB_MAX_H, mantendo a proporção. */
export function thumbSize(p: PageSize, rot = 0): { w: number; h: number; iw: number; ih: number } {
  // Caixa já girada; `iw`/`ih` é a imagem da página antes do giro.
  const box = pageBox(p, 1, rot);
  const s = Math.min(THUMB_W / Math.max(1, box.w), THUMB_MAX_H / Math.max(1, box.h));
  return {
    w: Math.max(1, Math.round(box.w * s)),
    h: Math.max(1, Math.round(box.h * s)),
    iw: Math.max(1, Math.round(p.w * s)),
    ih: Math.max(1, Math.round(p.h * s)),
  };
}

/** Topo e altura de cada item da lista de miniaturas (imagem + número). */
export function thumbLayout(pages: PageSize[], rot = 0): { tops: number[]; heights: number[]; total: number } {
  const tops = new Array<number>(pages.length);
  const heights = new Array<number>(pages.length);
  let y = THUMB_PAD;
  for (let i = 0; i < pages.length; i++) {
    heights[i] = thumbSize(pages[i], rot).h + THUMB_LABEL;
    tops[i] = y;
    y += heights[i] + THUMB_GAP;
  }
  return { tops, heights, total: y - THUMB_GAP + THUMB_PAD };
}

/** Índice da última página cujo topo é <= y (busca binária). */
export function pageAt(tops: number[], y: number): number {
  let lo = 0;
  let hi = tops.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (tops[mid] <= y) lo = mid;
    else hi = mid - 1;
  }
  return Math.max(0, lo);
}
