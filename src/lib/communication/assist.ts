export type Operation = "summary" | "reply" | "translate" | "tasks";
export type Target = "pt" | "en" | "es" | "fr" | "de" | "it";
export type Model = { name: string; digest: string };
export type Ask =
  | { kind: "list"; consent: boolean }
  | { kind: "generate"; consent: boolean; operation: Operation; language: Target; text: string; model: Model }
  | { kind: "cancel" };
export type Result =
  | { kind: "models"; models: Model[] }
  | { kind: "result"; text: string; limited: boolean }
  | { kind: "cancelled" };
export const MAX_INPUT = 6000;

interface ChatLine {
  text?: string | null;
  system?: boolean;
  revoked?: boolean;
  viewOnce?: boolean;
  fromMe?: boolean;
  own?: boolean;
  kind?: string;
  files?: unknown[];
}

// Chamado apenas ao abrir a prévia. Sem nomes, telefones, números de
// mensagem, anexos, textos temporários de visualização única ou citações.
export function recentText(list: ChatLine[], me: string, other: string) {
  const lines: string[] = [];
  let size = 0;
  for (let i = list.length - 1; i >= 0 && lines.length < 20 && size < MAX_INPUT; i--) {
    const m = list[i];
    if (
      m.system ||
      m.revoked ||
      m.viewOnce ||
      m.files?.length ||
      (m.kind && m.kind !== "text") ||
      !m.text?.trim()
    )
      continue;
    const line = (m.fromMe || m.own ? me : other) + ": " + m.text.trim();
    lines.push(line);
    size += line.length + 1;
  }
  return lines.reverse().join("\n").slice(-MAX_INPUT);
}
export const cleanTask = (line: string) =>
  line
    .replace(/^\s*(?:[-•*]|\d+[.)])\s*/u, "")
    .trim()
    .slice(0, 500);
