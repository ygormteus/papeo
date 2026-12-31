<script lang="ts">
  // Adiados da Caixa de Entrada (spec 68): os que voltaram, à vista, e os que
  // ainda esperam, recolhidos.
  import { AlarmClock, ChevronDown, ChevronRight, X } from "@lucide/svelte";
  import { locale, t } from "../i18n.svelte";
  import type { Snoozed } from "../communication/snooze";

  let {
    back,
    asleep,
    selected,
    onopen,
    onend,
  }: {
    back: Snoozed[];
    asleep: Snoozed[];
    selected: number | null;
    /** `returned`: já voltou; abrir conclui. */
    onopen: (s: Snoozed, returned: boolean) => void;
    /** Dispensa a que voltou ou cancela o adiamento. */
    onend: (s: Snoozed) => void;
  } = $props();

  let open = $state(false);
  const label = (at: number) =>
    new Date(at).toLocaleString(locale(), { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
</script>

{#snippet row(s: Snoozed, returned: boolean)}
  <li class:on={selected === s.data.origin.uid}>
    <button class="open" onclick={() => onopen(s, returned)}>
      <span class="line"><span class="who">{s.data.person}</span><span class="when">{label(s.data.due)}</span></span>
      <span class="title">{s.data.title}</span>
    </button>
    <button
      class="icon-btn ghost"
      onclick={() => onend(s)}
      aria-label={returned ? t("Dispensar {nome}", { nome: s.data.title }) : t("Cancelar o adiamento de {nome}", { nome: s.data.title })}
      title={returned ? t("Dispensar") : t("Voltar agora para a lista")}><X size={14} /></button
    >
  </li>
{/snippet}

{#if back.length || asleep.length}
  <section class="snoozed" aria-label={t("Adiados")}>
    {#if back.length}
      <p class="head"><AlarmClock size={13} /> {t("De volta")}</p>
      <ul>{#each back as s (s.key)}{@render row(s, true)}{/each}</ul>
    {/if}
    {#if asleep.length}
      <button class="head toggle" aria-expanded={open} onclick={() => (open = !open)}>
        {#if open}<ChevronDown size={13} />{:else}<ChevronRight size={13} />{/if}
        {t("Adiados ({n})", { n: asleep.length })}
      </button>
      {#if open}
        <ul>{#each asleep as s (s.key)}{@render row(s, false)}{/each}</ul>
        <p class="note">{t("Só ficam escondidos aqui no Papeo. Em outros programas continuam na Caixa de Entrada.")}</p>
      {/if}
    {/if}
  </section>
{/if}

<style>
  .snoozed {
    max-height: 40%;
    overflow-y: auto;
    flex: none;
    border-bottom: 1px solid var(--border);
    background: var(--bg-subtle);
  }
  .head {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    margin: 0;
    padding: 7px 12px;
    border: 0;
    background: transparent;
    color: var(--text-muted);
    font: inherit;
    font-size: 12px;
    font-weight: 600;
    text-align: left;
  }
  .toggle {
    cursor: pointer;
  }
  .toggle:hover {
    background: var(--bg-hover);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    display: flex;
    align-items: center;
    gap: 4px;
    padding-right: 8px;
    border-top: 1px solid var(--border);
  }
  li.on {
    background: var(--bg-hover);
    box-shadow: inset 3px 0 0 var(--primary);
  }
  .open {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 2px;
    padding: 8px 4px 8px 14px;
    border: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: 13px;
    text-align: left;
    cursor: pointer;
  }
  .open:hover {
    background: var(--bg-hover);
  }
  .line {
    display: flex;
    gap: 8px;
  }
  .who {
    flex: 1;
  }
  .who,
  .title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .when {
    font-size: 12px;
    color: var(--text-muted);
    white-space: nowrap;
  }
  .note {
    margin: 0;
    padding: 6px 14px 8px;
    border-top: 1px solid var(--border);
    font-size: 12px;
    color: var(--text-muted);
  }
</style>
