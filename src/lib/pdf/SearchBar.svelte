<script lang="ts">
  import { ChevronUp, ChevronDown, X } from "@lucide/svelte";
  import { t } from "../i18n.svelte";
  import { MAX_HITS, type PdfSearch } from "./search.svelte";

  // Barra de busca flutuante (Ctrl/⌘+F). Enter/Shift+Enter e as setas vão ao
  // próximo/anterior; Esc (tratado na janela) fecha.
  let { search, onclose }: { search: PdfSearch; onclose: () => void } = $props();

  let input: HTMLInputElement | undefined = $state();

  $effect(() => {
    void search.focusTick;
    input?.focus();
    input?.select();
  });

  const status = $derived.by(() => {
    if (search.error === "tooLong") return t("Texto muito longo para buscar.");
    if (search.error) return t("A busca falhou.");
    if (search.index >= 0) {
      const total = search.truncated ? `${MAX_HITS}+` : search.hits.length;
      return t("{n} de {total}", { n: search.index + 1, total }) + (search.searching ? "…" : "");
    }
    if (search.searching) return t("Buscando…");
    return search.query.trim() ? t("Nenhum resultado") : "";
  });
</script>

<div class="find" role="search">
  <input
    bind:this={input}
    bind:value={search.query}
    type="text"
    spellcheck="false"
    autocomplete="off"
    placeholder={t("Buscar no documento")}
    aria-label={t("Buscar no documento")}
    oninput={() => search.input()}
    onkeydown={(e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        search.step(e.shiftKey ? -1 : 1);
      }
    }}
  />
  <span class="count" class:bad={!!search.error} aria-live="polite">{status}</span>
  <button type="button" aria-label={t("Resultado anterior")} title={t("Resultado anterior")} onclick={() => search.step(-1)}>
    <ChevronUp size={16} />
  </button>
  <button type="button" aria-label={t("Próximo resultado")} title={t("Próximo resultado")} onclick={() => search.step(1)}>
    <ChevronDown size={16} />
  </button>
  <button type="button" aria-label={t("Fechar busca")} title={t("Fechar busca")} onclick={onclose}>
    <X size={16} />
  </button>
</div>

<style>
  .find {
    position: absolute;
    top: 8px;
    right: 24px;
    z-index: 6;
    display: flex;
    align-items: center;
    gap: 2px;
    max-width: calc(100% - 32px);
    padding: 5px 6px 5px 8px;
    background: var(--bg);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    box-shadow: var(--shadow-pop);
  }
  input {
    width: 190px;
    min-width: 60px;
    padding: 4px 6px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    outline: none;
  }
  input:focus {
    border-color: var(--accent);
  }
  .count {
    min-width: 70px;
    padding: 0 6px;
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    text-align: center;
  }
  .count.bad {
    color: var(--warn-text);
  }
  button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 26px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text);
    cursor: pointer;
  }
  button:hover {
    background: var(--bg-hover);
  }
</style>
