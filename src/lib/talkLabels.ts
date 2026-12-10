// Etiquetas em mensagens do leitor do Talk (spec 60): o que a tela decide
// sem o backend. A lista e o diálogo são os do WhatsApp (spec 57); aqui a
// etiqueta do Talk é posta no formato que eles entendem. Sem dependência de
// interface: testado em `tests/talk-labels.test.mjs`.
import type { TalkKept, TalkLabel, TalkMessage, WaLabel } from "./api";

/** Cópia do texto que vai para o backend (ele impõe o mesmo limite). */
export const KEPT_TEXT_MAX = 4000;
const KEPT_FILES_MAX = 10;

/** Chave da etiqueta na tela: conversa e número da mensagem. */
export function labelKey(room: string, msg: number): string {
  return `${room}:${msg}`;
}

/** A mensagem pode receber etiqueta (R10): não a linha do sistema. */
export function canLabel(m: Pick<TalkMessage, "system" | "id">): boolean {
  return !m.system && m.id > 0;
}

/** A cópia da mensagem que a etiqueta guarda (R5). */
export function keptOf(m: Pick<TalkMessage, "id" | "author" | "own" | "time" | "text" | "files">): TalkKept {
  return {
    id: m.id,
    author: m.author,
    own: m.own,
    time: m.time,
    text: [...m.text].slice(0, KEPT_TEXT_MAX).join(""),
    files: m.files.slice(0, KEPT_FILES_MAX).map((f) => f.name),
    deleted: false,
  };
}

/** As etiquetas de uma conversa, pelo número da mensagem. */
export function marksOf(labels: readonly TalkLabel[], room: string | null): Map<number, TalkLabel> {
  const out = new Map<number, TalkLabel>();
  if (room) for (const l of labels) if (l.room === room) out.set(l.msg.id, l);
  return out;
}

/** A etiqueta no formato da lista e do diálogo de etiquetas (spec 57).
 *  `roomName`: o nome da conversa agora, se ela ainda está na lista. */
export function toShared(l: TalkLabel, roomName?: string | null): WaLabel {
  const files = l.msg.files ?? [];
  const text = (l.msg.text ?? "").trim();
  const chatName = roomName?.trim() || l.roomName;
  return {
    key: labelKey(l.room, l.msg.id),
    chat: l.room,
    name: l.name,
    note: l.note || undefined,
    at: l.at,
    msg: {
      id: String(l.msg.id),
      fromMe: l.msg.own,
      senderName: l.msg.author,
      ts: l.msg.time,
      kind: files.length ? "document" : "text",
      // Arquivo sem legenda: o Talk põe o nome do arquivo como texto.
      text: files.includes(text) ? "" : text,
      fileName: files.join(", ") || undefined,
      revoked: l.msg.deleted,
    },
    chatName,
    // Numa conversa a dois, quem enviou é a própria conversa: não repete.
    group: !!l.msg.author && l.msg.author !== chatName,
    locked: false,
    audioMissing: false,
  };
}
