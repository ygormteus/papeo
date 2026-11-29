<script lang="ts">
  import { Plus } from "@lucide/svelte";
  import { t } from "../i18n.svelte";

  let {
    sheets,
    active,
    renaming,
    onselect,
    onadd,
    onrenamestart,
    onrename,
    onrenamecancel,
    oncontext,
  }: {
    sheets: string[];
    active: number;
    /** Índice da aba em renomeação inline. */
    renaming: number | null;
    onselect: (i: number) => void;
    onadd: () => void;
    onrenamestart: (i: number) => void;
    /** Devolve a mensagem de erro, ou `null` se renomeou. */
    onrename: (i: number, name: string) => Promise<string | null>;
    onrenamecancel: () => void;
    oncontext: (i: number, x: number, y: number) => void;
  } = $props();

  let text = $state("");
  let error = $state("");
  let input = $state<HTMLInputElement>();
  let busy = false;

  $effect(() => {
    if (renaming != null) {
      text = sheets[renaming] ?? "";
      error = "";
      queueMicrotask(() => {
        input?.focus();
        input?.select();
      });
    }
  });

  async function done() {
    if (renaming == null || busy) return;
    busy = true;
    try {
      const msg = await onrename(renaming, text.trim());
      error = msg ?? "";
    } finally {
      busy = false;
    }
  }

  function key(e: KeyboardEvent) {
    if (e.key === "Enter") {
      e.preventDefault();
      void done();
    } else if (e.key === "Escape") {
      e.preventDefault();
      onrenamecancel();
    }
  }
</script>

<div class="tabs">
  <div class="list" role="tablist" aria-label={t("Abas da planilha")}>
    {#each sheets as name, i (i)}
      {#if renaming === i}
        <span class="rename">
          <input
            bind:this={input}
            bind:value={text}
            class:error={!!error}
            onkeydown={key}
            onblur={() => {
              if (!error && !busy) onrenamecancel();
            }}
            aria-label={t("Nome da aba")}
            aria-invalid={!!error}
            maxlength="31"
            spellcheck="false"
          />
        </span>
      {:else}
        <button
          class="tab"
          class:active={i === active}
          role="tab"
          aria-selected={i === active}
          title={name}
          onclick={() => onselect(i)}
          ondblclick={() => onrenamestart(i)}
          oncontextmenu={(e) => {
            e.preventDefault();
            oncontext(i, e.clientX, e.clientY);
          }}
        >
          {name}
        </button>
      {/if}
    {/each}
  </div>
  {#if renaming != null && error}<span class="err" role="alert">{error}</span>{/if}
  <button class="add" onclick={onadd} aria-label={t("Nova aba")} title={t("Nova aba")}><Plus size={16} /></button>
</div>

<style>
  .tabs {
    position: relative;
    display: flex;
    align-items: stretch;
    gap: 4px;
    padding: 0 8px;
    border-top: 1px solid var(--border);
    background: var(--bg-sidebar);
  }

  .list {
    display: flex;
    min-width: 0;
    overflow-x: auto;
    scrollbar-width: thin;
  }

  .tab {
    flex: none;
    max-width: 200px;
    height: 32px;
    padding: 0 14px;
    border: 0;
    border-bottom: 2px solid transparent;
    background: transparent;
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tab:hover {
    background: var(--bg-hover);
  }

  .tab.active {
    border-bottom-color: var(--accent);
    background: var(--bg);
    color: var(--text);
    font-weight: 600;
  }

  .rename {
    display: inline-flex;
    align-items: center;
    padding: 0 4px;
  }

  .rename input {
    width: 140px;
    height: 24px;
    padding: 0 6px;
    border: 1px solid var(--accent);
    border-radius: 6px;
    background: var(--bg);
    outline: none;
    user-select: text;
    -webkit-user-select: text;
  }

  .rename input.error {
    border-color: var(--danger);
  }

  .err {
    position: absolute;
    left: 8px;
    bottom: 36px;
    max-width: calc(100% - 16px);
    padding: 5px 10px;
    border: 1px solid var(--danger);
    border-radius: 8px;
    background: var(--danger-bg);
    color: var(--danger);
    font-size: 12.5px;
    box-shadow: var(--shadow-pop);
  }

  .add {
    align-self: center;
    display: inline-grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border: 0;
    border-radius: 7px;
    background: transparent;
  }

  .add:hover {
    background: var(--bg-hover);
  }
</style>
