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

/** Endereço da pessoa por onde responder (spec 67, R2): o que recebeu a
 * mensagem (ou a enviou, se for dela). `null` é o principal, que vale
 * também na dúvida: mais de um endereço dela, ou nenhum. */
export function replyFrom(
  m: { from: Party[]; to: Party[]; cc: Party[] },
  main: string,
  aliases: string[],
): string | null {
  const own = new Map([main, ...aliases].map((e) => [e.trim().toLowerCase(), e.trim()] as const));
  for (const list of [m.from, m.to, m.cc]) {
    const mine = [...new Set(list.map((a) => a.email.trim().toLowerCase()).filter((e) => e && own.has(e)))];
    if (!mine.length) continue;
    return mine.length === 1 && mine[0] !== main.trim().toLowerCase() ? own.get(mine[0])! : null;
  }
  return null;
}

/** Enter num campo de endereços: fecha com vírgula o endereço digitado por
 * último. Um nome solto, sem "@", fica como está (a lista de sugestões ainda
 * pode completá-lo). */
export function concludeAddress(text: string): string {
  const last = text.slice(Math.max(text.lastIndexOf(","), text.lastIndexOf(";")) + 1);
  return last.includes("@") ? `${text.trimEnd()}, ` : text;
}
