/** Descarte por ordem de inserção. A reprodução ativa pode exceder a meta. */
export function trimCache<K, V>(cache: Map<K, V>, maxEntries: number, maxBytes: number, weight: (value: V) => number, protectedKeys: ReadonlySet<K> = new Set()): void {
  let bytes = 0;
  for (const value of cache.values()) bytes += weight(value);
  for (const [key, value] of cache) {
    if (cache.size <= maxEntries && bytes <= maxBytes) break;
    if (protectedKeys.has(key)) continue;
    cache.delete(key);
    bytes -= weight(value);
  }
}

/** A string pode ocupar dois bytes por unidade UTF-16. */
export const stringBytes = (value: string): number => value.length * 2;

/** Guarda a imagem somente perto da tela. Respostas antigas não podem
 * repor imagens de elementos que já saíram ou foram destruídos. */
export function observeMedia(
  node: HTMLElement,
  load: () => Promise<string | null>,
  show: (data: string | null) => void,
  rootMargin = "0px",
) {
  let generation = 0;
  let disposed = false;
  let nearby = false;
  let objectUrl: string | null = null;
  const page = node.ownerDocument;

  function release() {
    if (objectUrl) URL.revokeObjectURL(objectUrl);
    objectUrl = null;
  }
  function refresh() {
    const request = ++generation;
    if (!nearby || page?.hidden) {
      show(null);
      release();
      return;
    }
    load().then((data) => {
      const temporary = data?.startsWith("blob:") ? data : null;
      if (disposed || request !== generation) {
        if (temporary) URL.revokeObjectURL(temporary);
        return;
      }
      release();
      objectUrl = temporary;
      show(data);
    }).catch(() => {}); // A próxima entrada na tela tenta outra vez.
  }
  const observer = new IntersectionObserver((entries) => {
    if (disposed) return;
    nearby = !!entries.at(-1)?.isIntersecting;
    refresh();
  }, { rootMargin });
  page?.addEventListener("visibilitychange", refresh);
  observer.observe(node);
  return {
    destroy() {
      disposed = true;
      observer.disconnect();
      page?.removeEventListener("visibilitychange", refresh);
      show(null);
      release();
    },
  };
}


/** Reduz a foto no decodificador, antes da primeira pintura. Apenas as
 * fotos JPEG têm dimensões conhecidas e não precisam preservar animação.
 * O visualizador, o salvamento e o reenvio continuam usando o original. */
export function previewSize(width: number, height: number, scale: number) {
  if (!(Number.isSafeInteger(width) && Number.isSafeInteger(height) && width > 0 && height > 0)) return;
  const max = 360 * Math.max(1, Math.min(2, scale || 1));
  const ratio = max / Math.max(width, height);
  if (ratio >= 1) return;
  return { resizeWidth: Math.max(1, Math.round(width * ratio)), resizeHeight: Math.max(1, Math.round(height * ratio)) };
}

/** Enquadramento de wa_media(binary). Só tipos que podem ser apresentados
 * no leitor. A cópia do Blob não precisa de string ou decodificação Base64. */
export function mediaBlob(data: ArrayBuffer): Blob {
  const bytes = new Uint8Array(data);
  const n = bytes.at(-1) ?? 0;
  if (n < 1 || n > 32 || n >= bytes.length - 1) throw new Error("Invalid media");
  const mime = new TextDecoder().decode(bytes.subarray(-n - 1, -1));
  if (!/^(?:image\/(?:jpeg|png|gif|webp)|audio\/(?:ogg|mpeg|mp4)|video\/mp4)$/.test(mime)) {
    throw new Error("Invalid media type");
  }
  return new Blob([bytes.subarray(0, -n - 1)], { type: mime });
}

export async function photoPreview(data: string | Blob, width: number, height: number): Promise<string> {
  const original = () => typeof data === "string" ? data : URL.createObjectURL(data);
  const prefix = "data:image/jpeg;base64,";
  const size = previewSize(width, height, globalThis.devicePixelRatio);
  const jpeg = typeof data === "string" ? data.startsWith(prefix) : data.type === "image/jpeg";
  if (!size || !jpeg || typeof createImageBitmap !== "function") return original();
  const fromUrl = (url: string) => {
    const encoded = url.slice(prefix.length);
    const native = (Uint8Array as typeof Uint8Array & { fromBase64?(value: string): Uint8Array<ArrayBuffer> }).fromBase64;
    const decode = () => {
      const raw = atob(encoded);
      const buffer = new Uint8Array(raw.length);
      for (let i = 0; i < raw.length; i++) buffer[i] = raw.charCodeAt(i);
      return buffer;
    };
    const binary = native ? native(encoded) : decode();
    return new Blob([binary], { type: "image/jpeg" });
  };
  try {
    const bitmap = await createImageBitmap(typeof data === "string" ? fromUrl(data) : data, size);
    try {
      if (bitmap.width > 720 || bitmap.height > 720) return original();
      const canvas = document.createElement("canvas");
      canvas.width = bitmap.width;
      canvas.height = bitmap.height;
      const ctx = canvas.getContext("2d");
      if (!ctx) return original();
      ctx.drawImage(bitmap, 0, 0);
      const thumb = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/jpeg", 0.86));
      return thumb ? URL.createObjectURL(thumb) : original();
    } finally {
      bitmap.close();
    }
  } catch {
    return original();
  }
}
