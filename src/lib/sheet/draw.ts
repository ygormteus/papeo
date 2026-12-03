// Desenho da grade no <canvas> (spec 35, R18): só as células visíveis, em até
// quatro painéis (cantos congelados por `freeze`). A geometria é compartilhada
// com os eventos do mouse (`Geometry`).

import type { SheetCell, SheetStyle } from "../api";
import { HEADER_H, HEADER_W, MAX_COL, MAX_ROW, cellKey, colLabel, type Merge, type Rect, type SheetData } from "./data";

export interface Palette {
  paper: string;
  headerBg: string;
  headerSel: string;
  headerText: string;
  headerSelText: string;
  line: string;
  lineStrong: string;
  accent: string;
  warn: string;
  danger: string;
  font: string;
}

export interface Pane {
  r0: number;
  r1: number;
  c0: number;
  c1: number;
  /** Posição na tela = origem + início do item (px). */
  ox: number;
  oy: number;
  /** Área do painel na tela. */
  x: number;
  y: number;
  w: number;
  h: number;
}

export class Geometry {
  fr: number;
  fc: number;
  fh: number;
  fw: number;
  panes: Pane[] = [];

  constructor(
    readonly d: SheetData,
    readonly w: number,
    readonly h: number,
    readonly sx: number,
    readonly sy: number,
  ) {
    this.fr = d.freeze?.[0] ?? 0;
    this.fc = d.freeze?.[1] ?? 0;
    this.fh = d.rows.start(this.fr);
    this.fw = d.cols.start(this.fc);
    const bodyW = Math.max(0, w - HEADER_W - this.fw);
    const bodyH = Math.max(0, h - HEADER_H - this.fh);
    const c0 = d.cols.at(this.fw + sx);
    const c1 = Math.min(MAX_COL, d.cols.at(this.fw + sx + bodyW));
    const r0 = d.rows.at(this.fh + sy);
    const r1 = Math.min(MAX_ROW, d.rows.at(this.fh + sy + bodyH));
    const hasR = this.fr > 0;
    const hasC = this.fc > 0;
    if (hasR && hasC)
      this.panes.push({ r0: 0, r1: this.fr - 1, c0: 0, c1: this.fc - 1, ox: HEADER_W, oy: HEADER_H, x: HEADER_W, y: HEADER_H, w: this.fw, h: this.fh });
    if (hasR)
      this.panes.push({ r0: 0, r1: this.fr - 1, c0, c1, ox: HEADER_W - sx, oy: HEADER_H, x: HEADER_W + this.fw, y: HEADER_H, w: bodyW, h: this.fh });
    if (hasC)
      this.panes.push({ r0, r1, c0: 0, c1: this.fc - 1, ox: HEADER_W, oy: HEADER_H - sy, x: HEADER_W, y: HEADER_H + this.fh, w: this.fw, h: bodyH });
    this.panes.push({ r0, r1, c0, c1, ox: HEADER_W - sx, oy: HEADER_H - sy, x: HEADER_W + this.fw, y: HEADER_H + this.fh, w: bodyW, h: bodyH });
  }

  xOf(c: number): number {
    return HEADER_W + this.d.cols.start(c) - (c < this.fc ? 0 : this.sx);
  }

  yOf(r: number): number {
    return HEADER_H + this.d.rows.start(r) - (r < this.fr ? 0 : this.sy);
  }

  /** Retângulo da célula na tela (sem considerar mescla). */
  rect(r: number, c: number) {
    return { x: this.xOf(c), y: this.yOf(r), w: this.d.cols.sizeOf(c), h: this.d.rows.sizeOf(r) };
  }

  /** Retângulo da célula, ampliado para a mescla que a contém. */
  cellRect(r: number, c: number) {
    const m = this.d.mergeAt(r, c);
    if (!m) return this.rect(r, c);
    const a = this.rect(m[0], m[1]);
    const b = this.rect(m[2], m[3]);
    return { x: a.x, y: a.y, w: b.x + b.w - a.x, h: b.y + b.h - a.y };
  }

