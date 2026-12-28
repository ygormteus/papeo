<script lang="ts">
  import { onMount } from "svelte";
  import { ExternalLink, MessagesSquare, Star, Trash2, X } from "@lucide/svelte";
  import Modal from "../Modal.svelte";
  import { api, type ServiceView } from "../api";
  import { t } from "../i18n.svelte";
  import { destination, isChannel } from "../social";
  import { createItem, items, type Item } from "./records";
  let { service, onclose, onfollow }: { service: ServiceView; onclose: () => void; onfollow: () => void } =
    $props();
  const network = $derived(destination(service));
  let rows = $state<Item[]>([]);
  let error = $state("");
  let title = $state("");
  let link = $state("");
  let busy = $state(false);
  let ready = $state(false);
  const saved = $derived(items(rows, "bookmark"));
  const duplicate = $derived(saved.find((r) => r.data.url === link.trim()));
  onMount(() => {
    if (service.kind === "discord")
      api
        .centralList(service)
        .then((r) => {
          rows = r;
          ready = true;
        })
        .catch((e) => (error = String(e)));
  });
  async function change(row: Item, remove: boolean) {
    if (busy) return;
    busy = true;
    error = "";
    try {
      rows = await api.centralChange(service, row, remove);
      if (!remove) title = link = "";
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
  async function open(external: boolean, url?: string) {
    if (busy) return;
    busy = true;
    try {
      await api.socialOpen(service.id, service.session, external, url);
      onclose();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<Modal label={t("Mensagens da conta")} width={490} {onclose}>
  <div class="line">
    <MessagesSquare size={20} />
    <h2>{service.name}</h2>
    <button class="icon-btn" aria-label={t("Fechar")} onclick={onclose}><X size={17} /></button>
  </div>
  <p>{network?.name} · {t("As mensagens ficam no site oficial. O navegador pode usar outra conta.")}</p>
  <div class="line wrap">
    <button class="btn btn-primary" disabled={busy} onclick={() => open(false)}>{t("Abrir mensagens")}</button>
    <button class="btn" disabled={busy} onclick={() => open(true)}
      ><ExternalLink size={15} />{t("Abrir no navegador")}</button
    >
    <button class="btn" onclick={onfollow}>{t("Criar pendência")}</button>
  </div>
  {#if service.kind === "discord"}
    <h3><Star size={15} /> {t("Canais e conversas favoritos")}</h3>
    {#each saved as row (row.key)}
      <div class="line fav">
        <button class="btn go" title={row.data.url} disabled={busy} onclick={() => open(false, row.data.url)}
          >{row.data.title}</button
        >
        <button
          class="icon-btn"
          aria-label={t("Remover favorito")}
          disabled={busy}
          onclick={() => change(row, true)}><Trash2 size={16} /></button
        >
      </div>
    {/each}
    {#if ready}
      <form
        onsubmit={(e) => {
          e.preventDefault();
          if (title.trim() && isChannel(link.trim()) && !duplicate)
            change(createItem({ kind: "bookmark", title: title.trim(), url: link.trim() }), false);
        }}
      >
        <label class="field"
          >{t("Nome do favorito")}<input class="input" maxlength="40" required bind:value={title} /></label
        >
        <label class="field"
          >{t("Link do canal ou da conversa")}<input
            type="url"
            autocomplete="off"
            class="input"
            placeholder="https://discord.com/channels/123/456"
            bind:value={link}
            required
          /></label
        >
        {#if duplicate}<small>{t("Este link já está nos favoritos.")}</small>
        {:else if link.trim() && !isChannel(link.trim())}<small
            >{t("Cole o link do canal do Discord, sem convite ou mensagem no final.")}</small
          >{/if}
        <button class="btn" disabled={busy || !title.trim() || !isChannel(link.trim()) || !!duplicate}
          >{t("Salvar favorito")}</button
        >
      </form>
    {/if}
  {/if}
  {#if error}<p role="alert">{error}</p>{/if}
</Modal>

<style>
  h2 {
    margin: 0;
    font-size: 17px;
    flex: 1;
    overflow-wrap: anywhere;
    min-width: 0;
  }
  h3,
  .line {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  h3 {
    font-size: 14px;
    margin: 20px 0 8px;
    border-top: 1px solid var(--border);
    padding-top: 16px;
  }
  .wrap {
    flex-wrap: wrap;
  }
  p,
  small {
    color: var(--text-muted);
    font-size: 13px;
    line-height: 1.5;
    overflow-wrap: anywhere;
  }
  form {
    display: grid;
    gap: 10px;
    margin-top: 12px;
  }
  .fav {
    margin-top: 4px;
  }
  .go {
    flex: 1;
    justify-content: flex-start;
    white-space: normal;
    overflow-wrap: anywhere;
    min-width: 0;
    text-align: left;
  }
  [role="alert"] {
    color: var(--danger);
  }
</style>
