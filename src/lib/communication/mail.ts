// Uma entrada é uma referência a uma lista do leitor, nunca um UID solto.
import type { MailCache, MailFolder, MailSummary, ServiceView } from "../api";
import type { Follow, Origin, TagRule } from "./records";

export interface MailHit {
  key: string;
  account: ServiceView;
  folder: MailFolder;
  validity: number | null;
  message: MailSummary;
  terms: string;
  tags: string[];
}

export const fold = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase().trim();
const email = (s: string) => s.trim().toLowerCase();

export function matchesRule(m: MailSummary, rule: TagRule) {
  const pattern = rule.pattern.trim();
  if (!pattern) return false;
  switch (rule.field) {
    case "sender":
      return email(m.from.email) === email(pattern);
    case "domain":
      return email(m.from.email).split("@")[1] === email(pattern).replace(/^@/, "");
    case "subject":
      return fold(m.subject).includes(fold(pattern)) && !!fold(pattern);
  }
}

export function mailHits(s: ServiceView, cache: MailCache, rules: TagRule[]): MailHit[] {
  const folders = new Map(cache.folders.map((f) => [f.path, f]));
  const out: MailHit[] = [];
  for (const l of cache.lists) {
    const folder = folders.get(l.path) ?? {
      path: l.path,
      name: l.path,
      depth: 0,
      role: l.path.toUpperCase() === "INBOX" ? ("inbox" as const) : null,
    };
    for (const m of l.messages) {
      const tags = [...new Set(rules.filter((r) => matchesRule(m, r)).map((r) => r.label))];
      const terms = fold(
        [
          m.from.name,
          m.from.email,
          m.subject,
          m.preview,
          ...[...m.to, ...(m.cc ?? [])].flatMap((a) => [a.name, a.email]),
          ...tags,
        ].join(" "),
      );
      out.push({
        key: JSON.stringify([s.id, s.session, l.path, l.validity, m.uid]),
        account: s,
        folder,
        validity: l.validity ?? null,
        message: m,
        terms,
        tags,
      });
    }
  }
  return out;
}

export function mailOrigin(hit: MailHit): Extract<Origin, { kind: "mail" }> | null {
  if (!hit.validity) return null;
  const m = hit.message;
  const peer = hit.folder.role === "sent" ? m.to[0]?.email : m.from.email;
  return {
    kind: "mail",
    folder: hit.folder.path,
    uid: m.uid,
    validity: hit.validity,
    peer: peer?.trim() || null,
    messageId: m.messageId?.trim() || null,
  };
}

export interface Filters {
  query: string;
  person: string;
  from: string;
  until: string;
  minKb: string;
  maxKb: string;
  tag: string;
  folder: string;
  status: "all" | "unread" | "flagged" | "answered" | "unanswered";
  files: boolean;
}

export const defaults = (): Filters => ({
  query: "",
  person: "",
  from: "",
  until: "",
  minKb: "",
  maxKb: "",
  tag: "",
  folder: "inbox",
  status: "all",
  files: false,
});

export function restoreFilters(raw: string): Filters | null {
  try {
    const f = JSON.parse(raw);
    const safe = defaults();
    if (
      !f ||
      !Object.keys(safe).every((k) => typeof f[k] === typeof safe[k as keyof Filters]) ||
      !["all", "unread", "flagged", "answered", "unanswered"].includes(f.status)
    )
      return null;
    return Object.fromEntries(Object.keys(safe).map((k) => [k, f[k]])) as unknown as Filters;
  } catch {
    return null;
  }
}

export function selectMail(list: MailHit[], f: Filters): MailHit[] {
  const person = fold(f.person);
  const terms = fold(f.query).split(/\s+/).filter(Boolean);
  // Limites do dia no fuso da pessoa. Avançar o dia civil preserva o horário de verão.
  const start = f.from ? new Date(f.from + "T00:00").getTime() : -Infinity;
  const endDay = new Date(f.until + "T00:00");
  const end = f.until ? endDay.setDate(endDay.getDate() + 1) : Infinity;
  const min = Number(f.minKb || 0) * 1024,
    max = f.maxKb ? Number(f.maxKb) * 1024 : Infinity;
  return list
    .filter((h) => {
      const m = h.message;
      if (
        f.folder &&
        (f.folder.startsWith("/") ? h.folder.path !== f.folder.slice(1) : h.folder.role !== f.folder)
      )
        return false;
      if (
        (f.status === "unread" && m.seen) ||
        (f.status === "flagged" && !m.flagged) ||
        (f.status === "answered" && !m.answered) ||
        (f.status === "unanswered" && m.answered)
      )
        return false;
      if (
        m.date * 1000 < start ||
        m.date * 1000 >= end ||
        m.size < min ||
        m.size > max ||
        (f.files && !m.hasAttachments) ||
        (f.tag && !h.tags.includes(f.tag))
      )
        return false;
      if (!terms.every((term) => h.terms.includes(term))) return false;
      return (
        !person ||
        [m.from, ...m.to, ...(m.cc ?? [])].some((a) =>
          person.startsWith("@")
            ? email(a.email).endsWith(person)
            : fold(a.name + " " + a.email).includes(person),
        )
      );
    })
    .sort((a, b) => b.message.date - a.message.date || b.message.uid - a.message.uid);
}

