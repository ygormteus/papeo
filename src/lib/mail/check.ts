// Conferência antes de enviar (spec 72). Puro, sem Svelte (testado em
// `tests/mail-check.test.mjs`); nada é consultado na rede.
import { base } from "./suspicious.ts";

/** Endereços à vista de todos a partir dos quais vale lembrar do Cco. */
export const CROWD = 10;

/** Provedores em que o domínio não diz nada sobre a empresa (rótulo antes
 * do final: `outlook.com`, `outlook.com.br`, `yahoo.co.uk`…). */
const PUBLIC = new Set(
  ("gmail googlemail outlook hotmail live msn yahoo ymail rocketmail icloud me mac aol proton protonmail pm gmx mail " +
    "uol bol terra ig globo globomail r7 zoho yandex fastmail tutanota tuta hey qq 163 126 web libero orange free").split(" "),
);

export interface SendCheck {
  noSubject: boolean;
  /** Quantos se veem em Para e Cc; 0: poucos. */
  crowd: number;
  /** De fora da empresa, num e-mail que também vai para colegas. */
  outside: string[];
}

const address = (text: string) => (/<([^<>]+)>\s*$/.exec(text)?.[1] ?? text).trim().toLowerCase();

/** O que vale perguntar. `known`: quem já estava na conversa respondida. */
export function checkSend(
  mail: { from: string; subject: string; to: string[]; cc: string[]; bcc: string[] },
  known: string[] = [],
  mine: string[] = [],
): SendCheck {
  const old = new Set(known.map(address));
  const own = new Set([mail.from, ...mine].map(address));
  const list = (all: string[]) => [...new Set(all.map(address))].filter((a) => a.includes("@") && !own.has(a));
  const seen = list([...mail.to, ...mail.cc]).filter((a) => !old.has(a)).length;
  const home = base(address(mail.from));
  const everyone = list([...mail.to, ...mail.cc, ...mail.bcc]);
  const work = home.includes(".") && !PUBLIC.has(home.split(".")[0]);
  const outside =
    work && everyone.some((a) => base(a) === home) ? everyone.filter((a) => base(a) !== home && !old.has(a)) : [];
  return { noSubject: !mail.subject.trim(), crowd: seen >= CROWD ? seen : 0, outside };
}
