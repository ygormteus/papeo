// Foto e vídeo de status preparados no leitor (spec 52, R61): JPEG de até
// 1600 px, miniatura de até 100 px e duração/quadro do vídeo.
import { t } from "../i18n.svelte";

export const STATUS_PHOTO_SIDE = 1600;
export const STATUS_THUMB_SIDE = 100;
export const STATUS_VIDEO_BYTES = 16 * 1024 * 1024;
export const STATUS_VIDEO_SECONDS = 60;

function fit(width: number, height: number, max: number) {
  const k = Math.min(1, max / Math.max(width, height));
  return { w: Math.max(1, Math.round(width * k)), h: Math.max(1, Math.round(height * k)) };
}

function toJpeg(source: CanvasImageSource, width: number, height: number, max: number, quality: number) {
  const { w, h } = fit(width, height, max);
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("sem canvas");
  ctx.fillStyle = "#ffffff"; // PNG/WebP transparentes viram fundo branco no JPEG.
  ctx.fillRect(0, 0, w, h);
  ctx.imageSmoothingQuality = "high";
  ctx.drawImage(source, 0, 0, w, h);
  return new Promise<Uint8Array>((resolve, reject) =>
    canvas.toBlob(
      (blob) => (blob ? void blob.arrayBuffer().then((b) => resolve(new Uint8Array(b)), reject) : reject(new Error("sem jpeg"))),
      "image/jpeg",
      quality,
    ),
  );
}

/** Foto reduzida (lado maior até `max`) e a miniatura, ambas em JPEG. */
export async function photoJpegs(file: Blob): Promise<{ photo: Uint8Array; thumb: Uint8Array }> {
  let bmp: ImageBitmap | null = null;
  let url = "";
  try {
    let source: CanvasImageSource;
    let width: number;
    let height: number;
    if (typeof createImageBitmap === "function") {
      try {
        bmp = await createImageBitmap(file);
        source = bmp;
        width = bmp.width;
        height = bmp.height;
      } catch {
        bmp = null;
      }
    }
    if (!bmp) {
      url = URL.createObjectURL(file);
      const img = new Image();
      img.decoding = "async";
      img.src = url;
      await img.decode();
      source = img;
      width = img.naturalWidth;
      height = img.naturalHeight;
    }
    if (!width! || !height!) throw new Error("vazia");
    const photo = await toJpeg(source!, width, height, STATUS_PHOTO_SIDE, 0.85);
    const thumb = await toJpeg(source!, width, height, STATUS_THUMB_SIDE, 0.7);
    return { photo, thumb };
  } catch {
    // Texto puro (como os erros do backend): quem chama mostra com `errorMessage`.
    throw t("Não deu para abrir a imagem.");
  } finally {
    bmp?.close();
    if (url) URL.revokeObjectURL(url);
  }
}

function once(target: HTMLVideoElement, ok: string, ms = 10000) {
  return new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => done(new Error("tempo")), ms);
    const done = (err?: Error) => {
      clearTimeout(timer);
      target.removeEventListener(ok, onOk);
      target.removeEventListener("error", onErr);
      if (err) reject(err);
      else resolve();
    };
    const onOk = () => done();
    const onErr = () => done(new Error("erro"));
    target.addEventListener(ok, onOk);
    target.addEventListener("error", onErr);
  });
}

/** Duração (s) e um quadro em JPEG (miniatura) de um vídeo, lidos no leitor. */
export async function videoInfo(file: Blob): Promise<{ duration: number; thumb: Uint8Array }> {
  const url = URL.createObjectURL(file);
  const video = document.createElement("video");
  try {
    video.muted = true;
    video.preload = "auto";
    video.src = url;
    await once(video, "loadedmetadata");
    const duration = video.duration;
    if (!Number.isFinite(duration) || duration <= 0) throw new Error("duração");
    // O quadro vem logo depois do começo (o primeiro costuma ser preto).
    video.currentTime = Math.min(0.5, duration / 2);
    await once(video, "seeked");
    if (!video.videoWidth || !video.videoHeight) throw new Error("sem imagem");
    const thumb = await toJpeg(video, video.videoWidth, video.videoHeight, STATUS_THUMB_SIDE, 0.7);
    return { duration, thumb };
  } catch {
    throw t("Não deu para ler o vídeo. Use um MP4.");
  } finally {
    video.removeAttribute("src");
    video.load();
    URL.revokeObjectURL(url);
  }
}
