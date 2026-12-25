// Busca global (spec 47): regras puras da paleta em modo "tudo" —
// normalizar, filtrar, juntar e limitar os grupos. Sem Svelte nem `api`
// (roda no Node em `tests/global-search.test.mjs`); só tipos.
import type { MailCache, MailSummary, MailValidity, RecentDoc, TalkRoom } from "./api";

/** Itens por grupo antes de "ver mais" (R3). */
export const GROUP_LIMIT = 5;
/** Texto mais longo enviado a qualquer fonte (R10). */
export const QUERY_MAX = 200;
/** Letras mínimas para pedir ao servidor (R9). */
export const SERVER_MIN = 3;
/** Espera depois da última tecla antes de pedir ao servidor (R9). */
export const SERVER_DELAY_MS = 400;
/** Buscas no servidor ao mesmo tempo (R12). */
export const SERVER_PARALLEL = 2;

/** Ordem dos grupos (R3). */
export const GROUPS = ["mail", "talk", "docs", "tasks", "notes"] as const;
export type Group = (typeof GROUPS)[number];

/** Sem acento e sem diferenciar caixa (R5). */
export const normalize = (s: string): string =>
  s.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();

/** O texto digitado, sem espaços nas pontas e cortado em 200 (R10). */
export const clipQuery = (raw: string): string => raw.trim().slice(0, QUERY_MAX).trim();

/** Algum dos textos contém a busca (já normalizada). */
export const matches = (q: string, ...texts: (string | null | undefined)[]): boolean =>
  !!q && texts.some((x) => !!x && normalize(x).includes(q));

/** Mensagem achada, da lista guardada ou do servidor. */
export interface MailHit {
  serviceId: string;
  folder: string;
  validity: MailValidity;
  message: MailSummary;
  /** `cache`: lista guardada (sem rede, R8); `server`: busca IMAP (R9). */
  source: "cache" | "server";
}

/** Chave que identifica a mesma mensagem nas duas fontes. */
export const mailKey = (h: Pick<MailHit, "serviceId" | "folder" | "message">): string =>
  `${h.serviceId}\u0000${h.folder}\u0000${h.message.uid}`;

/** Mensagens da lista guardada de uma conta que batem com a busca (R8):
 *  remetente, destinatário, assunto ou prévia. */
export function mailFromCache(serviceId: string, cache: MailCache, rawQuery: string): MailHit[] {
  const q = normalize(clipQuery(rawQuery));
  if (!q) return [];
  return cache.lists.flatMap((list) =>
    list.messages
      .filter((m) =>
        matches(q, m.subject, m.preview, m.from.name, m.from.email, ...[...m.to, ...(m.cc ?? [])].flatMap((a) => [a.name, a.email])),
      )
      .map((message) => ({ serviceId, folder: list.path, validity: list.validity ?? null, message, source: "cache" as const })),
  );
}

/** Índice efêmero para uma única versão do cache. Os campos ficam
 * separados para uma consulta não começar no assunto e acabar na prévia.
 * A função retém as referências originais, sem copiar corpos nem anexos. */
export function prepareMail(serviceId: string, cache: MailCache) {
  const rows = cache.lists.flatMap(({ path, validity, messages }) =>
    messages.map((message) => ({
      hit: { serviceId, folder: path, validity: validity ?? null, message, source: "cache" as const },
      fields: [message.subject, message.preview, message.from.name, message.from.email,
        ...[...message.to, ...(message.cc ?? [])].flatMap((a) => [a.name, a.email])].filter(Boolean).map(normalize),
    })),
  );
  return (raw: string): MailHit[] => {
    const q = normalize(clipQuery(raw));
    if (!q) return [];
    const hits: MailHit[] = [];
    for (const row of rows) if (row.fields.some((field) => field.includes(q))) hits.push(row.hit);
    return hits;
  };
}

/** Junta local e servidor sem repetir (o do servidor vale: geração mais
 *  nova), o mais novo primeiro (R9). */
export function mergeMail(local: MailHit[], server: MailHit[]): MailHit[] {
  const byKey = new Map<string, MailHit>();
  for (const h of local) byKey.set(mailKey(h), h);
  for (const h of server) byKey.set(mailKey(h), h);
  return [...byKey.values()].sort((a, b) => b.message.date - a.message.date || b.message.uid - a.message.uid);
}

/** Salas do Talk cujo nome ou última mensagem batem (R14). */
export function talkMatches(rooms: TalkRoom[], rawQuery: string): TalkRoom[] {
  const q = normalize(clipQuery(rawQuery));
  if (!q) return [];
  return rooms
    .filter((r) => matches(q, r.name, r.last?.text))
    .sort((a, b) => b.activity - a.activity);
}

/** Documentos recentes pelo nome ou pela pasta (R5, R6). */
export function docMatches(docs: RecentDoc[], rawQuery: string): RecentDoc[] {
  const q = normalize(clipQuery(rawQuery));
  if (!q) return [];
  return docs.filter((d) => matches(q, d.name, d.dir));
}

/** Os primeiros `GROUP_LIMIT` (ou todos, com o grupo aberto) e quantos
 *  ficaram de fora (R3). */
export function limitGroup<T>(items: T[], expanded: boolean): { shown: T[]; more: number } {
  if (expanded || items.length <= GROUP_LIMIT) return { shown: items, more: 0 };
  return { shown: items.slice(0, GROUP_LIMIT), more: items.length - GROUP_LIMIT };
}

/** Busca no servidor faz sentido para este texto (R9). */
export const wantsServer = (rawQuery: string): boolean => clipQuery(rawQuery).length >= SERVER_MIN;

/**
 * Fila com no máximo `limit` tarefas correndo (R12). `cancel()` descarta as
 * que não começaram; as que já começaram terminam, e quem pediu ignora a
 * resposta pela geração (R10).
 */
export function taskQueue(limit = SERVER_PARALLEL) {
  let running = 0;
  let waiting: (() => Promise<unknown>)[] = [];
  const next = () => {
    while (running < limit && waiting.length) {
      const task = waiting.shift()!;
      running++;
      void task()
        .catch(() => {})
        .finally(() => {
          running--;
          next();
        });
    }
  };
  return {
    push(task: () => Promise<unknown>) {
      waiting.push(task);
      next();
    },
    cancel() {
      waiting = [];
    },
    get running() {
      return running;
    },
    get waiting() {
      return waiting.length;
    },
  };
}
