<script lang="ts">
  // Escolher um arquivo do Nextcloud (spec 51, etapa 4): para anexar ao
  // e-mail (R23) ou compartilhar na conversa do Talk (R24). Só contas com os
  // arquivos conectados; conectar fica em Documentos ou no leitor do Talk.
  import { onMount } from "svelte";
  import { api, errorMessage, type CloudAccount, type CloudEntry } from "../api";
  import { t } from "../i18n.svelte";
  import Modal from "../Modal.svelte";
  import CloudBrowser from "./CloudBrowser.svelte";

  let {
    title,
    only,
    onpick,
    onclose,
    onnotice,
  }: {
    title: string;
    /** Só esta conta (o Talk compartilha pela própria conta). */
    only?: string;
    onpick: (id: string, entry: CloudEntry) => void;
    onclose: () => void;
    onnotice: (text: string) => void;
  } = $props();

  let accounts = $state<CloudAccount[]>([]);
  let accountId = $state("");
  let loaded = $state(false);
  let error = $state("");

  onMount(async () => {
    try {
      accounts = (await api.cloudAccounts()).filter((a) => a.connected && (!only || a.id === only));
      accountId = accounts[0]?.id ?? "";
    } catch (err) {
      error = errorMessage(err);
    } finally {
      loaded = true;
    }
  });
</script>

<Modal {onclose} label={title} width={760} flush>
  <div class="picker">
    <header>
      <h2>{title}</h2>
      {#if accounts.length > 1}
        <select bind:value={accountId} aria-label={t("Conta do Nextcloud")}>
          {#each accounts as a (a.id)}<option value={a.id}>{a.name}</option>{/each}
        </select>
      {/if}
      <button class="btn" onclick={onclose}>{t("Cancelar")}</button>
    </header>
    {#if error}
      <p class="msg bad" role="alert">{error}</p>
    {:else if loaded && !accountId}
      <p class="msg">{t("Conecte os arquivos do Nextcloud em Documentos > Abrir do Nextcloud.")}</p>
    {:else if accountId}
      {#key accountId}
        <div class="body">
          <CloudBrowser id={accountId} {onnotice} onpick={(e) => onpick(accountId, e)} />
        </div>
      {/key}
    {/if}
  </div>
</Modal>

<style>
  .picker {
    display: flex;
    flex-direction: column;
    height: min(640px, calc(100vh - 80px));
  }
  header {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 14px;
    border-bottom: 1px solid var(--border);
  }
  h2 {
    flex: 1;
    margin: 0;
    font-size: 16px;
    font-weight: 600;
  }
  select {
    padding: 5px 8px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-input, var(--bg));
    color: var(--text);
    font: inherit;
  }
  .body {
    flex: 1;
    min-height: 0;
  }
  .msg {
    padding: 24px 16px;
    color: var(--text-muted);
  }
  .bad {
    color: var(--danger);
  }
</style>
