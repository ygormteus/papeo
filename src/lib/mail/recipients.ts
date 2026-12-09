// Destinatários de uma resposta (spec 09, R19–R21). Puro, sem Svelte
// (testado em `tests/mail-reply.test.mjs`).
import type { MailAddr } from "../api";

type Party = Pick<MailAddr, "email">;

/** "Para" e "Cc" de uma resposta a uma mensagem com estes cabeçalhos.
 * `mine` são os endereços da pessoa (o da conta e os outros que ela
 * informou), já em minúsculas. */
export function replyRecipients<A extends Party>(
  m: { from: A[]; replyTo: A[]; to: A[]; cc: A[] },
  all: boolean,
  mine: string[],
): { to: A[]; cc: A[] } {
  const key = (a: Party) => a.email.trim().toLowerCase();
  const own = new Set(mine.map((e) => e.trim().toLowerCase()).filter(Boolean));
  const isMine = (a: Party) => own.has(key(a));
  /** Sem repetidos (o primeiro vale), sem os de `skip`. */
  const unique = (list: A[], skip: Set<string>) => {
    const seen = new Set(skip);
    return list.filter((a) => {
      const k = key(a);
      if (!k || seen.has(k)) return false;
      seen.add(k);
      return true;
    });
  };
  // Mensagem que a própria pessoa enviou: a resposta vai para quem a
  // recebeu, não de volta para ela.
  const sentByMe = m.from.length > 0 && m.from.every(isMine);
  const direct = sentByMe ? unique(m.to, own) : [];
  const copied = sentByMe ? unique(m.cc, own) : [];
  let to: A[];
  let rest: A[];
  if (direct.length) {
    to = direct;
    rest = m.cc;
  } else if (copied.length) {
    // Enviada só com cópias: quem recebeu foram elas.
    to = copied;
    rest = [];
  } else {
    to = unique(m.replyTo.length ? m.replyTo : m.from, new Set());
    rest = [...m.to, ...m.cc];
  }
  const skip = new Set([...own, ...to.map(key)]);
  return { to, cc: all ? unique(rest, skip) : [] };
}
