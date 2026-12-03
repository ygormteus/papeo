// Anexos da original no editor do encaminhamento (spec 42, R27–R29). Puro,
// sem Svelte (testado em `tests/mail-forward.test.mjs`).
import type { MailAttachment, MailForwardAttachment } from "../api";

/** Limite dos anexos do editor (o mesmo de `MailComposer.svelte` e do
 * backend). */
export const FORWARD_MAX_BYTES = 25 * 1024 * 1024;

/** Na ordem da mensagem, os anexos que cabem no limite pelo tamanho
 * conhecido (`size`) vão ao backend; os outros ficam de fora sem baixar. */
export function forwardPick(listed: MailAttachment[], limit: number): { indices: number[]; tooBig: number[] } {
  const indices: number[] = [];
  const tooBig: number[] = [];
  let total = 0;
  for (const a of listed) {
    const size = Number.isFinite(a.size) && a.size > 0 ? a.size : 0;
    if (total + size > limit) tooBig.push(a.index);
    else {
      total += size;
      indices.push(a.index);
    }
  }
  return { indices, tooBig };
}

/** Anexo que vai no editor (conteúdo em base64), como os escolhidos. */
export interface ForwardFile {
  name: string;
  mime: string;
  data: string;
}

/** Anexo da original que não pôde ir, com a razão. */
export interface ForwardMissing {
  name: string;
  reason: string;
}

/** Junta a lista da mensagem com o que o backend trouxe, na ordem da
 * mensagem: com conteúdo vai para o editor; sem, fica indisponível com a
 * razão (`reason` traduz o erro; `absent` é a razão de um que não voltou). */
export function forwardFiles(
  listed: MailAttachment[],
  got: MailForwardAttachment[],
  reason: (missing: string) => string,
  absent: string,
): { attachments: ForwardFile[]; unavailable: ForwardMissing[] } {
  const byIndex = new Map(got.map((g) => [g.index, g]));
  const attachments: ForwardFile[] = [];
  const unavailable: ForwardMissing[] = [];
  for (const a of listed) {
    const g = byIndex.get(a.index);
    if (g?.data != null) attachments.push({ name: g.name || a.name, mime: a.mime || "application/octet-stream", data: g.data });
    else unavailable.push({ name: a.name, reason: g?.missing ? reason(g.missing) : absent });
  }
  return { attachments, unavailable };
}
