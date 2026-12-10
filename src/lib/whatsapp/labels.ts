// Etiquetas em mensagens do leitor do WhatsApp (spec 57): o que a tela
// decide sem o backend (nomes sugeridos, filtro da lista, o que pode ser
// etiquetado). Sem dependência de interface: testado em
// `tests/wa-labels.test.mjs`.
import type { WaLabel, WaMsg } from "../api";

export const LABEL_NAME_MAX = 40;
export const LABEL_NOTE_MAX = 500;

/** Nome numa linha só, sem espaços repetidos, até o limite. */
export function cleanName(text: string): string {
  return [...text.replace(/\s+/g, " ").trim()].slice(0, LABEL_NAME_MAX).join("").trim();
}

const fold = (text: string) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/** A mesma etiqueta, sem contar caixa nem acento ("ISS" e "iss"). */
export function sameName(a: string, b: string): boolean {
  return fold(cleanName(a)) === fold(cleanName(b));
}

/** Nomes já usados na conta, do usado por último para trás, sem repetir
 *  (vale a grafia mais recente). */
export function labelNames(labels: readonly WaLabel[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const l of [...labels].sort((a, b) => b.at - a.at)) {
    const key = fold(l.name);
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(l.name);
  }
  return out;
}

/** Quantas mensagens cada nome tem, na ordem de `labelNames`. */
export function labelCounts(labels: readonly WaLabel[]): { name: string; count: number }[] {
  return labelNames(labels).map((name) => ({ name, count: labels.filter((l) => sameName(l.name, name)).length }));
}

/** As etiquetas de uma conversa, pelo id da mensagem. */
export function labelsOf(labels: readonly WaLabel[], chat: string | null): Map<string, WaLabel> {
  const out = new Map<string, WaLabel>();
  if (chat) for (const l of labels) if (l.chat === chat) out.set(l.msg.id, l);
  return out;
}

/** A lista (R3): por nome de etiqueta, por conversa e pelo que foi digitado
 *  (nome, anotação, texto da cópia, transcrição do áudio, conversa); das
 *  postas por último para as primeiras. */
export function filterLabels(
  labels: readonly WaLabel[],
  by: { name?: string | null; chat?: string | null; query?: string },
): WaLabel[] {
  const q = fold((by.query ?? "").trim());
  return labels
    .filter((l) => !by.name || sameName(l.name, by.name))
    .filter((l) => !by.chat || l.chat === by.chat)
    .filter((l) => !q || [l.name, l.note ?? "", l.msg.text ?? "", l.msg.transcript ?? "", l.chatName, l.msg.fileName ?? ""].some((x) => fold(x).includes(q)))
    .sort((a, b) => b.at - a.at);
}

/** A mensagem pode receber etiqueta (R10): não em visualização única,
 *  linha de chamada, apagada ou ainda enviando. */
export function canLabel(m: Pick<WaMsg, "viewOnce" | "revoked" | "call" | "pending">): boolean {
  return !m.viewOnce && !m.revoked && !m.call && !m.pending;
}

/** Voz ou áudio (a etiqueta guarda a cópia do arquivo, R5). */
export function isAudio(m: Pick<WaMsg, "kind">): boolean {
  return m.kind === "voice" || m.kind === "audio";
}

/** O áudio pode ser transcrito aqui (spec 58, R4): voz ou áudio em Opus,
 *  não apagado. O tipo do arquivo que falta (mensagem antiga) é decidido
 *  pelo backend, que lê o arquivo. */
export function canTranscribe(m: Pick<WaMsg, "kind" | "revoked" | "mime" | "pending">): boolean {
  if (!isAudio(m) || m.revoked || m.pending) return false;
  const mime = (m.mime ?? "").toLowerCase();
  return !mime || mime.includes("ogg") || mime.includes("opus");
}
