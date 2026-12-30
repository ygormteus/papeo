// Imagens no meio do texto do e-mail (spec 64). Enquanto se digita, o HTML do
// editor leva só um marcador no lugar de cada imagem: copiar e comparar vários
// MB de base64 a cada tecla travaria a escrita. A imagem volta ao HTML ao
// salvar, enviar ou passar o editor para uma janela.

/** Tipos que o envio aceita no texto (`signature::IMAGE_TYPES`). */
const DATA_IMAGE = /^data:image\/(png|jpeg|gif|webp);base64,[a-z0-9+/=\s]+$/i;

export const isInlineImage = (src: string) => DATA_IMAGE.test(src.trim());

const mark = (id: string) => `\u{E000}img-${id}\u{E000}`;
const MARKS = /src="\u{E000}img-(\d+)\u{E000}"/gu;

function base64Bytes(url: string): number {
  const data = url.slice(url.indexOf(",") + 1);
  const pad = data.endsWith("==") ? 2 : data.endsWith("=") ? 1 : 0;
  return Math.max(0, Math.floor((data.length * 3) / 4) - pad);
}

export class InlineImages {
  #urls = new Map<string, string>();

  add(url: string): string {
    const id = String(this.#urls.size + 1);
    this.#urls.set(id, url);
    return id;
  }

  /** Endereço que representa a imagem no HTML do editor. */
  mark(id: string): string | null {
    return this.#urls.has(id) ? mark(id) : null;
  }

  /** HTML com as imagens de volta. */
  expand(html: string): string {
    return html.replace(MARKS, (all, id: string) => {
      const url = this.#urls.get(id);
      return url ? `src="${url}"` : all;
    });
  }

  /** Bytes das imagens que estão no HTML (a repetida conta uma vez). */
  bytes(html: string): number {
    const ids = new Set(Array.from(html.matchAll(MARKS), (m) => m[1]));
    let total = 0;
    for (const id of ids) total += base64Bytes(this.#urls.get(id) ?? "");
    return total;
  }
}

/** O que fazer com arquivos colados (spec 64, R2–R4): `text` cola só o texto;
 * `inline` vai para o texto; `attach` vira anexo. */
export function pastedFiles<F extends { name: string; type: string }>(
  files: F[],
  plain: string,
): { text: boolean; inline: F[]; attach: F[] } {
  // Planilhas e documentos copiam também uma figura do trecho: vale o texto.
  // Arquivo copiado traz o próprio nome como texto: vale o arquivo.
  const names = new Set(files.map((f) => f.name.trim()));
  const lines = plain.split(/\r?\n/).map((l) => l.trim().replace(/^.*[\\/]/, "")).filter(Boolean);
  const onlyNames = lines.every((l) => names.has(l));
  if (!files.length || !onlyNames) return { text: true, inline: [], attach: [] };
  // Captura de tela e "copiar imagem" chegam com o nome que o navegador dá.
  const inline = files.filter((f) => /^image\.(png|jpe?g|gif|webp)$/i.test(f.name) && /^image\/(png|jpeg|gif|webp)$/i.test(f.type));
  return { text: false, inline, attach: files.filter((f) => !inline.includes(f)) };
}
