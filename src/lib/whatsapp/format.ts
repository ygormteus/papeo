// Textos do WhatsApp no leitor (spec 52): nome da conversa, resumo de cada
// tipo de mensagem (o mesmo dos avisos, `whatsapp::summary` no Rust).
import { t } from "../i18n.svelte";
import type { WaCallLine, WaChat, WaKind, WaPreview } from "../api";

/** Número de um endereço de contato (`5511…@s.whatsapp.net` → `+5511…`). */
export function phoneOf(jid: string | undefined | null) {
  const m = /^(\d{6,15})@s\.whatsapp\.net$/.exec(jid ?? "");
  return m ? `+${m[1]}` : "";
}

export function chatTitle(c: Pick<WaChat, "name" | "phone" | "group">) {
  return c.name?.trim() || c.phone || (c.group ? t("Grupo sem nome") : t("Contato sem nome"));
}

/** Rótulo do tipo, com emoji (vazio para texto). */
export function kindLabel(kind: WaKind, fileName?: string | null) {
  switch (kind) {
    case "text":
      return "";
    case "image":
      return t("📷 Foto");
    case "video":
      return t("🎥 Vídeo");
    case "audio":
      return t("🎵 Áudio");
    case "voice":
      return t("🎤 Mensagem de voz");
    case "document":
      return fileName ? `📄 ${fileName}` : t("📄 Documento");
    case "sticker":
      return t("Figurinha");
    case "location":
      return t("📍 Localização");
    case "contact":
      return t("👤 Contato");
    case "poll":
      return t("📊 Enquete");
    default:
      return t("Mensagem não suportada");
  }
}

/** Uma linha para a lista de conversas e as citações. */
export function summary(kind: WaKind, text: string | undefined, fileName?: string | null) {
  const body = (text ?? "").trim();
  if (kind === "text") return body;
  const label = kindLabel(kind, fileName);
  return kind === "document" || !body ? label : `${label}: ${body}`;
}

/** Linha de chamada na conversa (spec 53, R6). */
export function callLabel(line: WaCallLine, fromMe: boolean) {
  const video = !!line.video;
  switch (line.outcome) {
    case "missed":
      return video ? t("Chamada de vídeo perdida") : t("Chamada de voz perdida");
    case "answeredElsewhere":
      return video ? t("Chamada de vídeo atendida em outro aparelho") : t("Chamada de voz atendida em outro aparelho");
    case "rejectedElsewhere":
      return video ? t("Chamada de vídeo recusada em outro aparelho") : t("Chamada de voz recusada em outro aparelho");
    case "rejected":
      return video ? t("Chamada de vídeo recusada") : t("Chamada de voz recusada");
    case "unanswered":
      return t("Chamada de voz sem resposta");
    default: {
      const label = fromMe ? t("Chamada de voz feita") : t("Chamada de voz recebida");
      return line.secs ? `${label} · ${duration(line.secs)}` : label;
    }
  }
}

/** Última mensagem na lista: "Você: …" ou, em grupo, "Fulano: …". */
export function preview(last: WaPreview | null | undefined, group: boolean) {
  if (!last) return "";
  if (last.call) return `📞 ${callLabel(last.call, last.fromMe)}`;
  const text = last.revoked ? t("Mensagem apagada") : summary(last.kind, last.text, last.fileName);
  if (last.fromMe) return t("Você: {texto}", { texto: text });
  if (group && last.senderName) return `${last.senderName}: ${text}`;
  return text;
}

/** Prazo das mensagens temporárias (R50): "24 horas", "7 dias", "90 dias". */
export function ephemeralLabel(secs: number) {
  if (secs >= 86400 && secs % 86400 === 0) {
    const days = secs / 86400;
    return days === 1 ? t("24 horas") : t("{n} dias", { n: days });
  }
  return t("{n} h", { n: Math.max(1, Math.round(secs / 3600)) });
}

/** Trechos do texto com o nome no lugar do "@número" citado (R43). */
export function withMentions(
  text: string,
  mentions: { jid: string; name?: string | null }[] | undefined,
): { text: string; mention?: boolean }[] {
  if (!mentions?.length) return [{ text }];
  const byUser = new Map(mentions.map((m) => [m.jid.split("@")[0], m]));
  const out: { text: string; mention?: boolean }[] = [];
  let last = 0;
  for (const match of text.matchAll(/@(\d{5,20})/g)) {
    const m = byUser.get(match[1]);
    if (!m || match.index === undefined) continue;
    if (match.index > last) out.push({ text: text.slice(last, match.index) });
    out.push({ text: `@${m.name?.trim() || phoneOf(m.jid) || match[1]}`, mention: true });
    last = match.index + match[0].length;
  }
  if (last < text.length) out.push({ text: text.slice(last) });
  return out;
}

/** Duração de áudio e vídeo (`1:05`). */
export function duration(secs: number | undefined) {
  if (!secs) return "";
  const s = Math.round(secs);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}
