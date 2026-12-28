import { api, onCentralChange, type ServiceView } from "../api";

// Um despertador para o prazo mais próximo. O PIN, o modo e a própria
// identidade da conta invalidam todos os resultados de uma geração.
export function watchDeadlines(services: ServiceView[], change: (count: number, wake: boolean) => void) {
  let active = true;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const known = new Map<string, number[]>();
  const sequence = new Map<string, number>();
  let previous = 0;
  const schedule = (wake = false) => {
    clearTimeout(timer);
    let total = 0;
    let next = Infinity;
    const now = Date.now();
    for (const list of known.values())
      for (const due of list) {
        if (due <= now) total++;
        else next = Math.min(next, due);
      }
    if (active) change(total, wake && total > previous);
    previous = total;
    if (active && Number.isFinite(next)) {
      timer = setTimeout(() => schedule(true), Math.max(1, Math.min(2_147_000_000, next - now)));
    }
  };
  async function load(s: ServiceView) {
    if (!active) return;
    const n = (sequence.get(s.id) ?? 0) + 1;
    sequence.set(s.id, n);
    let dates: number[];
    try {
      dates = await api.centralDeadlines(s);
    } catch {
      dates = [];
    } // A própria central mostra a falha de leitura.
    if (!active || sequence.get(s.id) !== n) return;
    known.set(s.id, dates);
    schedule();
  }
  const stop = onCentralChange((id) => {
    const s = services.find((x) => x.id === id);
    if (!s || !active) return;
    known.delete(id);
    schedule();
    void load(s);
  });
  const initial = setTimeout(async () => {
    for (const s of services) if (active && !sequence.has(s.id)) await load(s);
  }, 750);
  const focus = () => schedule(true);
  window.addEventListener("focus", focus);
  return () => {
    active = false;
    clearTimeout(timer);
    clearTimeout(initial);
    window.removeEventListener("focus", focus);
    void stop.then((fn) => fn());
  };
}
