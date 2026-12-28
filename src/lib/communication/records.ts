import type { ServiceView } from "../api";

export interface AccountScope {
  id: string;
  session: string;
  url: string;
  mail: [string, string, number] | null;
  talk: [string, string, string] | null;
  whatsapp: boolean;
}

export function scopeOf(s: ServiceView): AccountScope {
  return {
    id: s.id,
    session: s.session,
    url: s.url,
    mail: s.mail ? [s.mail.user, s.mail.host, s.mail.port] : null,
    talk: s.talk ? [s.talk.server, s.talk.user, s.talk.uid] : null,
    whatsapp: !!s.whatsappReader,
  };
}

export function matchesScope(s: ServiceView, owner: AccountScope) {
  return s.inMode && sameIdentity(s, owner);
}

/** Só para preservar a instância do editor enquanto a conta está oculta.
 * Abrir, salvar e enviar continuam exigindo o modo ativo. */
export function sameIdentity(s: ServiceView, owner: AccountScope) {
  const here = scopeOf(s);
  return (
    here.id === owner.id &&
    here.session === owner.session &&
    here.url === owner.url &&
    here.whatsapp === owner.whatsapp &&
    JSON.stringify(here.mail) === JSON.stringify(owner.mail) &&
    JSON.stringify(here.talk) === JSON.stringify(owner.talk)
  );
}

// Apenas editores desta janela. Outras janelas têm registro próprio no backend.
const editing = new Map<string, string>();
export function protectEditor(id: string, identity: string | null) {
  if (identity) editing.set(id, identity);
  else editing.delete(id);
}
export function editingAccount(id: string, service?: ServiceView) {
  return editing.has(id) && (!service || editing.get(id) === fingerprint(service));
}

export function fingerprint(s: ServiceView) {
  return JSON.stringify(scopeOf(s));
}

export type Origin =
  | { kind: "site" }
  | {
      kind: "mail";
      folder: string;
      uid: number;
      validity: number;
      messageId: string | null;
      peer: string | null;
    }
  | { kind: "whatsapp"; chat: string; message: string | null }
  | { kind: "talk"; room: string; message: number | null };

export type Phase = "reply" | "waiting" | "snoozed" | "done";
export interface Follow {
  kind: "follow";
  origin: Origin;
  title: string;
  person: string;
  labels: string[];
  state: Phase;
  due: number | null;
  created: number;
}
export type TagRule = { kind: "rule"; field: "sender" | "domain" | "subject"; pattern: string; label: string };
export type Entry =
  | Follow
  | TagRule
  | { kind: "bookmark"; title: string; url: string }
  | { kind: "template"; title: string; subject: string; body: string }
  | { kind: "contact"; group: string; name: string; address: string; labels: string[] }
  | { kind: "search"; title: string; filters: string }
  | { kind: "folder"; path: string; title: string }
  | { kind: "inbox"; included: boolean }
  | { kind: "workspace"; title: string; panes: AccountScope[]; vertical: boolean };

export interface Item<D extends Entry = Entry> {
  key: string;
  revision: number;
  data: D;
}
export type Of<K extends Entry["kind"]> = Item<Extract<Entry, { kind: K }>>;
export const items = <K extends Entry["kind"]>(rows: Item[], kind: K) =>
  rows.filter((row): row is Of<K> => row.data.kind === kind);

export function createItem<D extends Entry>(data: D, key = crypto.randomUUID() as string): Item<D> {
  return { key, revision: 0, data };
}

export const cleanLabel = (value: string) => value.replace(/\p{Cc}/gu, " ").trim();

export function labelList(text: string): string[] {
  return [...new Set(text.split(",").map(cleanLabel).filter(Boolean))];
}

export function phaseAt(f: Follow, now: number): Phase {
  if ((f.state === "snoozed" || f.state === "waiting") && f.due != null && f.due <= now) return "reply";
  return f.state;
}

export function equalOrigin(a: Origin, b: Origin) {
  if (a.kind === "mail" && b.kind === "mail")
    return a.folder === b.folder && a.uid === b.uid && a.validity === b.validity;
  if (a.kind === "talk" && b.kind === "talk") return a.room === b.room && a.message === b.message;
  if (a.kind === "whatsapp" && b.kind === "whatsapp") return a.chat === b.chat && a.message === b.message;
  return false; // Um site pode ter várias pendências manuais.
}