// Pelas pastas da mesma conta. Só admitimos vínculos explícitos. Uma referência
// malformada não pode fazer duas caixas compartilharem uma conversa.
function sameMailbox(a: ServiceView, b: ServiceView) {
  return (
    a.inMode &&
    b.inMode &&
    a.id === b.id &&
    a.session === b.session &&
    a.url === b.url &&
    !!a.mail &&
    !!b.mail &&
    a.mail.user === b.mail.user &&
    a.mail.host === b.mail.host &&
    a.mail.port === b.mail.port
  );
}

export function conversation(hit: MailHit, list: MailHit[]) {
  const candidates = list.filter(
    (h) =>
      sameMailbox(h.account, hit.account) &&
      (h.key === hit.key || ["inbox", "sent", "archive", "all"].includes(h.folder.role ?? "")),
  );
  const group = new Map<string, MailHit[]>();
  const ids = (m: MailSummary) =>
    [...(m.thread ? ["gm/" + m.thread] : []), m.messageId, m.inReplyTo, ...(m.references ?? [])].filter(
      (v): v is string => !!v,
    );
  for (const h of candidates)
    for (const id of ids(h.message)) {
      if (!group.has(id)) group.set(id, []);
      group.get(id)!.push(h);
    }
  const found = new Set<string>([hit.key]),
    todo = [hit],
    unique = new Map<string, MailHit>();
  for (const h of todo) {
    const key = h.message.messageId || h.key;
    if (!unique.has(key)) unique.set(key, h);
    for (const id of ids(h.message)) {
      for (const other of group.get(id) ?? [])
        if (!found.has(other.key)) {
          found.add(other.key);
          todo.push(other);
        }
      group.delete(id);
    }
  }
  return [...unique.values()].sort((a, b) => a.message.date - b.message.date);
}

// É uma sugestão revisável. A ausência de referência nunca encerra uma espera.
// O servidor pode ter uma resposta fora das páginas já baixadas.
export function replyTo(s: ServiceView, f: Follow, list: MailHit[]) {
  const o = f.origin;
  if (f.state !== "waiting" || o.kind !== "mail" || !o.messageId || !s.mail) return;
  const mine = new Set([s.mail.user, ...(s.mail.aliases ?? [])].map(email));
  const source = list.find(
    (r) =>
      sameMailbox(r.account, s) &&
      r.folder.path === o.folder &&
      r.validity === o.validity &&
      r.message.uid === o.uid &&
      r.message.messageId === o.messageId,
  );
  if (!source || source.folder.role !== "sent") return;
  const people = new Set(source.message.to.map((a) => email(a.email)));
  return list.find((h) => {
    const m = h.message;
    const from = email(m.from.email);
    return (
      sameMailbox(h.account, s) &&
      !!h.validity &&
      (h.folder.role === "inbox" || h.folder.role === "archive") &&
      m.automated === false &&
      !!from &&
      !mine.has(from) &&
      people.has(from) &&
      !/^(postmaster|mailer-daemon|no-?reply)@/i.test(from) &&
      !/^(automatic reply|out of (?:the )?office|resposta autom[aá]tica|ausente|delivery status notification|confirmação de leitura|read receipt)\b/i.test(
        m.subject.trim(),
      ) &&
      m.date >= source.message.date &&
      m.messageId !== o.messageId &&
      (m.inReplyTo === o.messageId || m.references?.includes(o.messageId!))
    );
  });
}

export function forgotAttachment(subject: string, text: string, count: number) {
  if (count > 0) return false;
  const own = text
    .split(
      /\n(?:-- ?\n|Em .+ escreveu:|On .+ wrote:|-{2,} ?(?:Mensagem (?:original|encaminhada)|Original message|Forwarded message))/i,
    )[0]
    .split("\n")
    .filter((s) => !/^\s*>/.test(s))
    .join(" ");
  return /\b(anex[oa]s?|anexei|anexamos|anexad[oa]s?|attached|attachments?|enclosed)\b/i.test(
    fold((/^\s*(?:re|res|fw|fwd|enc)\s*:/i.test(subject) ? "" : subject) + " " + own),
  );
}
