// Horas do envio agendado (spec 41): atalhos e conferência da hora escolhida,
// no fuso do computador. Puro, sem Svelte (testado em
// `tests/mail-schedule.test.mjs`); os rótulos são chaves do catálogo.

/** Iguais às do backend (`papeo_core::mail_schedule`). */
export const MIN_AHEAD = 60;
export const MAX_AHEAD = 365 * 24 * 60 * 60;
export const LIMIT = 20;

export interface ScheduleTime {
  /** Chave do catálogo (português). */
  label: string;
  /** Segundos Unix. */
  at: number;
}

/** Marca a frase para o catálogo (identidade: roda também no Node). */
const tk = (pt: string): string => pt;

const secs = (d: Date) => Math.floor(d.getTime() / 1000);
const at = (base: Date, days: number, hour: number) => {
  const d = new Date(base.getFullYear(), base.getMonth(), base.getDate() + days, hour, 0, 0, 0);
  return d;
};

/** Atalhos (R1): hoje à noite (20h, se faltar mais de 30 min), amanhã 8h e
 * a próxima segunda 8h (depois de amanhã em diante, sem repetir o amanhã). */
export function scheduleTimes(now: Date): ScheduleTime[] {
  const list: ScheduleTime[] = [];
  const tonight = at(now, 0, 20);
  if (tonight.getTime() - now.getTime() > 30 * 60 * 1000) list.push({ label: tk("Hoje à noite (20h)"), at: secs(tonight) });
  list.push({ label: tk("Amanhã às 8h"), at: secs(at(now, 1, 8)) });
  let days = 2;
  while (at(now, days, 8).getDay() !== 1) days++;
  list.push({ label: tk("Segunda às 8h"), at: secs(at(now, days, 8)) });
  return list;
}

/** Hora aceita (R2): entre 1 min e 365 dias à frente. `null` se ok; senão
 * a chave do aviso. */
export function badTime(when: number, nowSecs: number): string | null {
  if (!Number.isFinite(when) || when < nowSecs + MIN_AHEAD) return tk("Escolha uma hora pelo menos 1 minuto à frente.");
  if (when > nowSecs + MAX_AHEAD) return tk("Escolha uma data até 1 ano à frente.");
  return null;
}
