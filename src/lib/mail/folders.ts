// Ícones e nomes das pastas; extraído de `MailReader.svelte`.
import { Archive, FileText, Inbox, Mail, Send, ShieldAlert, Star, Trash2 } from "@lucide/svelte";
import { t, tk } from "../i18n.svelte";
import type { MailFolder, MailRole } from "../api";

export const ROLE_ICON: Record<MailRole, typeof Inbox> = {
  inbox: Inbox,
  drafts: FileText,
  sent: Send,
  archive: Archive,
  all: Mail,
  flagged: Star,
  junk: ShieldAlert,
  trash: Trash2,
};

/** Pastas especiais com o nome no idioma do Papeo, não o do servidor
 * ("Sent Mail", "Drafts"…). */
const ROLE_NAME: Record<MailRole, string> = {
  inbox: tk("Caixa de Entrada"),
  drafts: tk("Rascunhos"),
  sent: tk("Enviados"),
  archive: tk("Arquivo"),
  all: tk("Todos os e-mails"),
  flagged: tk("Com estrela"),
  junk: tk("Spam"),
  trash: tk("Lixeira"),
};
/** Outras pastas comuns que o servidor não marca. */
const KNOWN_NAME: Record<string, string> = {
  important: tk("Importante"),
  outbox: tk("Caixa de Saída"),
  notes: tk("Notas"),
  scheduled: tk("Agendados"),
  snoozed: tk("Adiados"),
  chats: tk("Conversas"),
  "conversation history": tk("Histórico de conversas"),
};
/** Número de não lidas mostrado ao lado da pasta (spec 40, R1): maior que
 * zero e fora da Lixeira, dos Rascunhos e de "Todos os e-mails". A Caixa de
 * Entrada, antes da primeira rodada, usa o contador da conta. */
export function unseenOf(f: MailFolder, accountUnread = 0): number {
  if (f.role === "trash" || f.role === "drafts" || f.role === "all") return 0;
  const n = f.unseen ?? (f.role === "inbox" ? accountUnread : 0);
  return n > 0 ? n : 0;
}

export function folderName(f: MailFolder): string {
  if (f.role) return t(ROLE_NAME[f.role]);
  const known = KNOWN_NAME[f.name.trim().toLowerCase()];
  return known ? t(known) : f.name;
}
