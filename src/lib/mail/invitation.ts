import type { TaskFields } from "../api";
import { dateKey } from "../tasks.ts";

export interface Invitation {
  title: string;
  location: string;
  start: string;
  zone: string;
  end: string;
  endZone: string;
  recurring: boolean;
  cancelled: boolean;
  /** O convite pede resposta de um endereço da pessoa (spec 69). */
  reply?: InvitationReply | null;
}
export interface InvitationReply {
  from: string;
  organizer: string;
  /** Participação no convite (`ACCEPTED`…). */
  status: string;
}
export type InvitationAnswer = "accepted" | "tentative" | "declined";

// Resolve um horário civil no fuso do convite. Datas flutuantes permanecem
// no horário da pessoa. Em lacunas de horário de verão, não inventar a hora.
export function instant(raw: string, zone: string): Date | null {
  const match = /^(\d{4})(\d{2})(\d{2})(?:T(\d{2})(\d{2})(\d{2})(Z)?)?$/.exec(raw);
  if (!match) return null;
  const [y, m, d, h, min, s] = match.slice(1, 7).map((v) => Number(v ?? 0));
  const nominal = Date.UTC(y, m - 1, d, h, min, s);
  const date = new Date(nominal);
  if (y < 1000 || date.getUTCMonth() + 1 !== m || date.getUTCDate() !== d || h > 23 || min > 59 || s > 59)
    return null;
  if (match[7]) return date;
  if (!zone || raw.length === 8) {
    const local = new Date(y, m - 1, d, h, min, s);
    return local.getHours() === h && local.getDate() === d ? local : null;
  }
  try {
    const fmt = new Intl.DateTimeFormat("en-US-u-ca-gregory-nu-latn", {
      timeZone: zone,
      hourCycle: "h23",
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
    });
    let when = nominal;
    for (let attempt = 0; attempt < 4; attempt++) {
      const v = Object.fromEntries(fmt.formatToParts(when).map((p) => [p.type, Number(p.value)]));
      const diff = nominal - Date.UTC(v.year, v.month - 1, v.day, v.hour, v.minute, v.second);
      if (!diff) return new Date(when);
      when += diff;
    }
  } catch {
    /* Identificador proprietário de fuso, sem mapeamento seguro. */
  }
  return null;
}

const BEFORE = 15 * 60;

/** Tarefa que lembra do evento (spec 74, R4): 15 minutos antes, ou na hora
 * se já falta menos. `null`: cancelado, passado ou sem data segura (R5). */
export function eventTask(inv: Invitation, noTitle: string, now = new Date()): TaskFields | null {
  const start = inv.cancelled ? null : instant(inv.start, inv.zone);
  if (!start) return null;
  const text = inv.title.trim().slice(0, 200) || noTitle;
  const due = dateKey(start);
  if (inv.start.length === 8) return due >= dateKey(now) ? { text, due } : null;
  const at = Math.floor(start.getTime() / 1000);
  const current = Math.floor(now.getTime() / 1000);
  if (at <= current) return null;
  return { text, due, remindAt: at - BEFORE > current ? at - BEFORE : at };
}

export function invitationTime(inv: Invitation, locale: string): string | null {
  const start = instant(inv.start, inv.zone);
  if (!start) return null;
  const day = inv.start.length === 8;
  const format = new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: day ? undefined : "short" });
  if (!inv.end) return format.format(start);
  const end = instant(inv.end, inv.endZone || inv.zone);
  if (!end || end <= start || (inv.end.length === 8) !== day) return format.format(start);
  // O fim de um evento de dia inteiro é exclusivo no iCalendar.
  if (day) end.setDate(end.getDate() - 1);
  if (end <= start) return format.format(start);
  return format.formatRange(start, end);
}
