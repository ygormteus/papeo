// Formatação do arquivo → CSS da tela (spec 50 R3). Puro: `pnpm test`.
import type { Border, ParaFmt, RunFmt } from "./types";

/** Twips → pontos. */
export const pt = (twips: number) => `${+(twips / 20).toFixed(2)}pt`;

/** Fontes de reserva parecidas com as do Office (métricas iguais quando há). */
const FALLBACK: Record<string, string> = {
  calibri: '"Carlito", "Segoe UI", sans-serif',
  cambria: '"Caladea", Georgia, serif',
  arial: '"Liberation Sans", Helvetica, sans-serif',
  "times new roman": '"Liberation Serif", Times, serif',
  "courier new": '"Liberation Mono", Courier, monospace',
  aptos: '"Segoe UI", Calibri, sans-serif',
};

/** Nome de fonte do arquivo só com letras, números, espaço e `.-_&'+`
 *  (nada que feche a string do CSS e abra outra declaração, R21). */
export function cleanFont(name: string): string {
  return name.replace(/[^\p{L}\p{N} .\-_&'+]/gu, "").trim().slice(0, 64);
}

export function fontFamily(name: string): string {
  const clean = cleanFont(name);
  const fallback = FALLBACK[clean.toLowerCase()] ?? "sans-serif";
  return clean ? `"${clean}", ${fallback}` : fallback;
}

const hex = (c: string) => (/^[0-9a-fA-F]{6}$/.test(c) ? `#${c}` : null);

const UNDERLINE: Record<string, string> = {
  double: "double",
  dotted: "dotted",
  dottedHeavy: "dotted",
  dash: "dashed",
  dashedHeavy: "dashed",
  dashLong: "dashed",
  dashLongHeavy: "dashed",
  dotDash: "dashed",
  dotDotDash: "dashed",
  wave: "wavy",
  wavyHeavy: "wavy",
  wavyDouble: "wavy",
};

/** Propriedades CSS de um trecho. */
export function runStyle(f: RunFmt): Record<string, string> {
  const s: Record<string, string> = {};
  if (f.font) s["font-family"] = fontFamily(f.font);
  if (f.size) s["font-size"] = `${f.size / 2}pt`;
  if (f.bold) s["font-weight"] = "bold";
  if (f.italic) s["font-style"] = "italic";
  const lines: string[] = [];
  if (f.underline && f.underline !== "none") lines.push("underline");
  if (f.strike || f.dstrike) lines.push("line-through");
  if (lines.length) {
    s["text-decoration-line"] = lines.join(" ");
    const kind = f.dstrike && !f.underline ? "double" : UNDERLINE[f.underline ?? ""];
    if (kind) s["text-decoration-style"] = kind;
  }
  const color = f.color && hex(f.color);
  if (color) s.color = color;
  const mark = f.highlight && hex(f.highlight);
  if (mark) s["background-color"] = mark;
  if (f.vert === 1 || f.vert === 2) {
    s["vertical-align"] = f.vert === 1 ? "super" : "sub";
    s["font-size"] = `${((f.size ?? 22) / 2) * 0.65}pt`;
  }
  if (f.caps) s["text-transform"] = "uppercase";
  else if (f.smallCaps) s["font-variant"] = "small-caps";
  if (f.hidden) s.display = "none";
  return s;
}

/** Propriedades CSS de um parágrafo. Espaço antes e depois vão como
 *  `padding`: no Word eles somam, e margens de CSS se sobrepõem. */
export function paraStyle(p: ParaFmt): Record<string, string> {
  const s: Record<string, string> = {};
  s["text-align"] = ["left", "center", "right", "justify"][p.align] ?? "left";
  if (p.indLeft) s["margin-left"] = pt(p.indLeft);
  if (p.indRight) s["margin-right"] = pt(p.indRight);
  if (p.indFirst) s["text-indent"] = pt(p.indFirst);
  if (p.before) s["padding-top"] = pt(p.before);
  if (p.after) s["padding-bottom"] = pt(p.after);
  if (p.line) {
    const [v, rule] = p.line;
    // "Múltiplo": 240 = linha simples (a fonte dá ~1,15 da altura).
    s["line-height"] = rule === 0 ? `${+((v / 240) * 1.15).toFixed(3)}` : pt(v);
  }
  const shade = p.shading && hex(p.shading);
  if (shade) s["background-color"] = shade;
  if (p.bidi) s.direction = "rtl";
  return s;
}

const BORDER: Record<string, string> = {
  double: "double",
  dotted: "dotted",
  dashed: "dashed",
  dashSmallGap: "dashed",
  dotDash: "dashed",
  dotDotDash: "dashed",
  triple: "double",
  inset: "inset",
  outset: "outset",
  threeDEmboss: "ridge",
  threeDEngrave: "groove",
};

/** Borda do arquivo (oitavos de ponto) → `border` do CSS. */
export function borderCss(b: Border | undefined): string {
  if (!b) return "none";
  const w = Math.max(b.size / 8, 0.5);
  const style = BORDER[b.style] ?? "solid";
  return `${style === "double" ? Math.max(w, 2.25) : w}pt ${style} ${(b.color && hex(b.color)) ?? "#000"}`;
}

/** `{a: "b"}` → `a: b;` (para `style`). */
export const css = (s: Record<string, string>) =>
  Object.entries(s)
    .map(([k, v]) => `${k}: ${v};`)
    .join(" ");

/** Cor estável por autor das alterações controladas (R13). */
export function authorColor(author: string): string {
  const palette = ["#c0392b", "#2463b0", "#1e8449", "#8e44ad", "#b9770e", "#117a8b"];
  let h = 0;
  for (const ch of author) h = (h * 31 + ch.codePointAt(0)!) >>> 0;
  return palette[h % palette.length];
}

/** Tipo MIME da imagem pela extensão da parte (`word/media/image1.png`). */
export function imageType(part: string): string {
  const ext = part.slice(part.lastIndexOf(".") + 1).toLowerCase();
  const types: Record<string, string> = {
    png: "image/png",
    jpg: "image/jpeg",
    jpeg: "image/jpeg",
    gif: "image/gif",
    bmp: "image/bmp",
    svg: "image/svg+xml",
    webp: "image/webp",
    tif: "image/tiff",
    tiff: "image/tiff",
  };
  return types[ext] ?? "application/octet-stream";
}

/** EMU → pontos. */
export const emuPt = (emu: number) => `${+(emu / 12700).toFixed(2)}pt`;
