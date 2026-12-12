import type { Component } from "svelte";

/**
 * Componente carregado sob demanda (spec 39): o código só é baixado e
 * interpretado na primeira vez que a tela aparece, ou antes, quando o app
 * fica ocioso (`preloadWhenIdle`). Depois de carregado, `component` devolve o
 * componente na hora, sem piscar.
 *
 * No modelo: `<lazyX.component ... />` (enquanto é `null`, não desenha nada).
 */
export interface Lazy<P extends Record<string, unknown>> {
  readonly component: Component<P> | null;
  /** `quiet`: pré-carga; uma falha não avisa ninguém. */
  load(quiet?: boolean): Promise<void>;
}

const queue: (() => Promise<void> | undefined)[] = [];
let onFail: (err: unknown) => void = () => {};

/** Quem mostra o erro e fecha o diálogo que não carregou (`App.svelte`). */
export function onLazyError(fn: (err: unknown) => void): void {
  onFail = fn;
}

export function lazy<P extends Record<string, unknown>>(
  importer: () => Promise<{ default: Component<P> }>,
  whenIdle: (() => boolean) | false = () => true,
): Lazy<P> {
  let component = $state<Component<P> | null>(null);
  let pending: Promise<void> | null = null;
  // Só a pré-carga é silenciosa: quem pediu a tela de verdade recebe o aviso.
  let quietOnly = true;
  const load = (quiet = false) => {
    if (!quiet) quietOnly = false;
    return (pending ??= importer().then(
      (m) => {
        component = m.default;
      },
      (err) => {
        // Deixa tentar de novo na próxima vez que a tela aparecer.
        pending = null;
        console.error("papeo: falha ao carregar componente", err);
        if (!quietOnly) onFail(err);
        quietOnly = true;
      },
    ));
  };
  const item: Lazy<P> = {
    get component() {
      if (!component) void load();
      return component;
    },
    load,
  };
  // A conta pode ter mudado de modo ou janela desde a montagem.
  if (whenIdle) queue.push(() => (whenIdle() ? load(true) : undefined));
  return item;
}

/** Carrega, um por vez, os componentes ainda não usados quando o app fica ocioso. */
export function preloadWhenIdle(): void {
  const idle = (fn: () => void) =>
    "requestIdleCallback" in window ? requestIdleCallback(fn, { timeout: 5000 }) : setTimeout(fn, 2000);
  const next = (i: number) => {
    if (i >= queue.length) return;
    idle(() => void Promise.resolve(queue[i]()).finally(() => next(i + 1)));
  };
  next(0);
}
