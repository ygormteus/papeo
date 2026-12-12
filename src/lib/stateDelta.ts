import type { Snapshot } from "./api";

/** O backend mantém o mesmo evento também para a primeira publicação e o bloqueio. */
export type StateEvent = Snapshot | {
  baseRev: number;
  rev: number;
  changes: Partial<Omit<Snapshot, "rev" | "locked">>;
};

/** Mescla só sobre a versão de origem. Janelas recém-montadas ou ocultas
 * podem perder um evento. Uma única consulta em voo cobre a lacuna. */
export function stateReceiver(
  current: () => Snapshot,
  apply: (state: Snapshot) => void,
  read: () => Promise<Snapshot>,
) {
  let target = 0;
  let fetching = false;
  let disposed = false;

  async function recover() {
    if (fetching) return;
    fetching = true;
    const version = target;
    try {
      const next = await read();
      if (!disposed && next.rev >= current().rev) apply(next);
    } catch {
      // A próxima publicação com lacuna tentará de novo.
    } finally {
      fetching = false;
      if (!disposed && target > version && target > current().rev) void recover();
    }
  }

  function receive(event: StateEvent) {
    if (disposed) return;
    const previous = current();
    if (!("baseRev" in event)) {
      if (event.rev >= previous.rev) apply(event);
    } else if (event.rev > previous.rev) {
      if (previous.rev === event.baseRev && !previous.locked) {
        apply({ ...previous, ...event.changes, rev: event.rev });
      } else {
        target = Math.max(target, event.rev);
        void recover();
      }
    }
  }

  return { receive, dispose: () => { disposed = true; } };
}
