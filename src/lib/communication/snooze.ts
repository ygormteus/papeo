// Adiar um e-mail (spec 68): regras puras, sem Svelte (testadas em
// `tests/mail-snooze.test.mjs`). O adiamento é uma pendência da central com
// a chave marcada; a mensagem não sai do lugar no servidor.
import type { Follow, Item, Of } from "./records";

const PREFIX = "snooze-";
const DAY = 24 * 60 * 60 * 1000;
export const SNOOZE_MAX = 365 * DAY;

/** Marca a frase para o catálogo (identidade: roda também no Node). */
const tk = (pt: string): string => pt;

export interface SnoozeTime {
  /** Chave do catálogo (português). */
  label: string;
  /** Milissegundos Unix. */
  at: number;
}

const hourOf = (base: Date, days: number, hour: number) =>
  new Date(base.getFullYear(), base.getMonth(), base.getDate() + days, hour, 0, 0, 0);

/** Atalhos (R1): daqui a umas 3 horas (hora cheia, até as 21h), amanhã 8h e
 * a próxima segunda 8h, sem repetir o amanhã. */
export function snoozeTimes(now: Date): SnoozeTime[] {
  const list: SnoozeTime[] = [];
  const hour = now.getHours() + 3;
  if (hour <= 21) list.push({ label: tk("Mais tarde hoje"), at: hourOf(now, 0, hour).getTime() });
  list.push({ label: tk("Amanhã cedo"), at: hourOf(now, 1, 8).getTime() });
  let days = 2;
  while (hourOf(now, days, 8).getDay() !== 1) days++;
  list.push({ label: tk("Na segunda"), at: hourOf(now, days, 8).getTime() });
  return list;
}

/** `null` se a hora serve; senão a chave do aviso. */
export function badSnooze(at: number, now: number): string | null {
  if (!Number.isFinite(at) || at <= now) return tk("Escolha um horário no futuro.");
  if (at > now + SNOOZE_MAX) return tk("Escolha uma data até 1 ano à frente.");
  return null;
}

export const snoozeKey = (id: string) => PREFIX + id;

export type Snoozed = Of<"follow"> & {
  data: Follow & { origin: Extract<Follow["origin"], { kind: "mail" }>; due: number };
};

/** Adiadas de uma pasta, pela hora. Só valem na geração (UIDVALIDITY) em que
 * foram adiadas: noutra, o mesmo UID é outra mensagem (R5). */
export function snoozedIn(rows: Item[], folder: string, validity: number | null): Snoozed[] {
  if (validity === null) return [];
  return rows
    .filter((r): r is Snoozed => {
      const d = r.data;
      return (
        r.key.startsWith(PREFIX) &&
        d.kind === "follow" &&
        d.state === "snoozed" &&
        d.due !== null &&
        d.origin.kind === "mail" &&
        d.origin.folder === folder &&
        d.origin.validity === validity
      );
    })
    .sort((a, b) => a.data.due - b.data.due);
}

/** As que já voltaram (a mais recente primeiro) e as que ainda esperam. */
export function splitSnoozed(list: Snoozed[], now: number): { back: Snoozed[]; waiting: Snoozed[] } {
  return {
    back: list.filter((s) => s.data.due <= now).reverse(),
    waiting: list.filter((s) => s.data.due > now),
  };
}
