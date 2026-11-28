<script lang="ts">
  import { tick } from "svelte";
  import { ChevronDown, ChevronUp } from "@lucide/svelte";
  import { t } from "./i18n.svelte";
  import { api, type Snapshot } from "./api";
  import { HOME_CARD_LABEL, homeOrder, moveCard, type HomeCard } from "./homeCards";
  import Modal from "./Modal.svelte";
  import Switch from "./Switch.svelte";

  // Personalizar o Início (spec 34): mostrar, esconder e reordenar os
  // cartões. Cada mudança grava na hora.
  let {
    snap,
    run,
    onclose,
  }: {
    snap: Snapshot;
    run: (action: Promise<Snapshot | void>) => Promise<unknown>;
    onclose: () => void;
  } = $props();

  const order = $derived(homeOrder(snap.settings.homeOrder));
  const hidden = $derived(snap.settings.homeHidden);
  const custom = $derived(snap.settings.homeOrder.length > 0 || hidden.length > 0);
  let list: HTMLUListElement;

  function show(id: HomeCard, on: boolean) {
    const next = on ? hidden.filter((h) => h !== id) : [...hidden.filter((h) => h !== id), id];
    run(api.setPreferences({ homeHidden: next }));
  }

  async function move(id: HomeCard, by: -1 | 1) {
    await run(api.setPreferences({ homeOrder: moveCard(order, id, by) }));
    // A linha mudou de lugar: o foco segue o botão (ou o outro, se este
    // ficou desabilitado na ponta).
    await tick();
    const row = list?.querySelector<HTMLElement>(`[data-card="${id}"]`);
    const buttons = row ? [...row.querySelectorAll<HTMLButtonElement>("button")] : [];
    const want = by < 0 ? buttons[0] : buttons[1];
    (want && !want.disabled ? want : buttons.find((b) => !b.disabled))?.focus();
  }
</script>

<Modal {onclose} label={t("Personalizar o Início")} width={460}>
  <h2>{t("Personalizar o Início")}</h2>
  <p class="note">{t("Escolha os cartões que aparecem e a ordem deles. Avisos importantes sempre aparecem.")}</p>

  <ul class="cards" bind:this={list}>
    {#each order as id, i (id)}
      {@const name = t(HOME_CARD_LABEL[id])}
      <li data-card={id} class:off={hidden.includes(id)}>
        <Switch checked={!hidden.includes(id)} label={t("Mostrar {nome}", { nome: name })} onchange={(v) => show(id, v)} />
        <span class="name">{name}</span>
        <button class="icon-btn ghost" disabled={i === 0} aria-label={t("Subir {nome}", { nome: name })} title={t("Subir")} onclick={() => move(id, -1)}>
          <ChevronUp size={16} />
        </button>
        <button
          class="icon-btn ghost"
          disabled={i === order.length - 1}
          aria-label={t("Descer {nome}", { nome: name })}
          title={t("Descer")}
          onclick={() => move(id, 1)}
        >
          <ChevronDown size={16} />
        </button>
      </li>
    {/each}
  </ul>

  <div class="actions">
    <button class="btn" disabled={!custom} onclick={() => run(api.setPreferences({ homeOrder: [], homeHidden: [] }))}>
      {t("Restaurar padrão")}
    </button>
    <button class="btn btn-primary" onclick={onclose}>{t("Fechar")}</button>
  </div>
</Modal>

<style>
  h2 {
    margin: 0 0 6px;
    font-size: 18px;
    font-weight: 600;
  }

  .note {
    margin: 0 0 14px;
    color: var(--text-muted);
    font-size: 13px;
  }

  .cards {
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: 1px solid var(--border);
  }

  .cards li {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 0;
    border-bottom: 1px solid var(--border);
  }

  .name {
    flex: 1;
    min-width: 0;
  }

  li.off .name {
    color: var(--text-muted);
  }

  .actions {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    margin-top: 16px;
  }
</style>
