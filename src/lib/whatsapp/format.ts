// Textos do WhatsApp no leitor (spec 52): nome da conversa, resumo de cada
// tipo de mensagem (o mesmo dos avisos, `whatsapp::summary` no Rust).
import { t } from "../i18n.svelte";
import type { WaChat, WaKind, WaPreview } from "../api";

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

/** Última mensagem na lista: "Você: …" ou, em grupo, "Fulano: …". */
export function preview(last: WaPreview | null | undefined, group: boolean) {
  if (!last) return "";
  const text = last.revoked ? t("Mensagem apagada") : summary(last.kind, last.text, last.fileName);
  if (last.fromMe) return t("Você: {texto}", { texto: text });
  if (group && last.senderName) return `${last.senderName}: ${text}`;
  return text;
}

/** Duração de áudio e vídeo (`1:05`). */
export function duration(secs: number | undefined) {
  if (!secs) return "";
  const s = Math.round(secs);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}
