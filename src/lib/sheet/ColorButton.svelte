<script lang="ts">
  import type { Component } from "svelte";
  import { t } from "../i18n.svelte";
  import { Ban } from "@lucide/svelte";
  import { SWATCHES } from "./format";

  let {
    icon: Icon,
    label,
    noneLabel,
    value,
    fallback,
    onpick,
  }: {
    icon: Component<{ size?: number }>;
    label: string;
    noneLabel: string;
    /** Cor atual da célula ativa (`#rrggbb`), se houver. */
    value?: string;
    /** Cor da faixa quando não há cor definida. */
    fallback: string;
    onpick: (color: string | null) => void;
  } = $props();

  let open = $state(false);
  let root: HTMLDivElement;
  let last = $state<string | null>(null);

  const strip = $derived(last ?? value ?? fallback);

  $effect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => {
      if (!root.contains(e.target as Node)) open = false;
    };
    const esc = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        open = false;
      }
    };
    window.addEventListener("pointerdown", away, true);
    window.addEventListener("keydown", esc, true);
    const blur = () => (open = false);
    window.addEventListener("blur", blur);
    return () => {
      window.removeEventListener("blur", blur);
      window.removeEventListener("pointerdown", away, true);
      window.removeEventListener("keydown", esc, true);
    };
  });

  function pick(color: string | null) {
    open = false;
    if (color) last = color;
    onpick(color);
  }
</script>

<div class="color" bind:this={root}>
  <button class="tool split" onclick={() => pick(last ?? value ?? fallback)} aria-label={label} title={label}>
    <Icon size={16} />
    <span class="strip" style:background={strip}></span>
  </button>
  <button
    class="tool caret"
    aria-haspopup="true"
    aria-expanded={open}
    aria-label={t("{acao}: escolher cor", { acao: label })}
    title={t("{acao}: escolher cor", { acao: label })}
    onclick={() => (open = !open)}
  >
    <svg width="8" height="8" viewBox="0 0 8 8" aria-hidden="true"><path d="M1 2.5 4 5.5 7 2.5" fill="none" stroke="currentColor" stroke-width="1.4" /></svg>
  </button>
  {#if open}
    <div class="pop" role="dialog" aria-label={label}>
      <button class="none" onclick={() => pick(null)}><Ban size={14} /> {noneLabel}</button>
      <div class="swatches">
        {#each SWATCHES as color (color)}
          <button
            class="swatch"
            class:on={value?.toLowerCase() === color}
            style:background={color}
            aria-label={color}
            title={color}
            onclick={() => pick(color)}
          ></button>
        {/each}
      </div>
      <label class="custom">
        <span>{t("Mais cores…")}</span>
        <input type="color" value={value ?? fallback} onchange={(e) => pick(e.currentTarget.value)} />
      </label>
    </div>
  {/if}
</div>

<style>
  .color {
    position: relative;
    display: inline-flex;
  }

  .tool {
    display: inline-grid;
    place-items: center;
    height: 30px;
    min-width: 30px;
    padding: 0;
    border: 0;
    border-radius: 7px;
    background: transparent;
  }

  .tool:hover {
    background: var(--bg-hover);
  }

  .split {
    position: relative;
    border-radius: 7px 0 0 7px;
  }

  .caret {
    min-width: 16px;
    width: 16px;
    border-radius: 0 7px 7px 0;
    color: var(--text-muted);
  }

  .strip {
    position: absolute;
    left: 7px;
    right: 7px;
    bottom: 3px;
    height: 3px;
    border-radius: 1px;
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--text) 18%, transparent);
  }

  .pop {
    position: absolute;
    top: 34px;
    left: 0;
    z-index: 40;
    width: 232px;
    padding: 8px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--bg);
    box-shadow: var(--shadow-pop);
  }

  .none {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    height: 30px;
    padding: 0 8px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    text-align: left;
  }

  .none:hover {
    background: var(--bg-hover);
  }

  .swatches {
    display: grid;
    grid-template-columns: repeat(10, 1fr);
    gap: 3px;
    margin: 6px 0;
  }

  .swatch {
    aspect-ratio: 1;
    padding: 0;
    border: 1px solid color-mix(in srgb, var(--text) 18%, transparent);
    border-radius: 4px;
  }

  .swatch:hover,
  .swatch.on {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .custom {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 4px 8px 0;
    font-size: 13px;
  }

  .custom input {
    width: 34px;
    height: 24px;
    padding: 0;
    border: 1px solid var(--border-strong);
    border-radius: 5px;
    background: transparent;
  }
</style>
