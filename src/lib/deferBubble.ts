/** A altura inicial do histórico precisa ser real para preservar a âncora.
 * O navegador pode pular layout e pintura depois da primeira medição.
 * O menu lateral fica fora da bolha e não sofre contenção de pintura. */
let measured: ResizeObserver | undefined;
const pending = new Map<HTMLElement, DOMRectReadOnly>();
let frame: number | undefined;

function applySizes() {
  frame = undefined;
  for (const [node, { width, height }] of pending) {
    if (!node.isConnected) continue;
    node.style.containIntrinsicSize = `auto ${width}px auto ${height}px`;
    node.style.contentVisibility = "auto";
  }
  pending.clear();
}

export function deferBubble(node: HTMLElement) {
  if (typeof ResizeObserver === "undefined" || !CSS.supports("content-visibility", "auto")) return;
  measured ??= new ResizeObserver((entries, observer) => {
    for (const { target, contentRect } of entries) {
      if (!(target instanceof HTMLElement) || !target.isConnected || contentRect.width <= 0 || contentRect.height <= 0) continue;
      observer.unobserve(target);
      pending.set(target, contentRect);
    }
    // Escrever estilos durante a medição pode causar outro ciclo de layout.
    if (pending.size) frame ??= requestAnimationFrame(applySizes);
  });
  measured.observe(node);
  return {
    destroy() {
      measured?.unobserve(node);
      pending.delete(node);
      if (frame !== undefined && !pending.size) {
        cancelAnimationFrame(frame);
        frame = undefined;
      }
    },
  };
}
