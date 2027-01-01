// Resposta que iria para outro domínio (spec 70, R3). Puro, sem Svelte
// (testado em `tests/mail-reply.test.mjs`).
import type { MailAddr } from "../api";

/** Domínio registrável, por aproximação: dois rótulos, ou três quando o do
 * meio é curto (`empresa.com.br`). */
export function base(email: string): string {
  const labels = email.slice(email.lastIndexOf("@") + 1).trim().toLowerCase().replace(/\.$/, "").split(".");
  const tld = labels[labels.length - 1] ?? "";
  const second = labels[labels.length - 2] ?? "";
  return labels.slice(tld.length === 2 && second.length <= 3 ? -3 : -2).join(".");
}

/** Endereço da resposta que está fora do domínio de quem escreveu, se
 * houver. Listas respondem para outro lugar de propósito: ficam de fora. */
export function replyElsewhere(
  m: { from: MailAddr[]; unsubscribe?: string | null },
  to: MailAddr[],
): MailAddr | null {
  const from = m.from[0]?.email;
  if (!from || m.unsubscribe) return null;
  // Um dentro do outro (`mail.abc.io` e `abc.io`) é a mesma casa.
  const same = (a: string, b: string) => a === b || a.endsWith(`.${b}`) || b.endsWith(`.${a}`);
  const known = m.from.map((a) => base(a.email));
  return to.find((a) => a.email && !known.some((k) => same(k, base(a.email)))) ?? null;
}
