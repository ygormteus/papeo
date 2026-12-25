// Conversas na lista do leitor (spec 40, R9–R18): agrupa só as mensagens já
// carregadas da pasta aberta. Puro, sem Svelte (testado em
// `tests/mail-threads.test.mjs`).
import type { MailSummary, MailValidity } from "../api";

/** Janela da regra por assunto (R10 c). */
const SUBJECT_WINDOW = 30 * 86400;

export interface MailThread {
  /** Chave estável da conversa: geração da lista + UID mais antigo. */
  key: string;
  /** Mais nova primeiro. */
  messages: MailSummary[];
  uids: number[];
  /** A mais nova (remetente e assunto da linha). */
  latest: MailSummary;
  unread: boolean;
  attachments: boolean;
  flagged: boolean;
}

/** Prefixos de resposta e encaminhamento, em vários idiomas. */
const PREFIX = /^(re|res|fw|fwd|enc|aw|wg|sv|vs|tr|rv|antw|ref)\s*(?:\[\d+\])?\s*[:：]\s*/i;
const FORWARD = /^(fw|fwd|enc|wg|tr|rv)$/i;

function parseSubject(subject: string) {
  let s = subject.trim();
  let forwarded = false;
  let prefix;
  while ((prefix = PREFIX.exec(s))) {
    if (FORWARD.test(prefix[1])) forwarded = true;
    s = s.slice(prefix[0].length);
  }
  return { text: s.replace(/\s+/g, " ").toLowerCase(), forwarded };
}

/** Usa a mesma sequência de prefixos para normalizar e detectar encaminhamento. */
export function normalizeSubject(subject: string): string {
  return parseSubject(subject).text;
}

/** A mensagem veio com os campos de conversa (lista nova do servidor com a
 * opção ligada); sem eles, fica sozinha (R17). */
const groupable = (m: MailSummary) => typeof m.messageId === "string" && m.messageId !== "";
const headerless = (m: MailSummary) => !m.inReplyTo && !(m.references?.length);

/**
 * Agrupa `messages` (na ordem da tela, mais nova primeiro) em conversas, na
 * ordem da mais nova de cada uma: carregar mais levas só acrescenta, sem
 * mudar a posição das que já estão (R11). `validity` entra na chave: outra
 * geração nunca reaproveita conversa expandida nem selecionada (R18).
 */
export function group(messages: MailSummary[], validity: MailValidity = null, ownAddresses: string[] = []): MailThread[] {
  const n = messages.length;
  const parent = Array.from({ length: n }, (_, i) => i);
  const find = (i: number): number => {
    while (parent[i] !== i) {
      parent[i] = parent[parent[i]];
      i = parent[i];
    }
    return i;
  };
  const union = (a: number, b: number) => {
    const ra = find(a);
    const rb = find(b);
    if (ra !== rb) parent[Math.max(ra, rb)] = Math.min(ra, rb);
  };

  // (a) Gmail: o mesmo X-GM-THRID.
  const byThread = new Map<string, number>();
  // (b) Message-ID citado no In-Reply-To ou no References de outra.
  const byId = new Map<string, number>();
  messages.forEach((m, i) => {
    if (!groupable(m)) return;
    if (m.thread) {
      const j = byThread.get(m.thread);
      if (j === undefined) byThread.set(m.thread, i);
      else union(i, j);
    }
    if (!byId.has(m.messageId!)) byId.set(m.messageId!, i);
  });
  messages.forEach((m, i) => {
    if (!groupable(m)) return;
    for (const ref of [m.inReplyTo ?? "", ...(m.references ?? [])]) {
      const j = ref ? byId.get(ref) : undefined;
      if (j !== undefined && j !== i) union(i, j);
    }
  });
  // (c) Sem cabeçalhos de resposta nem conversa do Gmail: mesmo assunto
  // (sem prefixos, nunca vazio) e até 30 dias depois da primeira mensagem
  // da conversa (não da anterior: um assunto repetido todo mês não vira
  // uma conversa só, sem fim).
  const own = new Set(ownAddresses.map((s) => s.trim().toLowerCase()).filter(Boolean));
  const bySubject = new Map<string, number[]>();
  messages.forEach((m, i) => {
    if (!groupable(m) || m.thread || !headerless(m)) return;
    const { text: subject, forwarded } = parseSubject(m.subject);
    // Uma lista antiga sem Cc, ou possivelmente cortada no teto de
    // endereços do leitor, não comprova o conjunto de participantes.
    if (!subject || forwarded || m.incompleteParticipants || !m.cc || m.cc.length >= 100 || m.to.length >= 100) return;
    const emails = [m.from, ...m.to, ...m.cc].map((a) => a.email.trim().toLowerCase());
    if (emails.some((email) => !/^[^\s@]+@[^\s@]+$/.test(email))) return;
    const participants = [...new Set(emails.filter((email) => !own.has(email)))].sort();
    if (!participants.length) return;
    const s = JSON.stringify([subject, participants]);
    const list = bySubject.get(s);
    if (list) list.push(i);
    else bySubject.set(s, [i]);
  });
  for (const list of bySubject.values()) {
    const sorted = [...list].sort((a, b) => messages[a].date - messages[b].date);
    let first = sorted[0];
    for (let k = 1; k < sorted.length; k++) {
      if (messages[sorted[k]].date - messages[first].date <= SUBJECT_WINDOW) union(sorted[k], first);
      else first = sorted[k];
    }
  }

  const members = new Map<number, number[]>();
  for (let i = 0; i < n; i++) {
    const r = find(i);
    const list = members.get(r);
    if (list) list.push(i);
    else members.set(r, [i]);
  }
  // A raiz é o menor índice (a mais nova na tela): a ordem das conversas é
  // a da primeira aparição.
  return [...members.entries()]
    .sort((a, b) => a[0] - b[0])
    .map(([, idx]) => {
      const list = idx.map((i) => messages[i]).sort((a, b) => b.date - a.date || b.uid - a.uid);
      const oldest = Math.min(...list.map((m) => m.uid));
      return {
        key: `${validity ?? ""}:${oldest}`,
        messages: list,
        uids: list.map((m) => m.uid),
        latest: messages[idx[0]],
        unread: list.some((m) => !m.seen),
        attachments: list.some((m) => m.hasAttachments),
        flagged: list.some((m) => m.flagged),
      };
    });
}
