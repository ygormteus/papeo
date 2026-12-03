// Montagem do ponto de partida do editor (responder, encaminhar, descadastrar)
// e formatação de endereços; funções puras extraídas de `MailReader.svelte`.
import { locale, t } from "../i18n.svelte";
import type { ComposeStart } from "../MailComposer.svelte";
import type { MailAddr, MailMessage, MailValidity } from "../api";

export function addr(a: MailAddr) {
  if (!a.name) return a.email;
  const name = /[",;<>@]/.test(a.name) ? `"${a.name.replace(/["\\]/g, "")}"` : a.name;
  return a.email ? `${name} <${a.email}>` : name;
}

export function quote(m: MailMessage) {
  const who = m.from[0] ? addr(m.from[0]) : t("alguém");
  const when = m.date ? new Date(m.date * 1000).toLocaleString(locale(), { dateStyle: "long", timeStyle: "short" }) : "";
  const text = (m.text || "").replace(/\r\n/g, "\n").trimEnd();
  const quoted = text
    .split("\n")
    .map((l) => (l.startsWith(">") ? `>${l}` : `> ${l}`))
    .join("\n");
  const intro = when ? t("Em {data}, {nome} escreveu:", { data: when, nome: who }) : t("{nome} escreveu:", { nome: who });
  return `\n\n${intro}\n${quoted}\n`;
}

export function prefixed(subject: string, prefix: string) {
  const clean = subject.replace(/^((re|res|fw|fwd|enc|encaminhado)\s*:\s*)+/i, "");
  return `${prefix}: ${clean}`;
}

/** Resposta (ou "responder a todos") a `m`, lida na pasta `folder` e na
 * geração `gen`; `me` é o usuário da conta, `signature` a assinatura. */
export function replyStart(
  m: MailMessage,
  all: boolean,
  o: { me: string; signature: string; folder: string; gen: MailValidity },
): ComposeStart {
  const target = m.replyTo.length ? m.replyTo : m.from;
  const toList = target.map(addr);
  const ccList = all
    ? [...m.to, ...m.cc]
        .filter((a) => a.email.toLowerCase() !== o.me && !target.some((t) => t.email === a.email))
        .map(addr)
    : [];
  return {
    to: toList.join(", "),
    cc: ccList.join(", "),
    subject: prefixed(m.subject, "Re"),
    body: o.signature + quote(m),
    inReplyTo: m.messageId || null,
    references: m.references,
    replyFolder: o.folder,
    replyUid: m.uid,
    replyValidity: o.gen,
  };
}

/** Encaminhamento de `m`; `files` são os anexos da original que vão
 * (spec 42, R27) e `unavailable` os que não puderam ir, com a razão (R28). */
export function forwardStart(
  m: MailMessage,
  signature: string,
  files: Pick<ComposeStart, "attachments" | "unavailable"> = {},
): ComposeStart {
  const head = [
    t("---------- Mensagem encaminhada ----------"),
    t("De: {valor}", { valor: m.from.map(addr).join(", ") }),
    m.date ? t("Data: {valor}", { valor: new Date(m.date * 1000).toLocaleString(locale()) }) : "",
    t("Assunto: {valor}", { valor: m.subject }),
    t("Para: {valor}", { valor: m.to.map(addr).join(", ") }),
  ]
    .filter(Boolean)
    .join("\n");
  return { subject: prefixed(m.subject, t("Enc")), body: `${signature}\n\n${head}\n\n${m.text}`, ...files };
}

/** Editor para um `mailto:` de List-Unsubscribe (`target` começa por `mailto:`). */
export function mailtoStart(target: string): ComposeStart {
  const [to = "", qs = ""] = target.slice(7).split("?");
  const decode = (v: string) => {
    try {
      return decodeURIComponent(v);
    } catch {
      return v;
    }
  };
  // `mailto:` não usa `+` como espaço (URLSearchParams usaria).
  const params = new Map(
    qs
      .split("&")
      .map((p) => p.split("="))
      .map(([k = "", v = ""]) => [decode(k).toLowerCase(), decode(v)] as const),
  );
  return {
    to: decode(to),
    subject: params.get("subject") || "unsubscribe",
    body: params.get("body") ?? "",
  };
}
