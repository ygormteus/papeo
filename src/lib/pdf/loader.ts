// Carrega uma imagem de página/miniatura só depois que a rolagem/zoom param um
// instante (página que passa num quadro não vira desenho). O backend responde
// 503 com fila cheia e o `<img>` não distingue o motivo: tenta de novo algumas
// vezes. Devolve o cancelamento.

export const SETTLE_MS = 120;
export const RETRIES = [400, 1000, 2500];

export function loadImage(url: string, onLoad: () => void, onFail: () => void, settle = SETTLE_MS): () => void {
  let img: HTMLImageElement | null = null;
  let tries = 0;
  let timer = setTimeout(load, settle);
  function load() {
    img = new Image();
    img.onload = onLoad;
    img.onerror = () => {
      if (tries < RETRIES.length) timer = setTimeout(load, RETRIES[tries++]);
      else onFail();
    };
    img.src = url;
  }
  return () => {
    clearTimeout(timer);
    if (img) {
      img.onload = null;
      img.onerror = null;
      img.src = "";
    }
  };
}
