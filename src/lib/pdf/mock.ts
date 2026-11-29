// Backend de PDF simulado para `pnpm dev` no navegador (`#pdf`): ~300 páginas
// A4, algumas em paisagem. No navegador não há protocolo `papeo-pdf`; a
// imagem de cada página é um SVG em data URL (número grande e moldura).

import type { PdfMeta } from "../api";

export function createPdfMock() {
  const pages = Array.from({ length: 300 }, (_, i) => (i % 17 === 5 ? { w: 842, h: 595 } : { w: 595, h: 842 }));
  (window as { __PAPEO_PDF_MOCK?: unknown }).__PAPEO_PDF_MOCK = (i: number, w: number, h: number) => {
    const svg =
      `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">` +
      `<rect width="${w}" height="${h}" fill="#fff"/>` +
      `<rect x="20" y="20" width="${w - 40}" height="${h - 40}" fill="none" stroke="#3b82f6" stroke-width="3"/>` +
      `<text x="${w / 2}" y="${h / 2}" font-size="160" font-family="sans-serif" text-anchor="middle" fill="#52525b">${i + 1}</text>` +
      `<text x="40" y="60" font-size="20" font-family="sans-serif" fill="#a1a1aa">top-left</text></svg>`;
    return "data:image/svg+xml;utf8," + encodeURIComponent(svg);
  };
  return (cmd: string): unknown => {
    if (cmd === "pdf_meta") {
      const m: PdfMeta = { title: "Documento de teste.pdf", path: null, pages, lang: "pt" };
      return m;
    }
    if (cmd === "pdf_close") return undefined;
    throw new Error(`mock: comando ${cmd} não existe`);
  };
}