  colAt(x: number): number {
    const v = x - HEADER_W;
    return Math.min(MAX_COL, this.d.cols.at(v < this.fw ? v : v + this.sx));
  }

  rowAt(y: number): number {
    const v = y - HEADER_H;
    return Math.min(MAX_ROW, this.d.rows.at(v < this.fh ? v : v + this.sy));
  }
}

// ---- cores ----

function rgb(hex: string): [number, number, number] | null {
  const m = /^#([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return null;
  const n = parseInt(m[1], 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function luma(hex: string): number {
  const c = rgb(hex);
  return c ? (0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]) / 255 : 1;
}

/** Cor do texto: a pedida, salvo se quase não se vê sobre o fundo. */
function ink(fg: string | undefined, bg: string): string {
  const dark = luma(bg) < 0.5;
  const auto = dark ? "#f4f4f5" : "#18181b";
  if (!fg || !rgb(fg)) return auto;
  return Math.abs(luma(fg) - luma(bg)) < 0.3 ? auto : fg;
}

// ---- desenho ----

export interface DrawInput {
  g: Geometry;
  pal: Palette;
  dpr: number;
  sel: Rect;
  active: { r: number; c: number };
  /** Linha guia durante o redimensionamento (px na tela). */
  guide: { x?: number; y?: number } | null;
}

const PAD = 4;

export function drawGrid(ctx: CanvasRenderingContext2D, st: DrawInput) {
  const { g, pal } = st;
  ctx.setTransform(st.dpr, 0, 0, st.dpr, 0, 0);
  ctx.fillStyle = pal.headerBg;
  ctx.fillRect(0, 0, g.w, g.h);
  for (const p of g.panes) paintPane(ctx, st, p);
  paintHeaders(ctx, st);
  if (g.fr > 0 || g.fc > 0) {
    ctx.strokeStyle = pal.lineStrong;
    ctx.lineWidth = 1;
    ctx.beginPath();
    if (g.fc > 0) {
      ctx.moveTo(HEADER_W + g.fw + 0.5, 0);
      ctx.lineTo(HEADER_W + g.fw + 0.5, g.h);
    }
    if (g.fr > 0) {
      ctx.moveTo(0, HEADER_H + g.fh + 0.5);
      ctx.lineTo(g.w, HEADER_H + g.fh + 0.5);
    }
    ctx.stroke();
  }
  if (st.guide) {
    ctx.strokeStyle = pal.accent;
    ctx.lineWidth = 1;
    ctx.setLineDash([4, 3]);
    ctx.beginPath();
    if (st.guide.x != null) {
      ctx.moveTo(st.guide.x + 0.5, 0);
      ctx.lineTo(st.guide.x + 0.5, g.h);
    }
    if (st.guide.y != null) {
      ctx.moveTo(0, st.guide.y + 0.5);
      ctx.lineTo(g.w, st.guide.y + 0.5);
    }
    ctx.stroke();
    ctx.setLineDash([]);
  }
}

function paintPane(ctx: CanvasRenderingContext2D, st: DrawInput, p: Pane) {
  const { g, pal } = st;
  const d = g.d;
  if (p.w <= 0 || p.h <= 0 || p.r1 < p.r0 || p.c1 < p.c0) return;
  ctx.save();
  ctx.beginPath();
  ctx.rect(p.x, p.y, p.w, p.h);
  ctx.clip();
  ctx.fillStyle = pal.paper;
  ctx.fillRect(p.x, p.y, p.w, p.h);

  const nc = p.c1 - p.c0 + 1;
  const nr = p.r1 - p.r0 + 1;
  const xs = new Array<number>(nc + 1);
  const ys = new Array<number>(nr + 1);
  for (let i = 0; i < nc; i++) xs[i] = p.ox + d.cols.start(p.c0 + i);
  xs[nc] = p.ox + d.cols.end(p.c1);
  for (let i = 0; i < nr; i++) ys[i] = p.oy + d.rows.start(p.r0 + i);
  ys[nr] = p.oy + d.rows.end(p.r1);

  // Linhas de grade.
  ctx.strokeStyle = pal.line;
  ctx.lineWidth = 1;
  ctx.beginPath();
  for (let i = 1; i <= nc; i++) {
    const x = Math.round(xs[i]) - 0.5;
    ctx.moveTo(x, p.y);
    ctx.lineTo(x, p.y + p.h);
  }
  for (let i = 1; i <= nr; i++) {
    const y = Math.round(ys[i]) - 0.5;
    ctx.moveTo(p.x, y);
    ctx.lineTo(p.x + p.w, y);
  }
  ctx.stroke();

  // Células cobertas por mesclas (só o canto superior esquerdo desenha).
  const covered = new Set<number>();
  const visibleMerges = d.merges.filter((m) => m[0] <= p.r1 && m[2] >= p.r0 && m[1] <= p.c1 && m[3] >= p.c0);
  for (const m of visibleMerges) {
    for (let r = Math.max(m[0], p.r0); r <= Math.min(m[2], p.r1); r++)
      for (let c = Math.max(m[1], p.c0); c <= Math.min(m[3], p.c1); c++) covered.add(cellKey(r, c));
  }

  // Preenchimentos.
  for (let r = p.r0; r <= p.r1; r++) {
    for (let c = p.c0; c <= p.c1; c++) {
      const cell = d.cell(r, c);
      if (!cell || covered.has(cellKey(r, c))) continue;
      const fill = d.styles.get(cell.style)?.fill;
      if (!fill) continue;
      const x = xs[c - p.c0];
      const y = ys[r - p.r0];
      ctx.fillStyle = fill;
      ctx.fillRect(x, y, xs[c - p.c0 + 1] - x, ys[r - p.r0 + 1] - y);
    }
  }
  const mrect = (m: Merge) => {
    const x = p.ox + d.cols.start(m[1]);
    const y = p.oy + d.rows.start(m[0]);
    return { x, y, w: p.ox + d.cols.end(m[3]) - x, h: p.oy + d.rows.end(m[2]) - y };
  };
  for (const m of visibleMerges) {
    const a = mrect(m);
    ctx.fillStyle = d.styleOf(m[0], m[1]).fill ?? pal.paper;
    ctx.fillRect(a.x, a.y, a.w, a.h);
    ctx.strokeStyle = pal.line;
    ctx.strokeRect(Math.round(a.x) + 0.5, Math.round(a.y) + 0.5, a.w - 1, a.h - 1);
  }

  // Textos.
  for (let r = p.r0; r <= p.r1; r++) {
    for (let c = p.c0; c <= p.c1; c++) {
      const cell = d.cell(r, c);
      if (!cell || covered.has(cellKey(r, c))) continue;
      const x = xs[c - p.c0];
      const y = ys[r - p.r0];
      const w = xs[c - p.c0 + 1] - x;
      const h = ys[r - p.r0 + 1] - y;
      if (cell.text !== "") paintText(ctx, st, p, r, c, cell, x, y, w, h);
      paintMarks(ctx, st, cell, x, y, w);
    }
  }
  for (const m of visibleMerges) {
    const cell = d.cell(m[0], m[1]);
    if (!cell) continue;
    const a = mrect(m);
    if (cell.text !== "") paintText(ctx, st, p, m[0], m[1], cell, a.x, a.y, a.w, a.h, true);
    paintMarks(ctx, st, cell, a.x, a.y, a.w);
  }

  paintSpill(ctx, st, p, mrect);
  paintSelection(ctx, st, p, mrect);
  ctx.restore();
}

/** Contorno tracejado da área derramada da célula ativa (spec 45, R13). */
function paintSpill(
  ctx: CanvasRenderingContext2D,
  st: DrawInput,
  p: Pane,
  mrect: (m: Merge) => { x: number; y: number; w: number; h: number },
) {
  const area = st.g.d.spillAt(st.active.r, st.active.c);
  if (!area || area[2] < p.r0 || area[0] > p.r1 || area[3] < p.c0 || area[1] > p.c1) return;
  const a = mrect(area);
  ctx.save();
  ctx.strokeStyle = st.pal.accent;
  ctx.lineWidth = 1;
  ctx.setLineDash([4, 3]);
  ctx.strokeRect(Math.round(a.x) + 1.5, Math.round(a.y) + 1.5, a.w - 3, a.h - 3);
  ctx.restore();
}

function paintMarks(ctx: CanvasRenderingContext2D, st: DrawInput, cell: SheetCell, x: number, y: number, w: number) {
  if (cell.uncalc) {
    ctx.fillStyle = st.pal.warn;
    ctx.beginPath();
    ctx.moveTo(x + w - 7, y + 1);
    ctx.lineTo(x + w - 1, y + 1);
    ctx.lineTo(x + w - 1, y + 7);
    ctx.fill();
  }
  if (cell.circular || cell.spill) {
    ctx.fillStyle = st.pal.danger;
    ctx.beginPath();
    ctx.moveTo(x + 1, y + 1);
    ctx.lineTo(x + 7, y + 1);
    ctx.lineTo(x + 1, y + 7);
    ctx.fill();
  }
}

function fontOf(st: DrawInput, s: SheetStyle): { font: string; px: number } {
  const px = Math.max(6, Math.round((((s.size ?? 11) * 4) / 3) * 10) / 10);
  const family = s.font ? `"${s.font.replace(/"/g, "")}", ${st.pal.font}` : st.pal.font;
  return { font: `${s.i ? "italic " : ""}${s.b ? "bold " : ""}${px}px ${family}`, px };
}

function paintText(
  ctx: CanvasRenderingContext2D,
  st: DrawInput,
  p: Pane,
  r: number,
  c: number,
  cell: SheetCell,
  x: number,
  y: number,
  w: number,
  h: number,
  merged = false,
) {
  const d = st.g.d;
  const s = d.styles.get(cell.style) ?? {};
  const { font, px } = fontOf(st, s);
  ctx.font = font;
  ctx.textBaseline = "top";
  const bg = s.fill ?? st.pal.paper;
  ctx.fillStyle = ink(cell.color ?? s.color, bg);

  let al: string = s.h && s.h !== "general" ? s.h : cell.num ? "right" : cell.center ? "center" : "left";
  if (al === "centerContinuous" || al === "distributed") al = "center";
  if (al === "fill" || al === "justify") al = "left";
  const inner = w - PAD * 2;
  const lineH = Math.round(px * 1.25);

  if (s.wrap) {
    const lines = wrapLines(ctx, cell.text, Math.max(10, inner));
    const total = lines.length * lineH;
    let ty =
      s.v === "top" || s.v === "justify"
        ? y + 2
        : s.v === "center" || s.v === "distributed"
          ? y + (h - total) / 2
          : y + h - total - 2;
    ctx.save();
    ctx.beginPath();
    ctx.rect(x, y, w, h);
    ctx.clip();
    for (const line of lines) {
      const tw = ctx.measureText(line).width;
      const tx = al === "right" ? x + w - PAD - tw : al === "center" ? x + (w - tw) / 2 : x + PAD;
      ctx.fillText(line, tx, ty);
      decorate(ctx, s, tx, ty, tw, px);
      ty += lineH;
    }
    ctx.restore();
    return;
  }

  const text = cell.text.replace(/\s*\n\s*/g, " ");
  let tw = ctx.measureText(text).width;
  const ty =
    s.v === "top" || s.v === "justify"
      ? y + 2
      : s.v === "center" || s.v === "distributed"
        ? y + (h - px) / 2
        : y + h - px - 3;
  let shown = text;
  let left = x;
  let right = x + w;
  if (tw > inner) {
    if (cell.num) {
      // Número que não cabe: ####, como o Excel.
      const hash = ctx.measureText("#").width || 7;
      shown = "#".repeat(Math.max(1, Math.floor(inner / hash)));
      tw = ctx.measureText(shown).width;
    } else if (!merged) {
      // Texto transborda para as vizinhas vazias.
      const need = tw + PAD * 2;
      const canUse = (cc: number) =>
        cc >= 0 && cc <= MAX_COL && !d.hasText(r, cc) && !d.mergeAt(r, cc) && d.has({ r1: r, c1: cc, r2: r, c2: cc });
      let extra = w;
      if (al !== "right") {
        for (let cc = c + 1; extra < need && cc < c + 60 && canUse(cc); cc++) {
          const sz = d.cols.sizeOf(cc);
          extra += sz;
          right += sz;
        }
      }
      if (al !== "left") {
        for (let cc = c - 1; extra < need && cc > c - 60 && canUse(cc); cc--) {
          const sz = d.cols.sizeOf(cc);
          extra += sz;
          left -= sz;
        }
      }
    }
  }
  const span = right - left;
  const tx = al === "right" ? right - PAD - tw : al === "center" ? left + (span - tw) / 2 : left + PAD;
  ctx.save();
  ctx.beginPath();
  ctx.rect(Math.max(left, p.x), y, right - Math.max(left, p.x), h);
  ctx.clip();
  ctx.fillText(shown, tx, ty);
  decorate(ctx, s, tx, ty, tw, px);
  ctx.restore();
}

function decorate(ctx: CanvasRenderingContext2D, s: SheetStyle, x: number, y: number, w: number, px: number) {
  if (s.u) ctx.fillRect(x, Math.round(y + px * 1.05), w, 1);
  if (s.s) ctx.fillRect(x, Math.round(y + px * 0.55), w, 1);
}

function wrapLines(ctx: CanvasRenderingContext2D, text: string, width: number): string[] {
  const out: string[] = [];
  for (const para of text.split("\n")) {
    let line = "";
    for (const word of para.split(/(\s+)/)) {
      const test = line + word;
      if (line && ctx.measureText(test).width > width) {
        out.push(line.trimEnd());
        line = word.trimStart();
      } else line = test;
      // Palavra maior que a largura: quebra por caractere.
      while (ctx.measureText(line).width > width && line.length > 1) {
        let n = line.length - 1;
        while (n > 1 && ctx.measureText(line.slice(0, n)).width > width) n--;
        out.push(line.slice(0, n));
        line = line.slice(n);
      }
    }
    out.push(line.trimEnd());
  }
  return out;
}

function paintSelection(
  ctx: CanvasRenderingContext2D,
  st: DrawInput,
  p: Pane,
  mrect: (m: Merge) => { x: number; y: number; w: number; h: number },
) {
  const d = st.g.d;
  const sel = d.grow(st.sel);
  if (sel.r2 < p.r0 || sel.r1 > p.r1 || sel.c2 < p.c0 || sel.c1 > p.c1) return;
  const a = mrect([sel.r1, sel.c1, sel.r2, sel.c2]);
  const am = d.mergeAt(st.active.r, st.active.c);
  const act = mrect(am ?? [st.active.r, st.active.c, st.active.r, st.active.c]);
  const single = sel.r1 === sel.r2 && sel.c1 === sel.c2;
  ctx.save();
  if (!single) {
    ctx.fillStyle = st.pal.accent;
    ctx.globalAlpha = 0.12;
    ctx.beginPath();
    ctx.rect(a.x, a.y, a.w, a.h);
    ctx.rect(act.x, act.y, act.w, act.h);
    ctx.fill("evenodd");
    ctx.globalAlpha = 1;
  }
  ctx.strokeStyle = st.pal.accent;
  ctx.lineWidth = 2;
  ctx.strokeRect(a.x + 0.5, a.y + 0.5, a.w - 1, a.h - 1);
  ctx.restore();
}

function paintHeaders(ctx: CanvasRenderingContext2D, st: DrawInput) {
  const { g, pal, sel } = st;
  const d = g.d;
  ctx.font = `12px ${pal.font}`;
  ctx.textBaseline = "middle";
  ctx.textAlign = "center";
  const wholeCols = sel.r1 === 0 && sel.r2 === MAX_ROW;
  const wholeRows = sel.c1 === 0 && sel.c2 === MAX_COL;

  const colRange = (a: number, b: number, x0: number, x1: number) => {
    for (let c = a; c <= b; c++) {
      const x = g.xOf(c);
      const w = d.cols.sizeOf(c);
      if (x + w < x0 || x > x1) continue;
      const on = c >= sel.c1 && c <= sel.c2;
      ctx.fillStyle = on ? (wholeCols ? pal.accent : pal.headerSel) : pal.headerBg;
      ctx.fillRect(x, 0, w, HEADER_H);
      ctx.fillStyle = on ? (wholeCols ? "#ffffff" : pal.headerSelText) : pal.headerText;
      ctx.save();
      ctx.beginPath();
      ctx.rect(x, 0, w, HEADER_H);
      ctx.clip();
      ctx.fillText(colLabel(c), x + w / 2, HEADER_H / 2 + 1);
      ctx.restore();
      ctx.fillStyle = pal.line;
      ctx.fillRect(Math.round(x + w) - 1, 0, 1, HEADER_H);
    }
  };
  const rowRange = (a: number, b: number, y0: number, y1: number) => {
    for (let r = a; r <= b; r++) {
      const y = g.yOf(r);
      const h = d.rows.sizeOf(r);
      if (y + h < y0 || y > y1) continue;
      const on = r >= sel.r1 && r <= sel.r2;
      ctx.fillStyle = on ? (wholeRows ? pal.accent : pal.headerSel) : pal.headerBg;
      ctx.fillRect(0, y, HEADER_W, h);
      ctx.fillStyle = on ? (wholeRows ? "#ffffff" : pal.headerSelText) : pal.headerText;
      ctx.save();
      ctx.beginPath();
      ctx.rect(0, y, HEADER_W, h);
      ctx.clip();
      ctx.fillText(String(r + 1), HEADER_W / 2, y + h / 2 + 1);
      ctx.restore();
      ctx.fillStyle = pal.line;
      ctx.fillRect(0, Math.round(y + h) - 1, HEADER_W, 1);
    }
  };
  // Cabeçalhos dos painéis rolantes primeiro, depois os congelados por cima.
  const scrolling = g.panes[g.panes.length - 1];
  ctx.save();
  ctx.beginPath();
  ctx.rect(HEADER_W + g.fw, 0, Math.max(0, g.w - HEADER_W - g.fw), HEADER_H);
  ctx.clip();
  colRange(scrolling.c0, scrolling.c1, HEADER_W + g.fw, g.w);
  ctx.restore();
  if (g.fc > 0) colRange(0, g.fc - 1, HEADER_W, HEADER_W + g.fw);
  ctx.save();
  ctx.beginPath();
  ctx.rect(0, HEADER_H + g.fh, HEADER_W, Math.max(0, g.h - HEADER_H - g.fh));
  ctx.clip();
  rowRange(scrolling.r0, scrolling.r1, HEADER_H + g.fh, g.h);
  ctx.restore();
  if (g.fr > 0) rowRange(0, g.fr - 1, HEADER_H, HEADER_H + g.fh);

  // Canto (selecionar tudo) e bordas.
  ctx.fillStyle = pal.headerBg;
  ctx.fillRect(0, 0, HEADER_W, HEADER_H);
  ctx.fillStyle = pal.line;
  ctx.fillRect(0, HEADER_H - 1, g.w, 1);
  ctx.fillRect(HEADER_W - 1, 0, 1, g.h);
  ctx.fillStyle = pal.headerText;
  ctx.globalAlpha = 0.5;
  ctx.beginPath();
  ctx.moveTo(HEADER_W - 6, HEADER_H - 14);
  ctx.lineTo(HEADER_W - 6, HEADER_H - 6);
  ctx.lineTo(HEADER_W - 14, HEADER_H - 6);
  ctx.fill();
  ctx.globalAlpha = 1;
  ctx.textAlign = "left";
}
