// Apoio de status, canais e comunidades no leitor do WhatsApp (spec 52, etapa 7).
import { locale, t } from "../i18n.svelte";
import type { WaStatusAuthor } from "../api";
import { phoneOf } from "./format";

/** Iniciais para o círculo sem foto. */
export function initials(name: string) {
  const parts = name
    .replace(/[^\p{L}\p{N}\s]/gu, "")
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  return ((parts[0]?.[0] ?? "") + (parts.length > 1 ? (parts.at(-1)?.[0] ?? "") : "")).toUpperCase() || "#";
}

/** Nome de quem postou ou viu: nome, número ou "Contato sem nome". */
export function personName(p: { jid: string; name?: string | null; phone?: string | null }) {
  return p.name?.trim() || p.phone || phoneOf(p.jid) || t("Contato sem nome");
}

export type Author = Pick<WaStatusAuthor, "jid" | "name" | "phone">;

/** "12,8 mil seguidores" (o separador e o sufixo seguem o idioma). */
export function followers(n: number) {
  if (n === 1) return t("1 seguidor");
  const short = new Intl.NumberFormat(locale(), { notation: "compact", maximumFractionDigits: 1 }).format(n);
  return t("{n} seguidores", { n: short });
}

/** Miniatura JPEG em base64 como `data:`. */
export function thumbUrl(b64: string | undefined | null) {
  return b64 ? `data:image/jpeg;base64,${b64}` : "";
}
