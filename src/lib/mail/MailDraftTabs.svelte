<script lang="ts">
  import { ArrowLeft, PenLine } from "@lucide/svelte";
  import { t } from "../i18n.svelte";

  let {
    drafts,
    shown,
    onback,
    onshow,
  }: {
    drafts: { key: number; subject: string }[];
    /** Chave do editor à vista (`null`: nenhum). */
    shown: number | null;
    onback: () => void;
    onshow: (key: number) => void;
  } = $props();
</script>

<nav class="draft-tabs" aria-label={t("E-mails em edição")}>
  {#if shown !== null}
    <button type="button" class="draft-tab back-tab" onclick={onback} title={t("Voltar à leitura")}>
      <ArrowLeft size={14} /> {t("Leitura")}
    </button>
  {/if}
  {#each drafts as d (d.key)}
    <button
      type="button"
      class="draft-tab"
      aria-current={shown === d.key ? "true" : undefined}
      onclick={() => onshow(d.key)}
      title={d.subject.trim() || t("Nova mensagem")}
    >
      <PenLine size={13} /> <span>{d.subject.trim() || t("Nova mensagem")}</span>
    </button>
  {/each}
</nav>

<style>
  .draft-tabs {
    display: flex;
    gap: 6px;
    padding: 6px 10px;
    border-top: 1px solid var(--border);
    background: var(--bg-subtle);
    overflow-x: auto;
    flex-shrink: 0;
  }
  .draft-tab {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: 220px;
    padding: 4px 10px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--bg);
    color: inherit;
    font: inherit;
    font-size: 12.5px;
    cursor: pointer;
    flex-shrink: 0;
  }
  .draft-tab span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .draft-tab:hover {
    border-color: var(--accent);
  }
  .draft-tab[aria-current="true"] {
    border-color: var(--accent);
    background: color-mix(in srgb, var(--accent) 12%, var(--bg));
  }
  .draft-tab:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
</style>
