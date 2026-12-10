// Arquivos colados ou arrastados que esperam o envio (spec 29, R18–R20;
// spec 52, R47). Puro, sem Svelte (testado em `tests/pending-files.test.mjs`).

/** Quantos arquivos cabem na espera de uma conversa. */
export const PENDING_MAX = 30;
/** Tamanho máximo de cada um (o mesmo do envio pelo seletor). */
export const PENDING_BYTES_MAX = 100 * 1024 * 1024;

/** Arquivos de um colar ou soltar (vazio quando só veio texto). */
export function filesOf(data: { files?: ArrayLike<File> | null } | null | undefined): File[] {
  return Array.from(data?.files ?? []);
}

/** Arquivos de um colar. Quando o colado traz texto junto com imagens sem
 * nome (células de planilha, texto de um editor: o programa de origem põe
 * uma imagem do trecho ao lado do texto), vale o texto: nada de arquivo. */
export function pastedFiles(
  data: { files?: ArrayLike<File> | null; getData?: (type: string) => string } | null | undefined,
): File[] {
  const files = filesOf(data);
  if (!files.length) return files;
  const text = data?.getData?.("text/plain") ?? "";
  return text.trim() && files.every((f) => unnamed(f) && f.type.startsWith("image/")) ? [] : files;
}

/** Junta `added` aos que já esperam: `kept` é a nova lista (até o teto) e
 * `tooBig` e `overflow` contam os que ficaram de fora. */
export function addPending<F extends { size: number }>(
  current: F[],
  added: F[],
  max = PENDING_MAX,
  bytesMax = PENDING_BYTES_MAX,
): { kept: F[]; tooBig: number; overflow: number } {
  const fits = added.filter((f) => f.size <= bytesMax);
  const room = Math.max(0, max - current.length);
  return {
    kept: [...current, ...fits.slice(0, room)],
    tooBig: added.length - fits.length,
    overflow: Math.max(0, fits.length - room),
  };
}

const two = (n: number) => String(n).padStart(2, "0");

/** Sem nome próprio: o que a área de transferência entrega para um recorte
 * de tela ou imagem copiada (`image.png`). */
export function unnamed(file: { name: string }): boolean {
  return !file.name || /^image\.(png|jpe?g|webp|gif)$/i.test(file.name);
}

/** Nome com que o arquivo sai. A imagem colada chega sem nome próprio
 * (`image.png`): ganha `label` e a hora, para não repetir na conversa nem
 * na pasta de quem recebe. */
export function sendName(file: { name: string; type: string }, label: string, now: Date): string {
  const ext = file.type === "image/png" ? "png" : file.type === "image/jpeg" ? "jpg" : file.type === "image/webp" ? "webp" : file.type === "image/gif" ? "gif" : "";
  if (!unnamed(file)) return file.name;
  if (!ext) return file.name || "arquivo";
  const stamp = `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())} ${two(now.getHours())}.${two(now.getMinutes())}.${two(now.getSeconds())}`;
  return `${label} ${stamp}.${ext}`;
}

type Target = { closest?: (selector: string) => unknown } | null;

/** O colar é para este leitor? Vale quando parte de dentro dele, ou quando
 * não há campo em foco e o último clique foi nele (a pessoa clicou na
 * conversa e colou). Colar dentro de outro campo, com um diálogo aberto,
 * com o leitor fora da tela ou já tratado por alguém não é. */
export function pasteIsHere(o: {
  handled: boolean;
  target: Target;
  field: unknown;
  inside: boolean;
  lastClickInside: boolean;
  dialogOpen: boolean;
  /** O leitor está na tela (não escondido atrás de outra página). */
  visible: boolean;
}): boolean {
  if (o.handled || o.dialogOpen || !o.visible) return false;
  const editable = o.target?.closest?.("input, textarea, select, [contenteditable]");
  if (editable && editable !== o.field) return false;
  return o.inside || (!editable && o.lastClickInside);
}
