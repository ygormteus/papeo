// Formatação de e-mails para a lista e a leitura; funções puras extraídas de
// `MailReader.svelte`.
import { locale, t } from "../i18n.svelte";
import type { MailAddr } from "../api";

// Texto puro com endereços clicáveis.
export function pieces(text: string) {
  const out: { text: string; url?: string }[] = [];
  const re = /(https?:\/\/[^\s<>"')\]]+)/g;
  let last = 0;
  for (const m of text.matchAll(re)) {
    if (m.index! > last) out.push({ text: text.slice(last, m.index) });
    out.push({ text: m[0], url: m[0] });
    last = m.index! + m[0].length;
  }
  if (last < text.length) out.push({ text: text.slice(last) });
  return out;
}

export function when(secs: number) {
  if (!secs) return "";
  const d = new Date(secs * 1000);
  const now = new Date();
  if (d.toDateString() === now.toDateString()) {
    return d.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
  }
  if (d.getFullYear() === now.getFullYear()) {
    return d.toLocaleDateString(locale(), { day: "numeric", month: "short" });
  }
  return d.toLocaleDateString(locale(), { day: "2-digit", month: "2-digit", year: "2-digit" });
}

export function who(a: MailAddr | undefined) {
  return a?.name || a?.email || t("(sem remetente)");
}

export function size(n: number) {
  // Uma casa decimal no separador do idioma ("2,9 MB" em português).
  const one = (x: number) => x.toLocaleString(locale(), { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`;
  if (n < 1024 * 1024 * 1024) return `${one(n / 1024 / 1024)} MB`;
  return `${one(n / 1024 / 1024 / 1024)} GB`;
}
