<script lang="ts">
  // Faixa das janelas de planilha, documento e PDF quando o arquivo é uma
  // cópia de trabalho do Nextcloud (spec 51, etapa 3, R18–R21): de onde veio
  // e o estado do envio de cada gravação. Fora disso, não aparece.
  import { CircleAlert, Cloud, CloudCheck, LoaderCircle } from "@lucide/svelte";
  import { onMount } from "svelte";
  import { api, errorMessage, isMac, onCloudSaved, onCloudUnsent, type CloudWorkInfo } from "../api";
  import ConfirmDialog from "../ConfirmDialog.svelte";
  import { t } from "../i18n.svelte";

  let info = $state<CloudWorkInfo | null>(null);
  let asking = $state(false);
  let busy = $state(false);
  let notice = $state("");
  /** Pediu para fechar durante o envio: fecha quando ele terminar. */
  let closing = $state(false);

  const saveAs = isMac ? "⇧⌘S" : "Ctrl+Shift+S";

  async function refresh() {
    try {
      info = await api.cloudWorkInfo();
    } catch {
      info = null;
    }
    if (!closing || info?.state === "sending") return;
    closing = false;
    if (!info || info.state === "saved") void act(api.cloudWorkDiscard);
    else asking = true;
  }

  /** O app pediu para fechar com a gravação fora do Nextcloud. */
  async function unsent() {
    await refresh();
    if (info?.state === "sending") closing = true;
    else asking = true;
  }

  function stay() {
    asking = false;
    closing = false;
    void api.cloudWorkStay().catch(() => {});
  }

  onMount(() => {
    void refresh();
    const stops = [onCloudSaved(() => void refresh()), onCloudUnsent(() => void unsent())];
    return () => stops.forEach((p) => void p.then((f) => f()));
  });

  async function act(run: () => Promise<void>) {
    if (busy) return;
    busy = true;
    notice = "";
    try {
      await run();
    } catch (err) {
      notice = errorMessage(err);
    } finally {
      busy = false;
      void refresh();
    }
  }

  const where = $derived(info ? (info.folder ? `${info.folder}/${info.name}` : info.name) : "");
</script>

{#if info}
  <div class="cloud-bar" class:bad={info.state === "failed" || info.state === "conflict"} role="status">
    <span class="from" title={`${info.account} · ${where}`}>
      <Cloud size={14} />
      <span class="text">{t("Nextcloud · {conta} · {arquivo}", { conta: info.account, arquivo: where })}</span>
    </span>
    <span class="state">
      {#if info.state === "saved"}
        <CloudCheck size={14} /> {t("Salvo no Nextcloud")}
      {:else if info.state === "sending"}
        <LoaderCircle size={14} class="spin" />
        {closing ? t("Enviando ao Nextcloud; a janela fecha quando terminar…") : t("Enviando ao Nextcloud…")}
        {#if closing}
          <button class="btn small" onclick={stay}>{t("Não fechar")}</button>
        {/if}
      {:else if info.state === "conflict"}
        <CircleAlert size={14} />
        {t("O arquivo mudou no Nextcloud desde que você abriu; nada foi sobrescrito.")}
        <button class="btn small" disabled={busy} onclick={() => act(api.cloudWorkCopy)}>{t("Salvar como cópia")}</button>
        <span class="hint">{t("ou {atalho} para salvar no computador", { atalho: saveAs })}</span>
      {:else}
        <CircleAlert size={14} />
        {info.error || t("Não foi possível enviar ao Nextcloud.")}
        <button class="btn small" disabled={busy} onclick={() => act(api.cloudWorkRetry)}>{t("Tentar de novo")}</button>
        <span class="hint">{t("ou {atalho} para salvar no computador", { atalho: saveAs })}</span>
      {/if}
      {#if notice}<span class="notice" role="alert">{notice}</span>{/if}
    </span>
  </div>
{/if}

{#if asking}
  <ConfirmDialog
    title={t("As alterações ainda não estão no Nextcloud")}
    message={t("A última gravação ficou só neste computador. Ao fechar sem enviar, ela se perde.")}
    confirmLabel={t("Fechar sem enviar")}
    cancelLabel={t("Voltar")}
    onclose={stay}
    onconfirm={() => {
      asking = false;
      void act(api.cloudWorkDiscard);
    }}
  />
{/if}

<style>
  .cloud-bar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 4px 14px;
    padding: 5px 12px;
    font-size: 12.5px;
    color: var(--text-muted);
    background: var(--accent-soft, rgba(37, 99, 235, 0.1));
    border-bottom: 1px solid var(--border);
  }
  .cloud-bar.bad {
    color: var(--text);
    background: color-mix(in srgb, var(--danger) 10%, transparent);
  }
  .from,
  .state {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .state {
    flex-wrap: wrap;
  }
  .text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 50vw;
  }
  .btn.small {
    height: 24px;
    min-height: 0;
    padding: 0 10px;
    font-size: 12.5px;
  }
  .hint {
    color: var(--text-muted);
  }
  .notice {
    color: var(--danger);
  }
  .cloud-bar :global(.spin) {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .cloud-bar :global(.spin) {
      animation: none;
    }
  }
</style>
