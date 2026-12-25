<script module lang="ts">
  // Um observador por lista. A primeira medição mantém a altura
  // real mesmo ao inserir outra página antes das mensagens visíveis.
  const observers = new WeakMap<
    Element,
    { io: IntersectionObserver; rows: Map<Element, (entry: IntersectionObserverEntry) => void> }
  >();
  function watch(row: HTMLElement, onChange: (entry: IntersectionObserverEntry) => void) {
    const root = row.closest(".messages, .items, [data-history]");
    if (!root || typeof IntersectionObserver === "undefined") return;
    let pool = observers.get(root);
    if (!pool) {
      const rows = new Map<Element, (entry: IntersectionObserverEntry) => void>();
      const io = new IntersectionObserver(
        (entries) => {
          for (const entry of entries) rows.get(entry.target)?.(entry);
        },
        { root, rootMargin: "900px 0px" },
      );
      pool = { io, rows };
      observers.set(root, pool);
    }
    pool.rows.set(row, onChange);
    pool.io.observe(row);
    return () => {
      pool.io.unobserve(row);
      pool.rows.delete(row);
      if (!pool.rows.size) {
        pool.io.disconnect();
        observers.delete(root);
      }
    };
  }
</script>

<script lang="ts">
  import type { Snippet } from "svelte";
  let {
    enabled,
    keep = false,
    msg,
    children,
  }: {
    enabled: boolean;
    keep?: boolean;
    msg?: string | number;
    children: Snippet;
  } = $props();
  let row: HTMLDivElement;
  let height = $state(0);
  let nearby = $state(true);
  const show = $derived(!enabled || nearby || keep || !height);
  $effect(() => {
    if (!enabled) {
      nearby = true;
      return;
    }
    return watch(row, (entry) => {
      if (entry.isIntersecting) {
        nearby = true;
        return;
      }
      const selection = row.ownerDocument.getSelection();
      if (
        row.contains(row.ownerDocument.activeElement) ||
        (selection && !selection.isCollapsed && selection.containsNode(row, true)) ||
        [...row.querySelectorAll<HTMLMediaElement>("audio,video")].some(
          (player) => !player.paused && !player.ended,
        )
      )
        return;
      const measured = entry.boundingClientRect.height;
      if (measured > 0) {
        height = measured;
        nearby = false;
      }
    });
  });
</script>

<div
  bind:this={row}
  class="history-row"
  data-history-id={msg}
  data-spacer={!show || undefined}
  style:height={show ? undefined : height + "px"}
>
  {#if show}{@render children()}{/if}
</div>

<style>
  .history-row {
    flex: none;
    min-width: 0;
  }
  .history-row[data-history-id] {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
</style>
