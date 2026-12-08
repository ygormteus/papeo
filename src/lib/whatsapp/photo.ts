// Foto quadrada em JPEG para o perfil e para o grupo (spec 52, R53/R55).
import { t } from "../i18n.svelte";

const MAX_BYTES = 1024 * 1024;

type Source = { image: CanvasImageSource; width: number; height: number; done: () => void };

async function open(file: Blob): Promise<Source> {
  if (typeof createImageBitmap === "function") {
    try {
      const bmp = await createImageBitmap(file);
      return { image: bmp, width: bmp.width, height: bmp.height, done: () => bmp.close() };
    } catch {
      // Cai no <img> abaixo.
    }
  }
  const url = URL.createObjectURL(file);
  try {
    const img = new Image();
    img.decoding = "async";
    img.src = url;
    await img.decode();
    return { image: img, width: img.naturalWidth, height: img.naturalHeight, done: () => URL.revokeObjectURL(url) };
  } catch (e) {
    URL.revokeObjectURL(url);
    throw e;
  }
}

function toBlob(canvas: HTMLCanvasElement, quality: number): Promise<Blob | null> {
  return new Promise((resolve) => canvas.toBlob(resolve, "image/jpeg", quality));
}

/** Recorta o centro da imagem em quadrado, reduz para `size` × `size` e devolve o JPEG. */
export async function squareJpeg(file: Blob, size = 640): Promise<Uint8Array> {
  let src: Source | null = null;
  try {
    src = await open(file);
    const side = Math.min(src.width, src.height);
    if (!side) throw new Error("vazia");
    const canvas = document.createElement("canvas");
    canvas.width = size;
    canvas.height = size;
    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error("sem canvas");
    ctx.fillStyle = "#ffffff"; // PNG/WebP transparentes viram fundo branco no JPEG.
    ctx.fillRect(0, 0, size, size);
    ctx.imageSmoothingQuality = "high";
    const sx = (src.width - side) / 2;
    const sy = (src.height - side) / 2;
    ctx.drawImage(src.image, sx, sy, side, side, 0, 0, size, size);

    let blob: Blob | null = null;
    for (const q of [0.9, 0.8, 0.7]) {
      blob = await toBlob(canvas, q);
      if (!blob) break;
      if (blob.size <= MAX_BYTES) break;
    }
    if (!blob) throw new Error("sem jpeg");
    return new Uint8Array(await blob.arrayBuffer());
  } catch {
    // Texto puro (como os erros do backend): quem chama mostra com `String(e)`.
    throw t("Não deu para abrir a imagem.");
  } finally {
    src?.done();
  }
}
