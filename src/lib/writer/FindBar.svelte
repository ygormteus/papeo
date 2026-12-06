<script lang="ts">
  // Localizar e substituir (spec 50 R10): Ctrl+F abre só a busca; Ctrl+H
  // também a troca.
  import { onMount } from "svelte";
  import { ChevronDown, ChevronUp, X } from "@lucide/svelte";
  import { t } from "../i18n.svelte";

  let {
    query = $bindable(""),
    replacement = $bindable(""),
    matchCase = $bindable(false),
    wholeWord = $bindable(false),
    replacing,
    count,
    current,
    readOnly,
    onnext,
    onprev,
    onreplace,
    onreplaceall,
    onclose,
  }: {
    query: string;
    replacement: string;
    matchCase: boolean;
    wholeWord: boolean;
    replacing: boolean;
    count: number;
    /** Ocorrência em destaque (base 0), ou -1. */
    current: number;
    readOnly: boolean;
    onnext: () => void;
    onprev: () => void;
    onreplace: () => void;
    onreplaceall: () => void;
    onclose: () => void;
  } = $props();

  let field: HTMLInputElement | undefined = $state();

  export function focus() {
    field?.focus();
    field?.select();
  }

  onMount(focus);

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      onclose();
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (e.shiftKey) onprev();
      else onnext();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="find" role="search" {onkeydown}>
  <input bind:this={field} class="query" type="search" bind:value={query} placeholder={t("Localizar")} aria-label={t("Localizar")} />
  <span class="count" role="status">
    {#if query}{!count ? t("Nada encontrado") : current < 0 ? t("{total} encontrados", { total: count }) : t("{atual} de {total}", { atual: current + 1, total: count })}{/if}
  </span>
  <button class="icon-btn ghost" onclick={onprev} disabled={!count} aria-label={t("Anterior")} title={t("Anterior (Shift+Enter)")}><ChevronUp size={15} /></button>
  <button class="icon-btn ghost" onclick={onnext} disabled={!count} aria-label={t("Próxima")} title={t("Próxima (Enter)")}><ChevronDown size={15} /></button>
  <label class="opt"><input type="checkbox" bind:checked={matchCase} />{t("Diferenciar maiúsculas")}</label>
  <label class="opt"><input type="checkbox" bind:checked={wholeWord} />{t("Palavra inteira")}</label>
  {#if replacing && !readOnly}
    <input class="query" type="text" bind:value={replacement} placeholder={t("Substituir por")} aria-label={t("Substituir por")} />
    <button class="btn small" onclick={onreplace} disabled={!count}>{t("Substituir")}</button>
    <button class="btn small" onclick={onreplaceall} disabled={!count}>{t("Substituir tudo")}</button>
  {/if}
  <span class="grow"></span>
  <button class="icon-btn ghost" onclick={onclose} aria-label={t("Fechar a busca")}><X size={15} /></button>
</div>

<style>
  .find {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--border);
    background: var(--bg-sidebar);
    font-size: 13px;
    flex: none;
  }

  .query {
    width: 200px;
    height: 28px;
  }

  .count {
    min-width: 80px;
    color: var(--text-muted);
  }

  .opt {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }

  .icon-btn {
    width: 26px;
    height: 26px;
  }

  .grow {
    flex: 1;
  }
</style>
