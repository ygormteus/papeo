<script lang="ts">
  // Seguir canal pelo link (spec 52, R65): mostra o canal antes de seguir.
  import { BadgeCheck, LoaderCircle } from "@lucide/svelte";
  import Modal from "../Modal.svelte";
  import { t } from "../i18n.svelte";
  import { api, errorMessage, type WaChannelPreview } from "../api";
  import { followers } from "./extras";

  let {
    id,
    connected,
    onfollowed,
    onclose,
  }: {
    id: string;
    connected: boolean;
    /** Passou a seguir (ou já seguia e pediu para abrir): o canal. */
    onfollowed: (jid: string) => void;
    onclose: () => void;
  } = $props();

  let link = $state("");
  let preview = $state<WaChannelPreview | null>(null);
  // O link da prévia mostrada: mudar o texto depois disso esconde a prévia.
  let previewed = $state("");
  let busy = $state(false);
  let error = $state("");

  const trimmed = $derived(link.trim());
  const shown = $derived(preview !== null && trimmed === previewed ? preview : null);

  async function look() {
    if (busy || !trimmed || !connected) return;
    const asked = trimmed;
    busy = true;
    error = "";
    preview = null;
    previewed = asked;
    try {
      const p = await api.waChannelPreview(id, asked);
      if (asked === previewed) preview = p;
    } catch (err) {
      error = errorMessage(err);
    } finally {
      busy = false;
    }
  }

  async function follow() {
    const p = shown;
    if (!p || busy || !connected) return;
    busy = true;
    error = "";
    try {
      if (!p.following) await api.waChannelAct(id, p.jid, { op: "follow" });
      onfollowed(p.jid);
    } catch (err) {
      error = errorMessage(err);
    } finally {
      busy = false;
    }
  }

  function submit(e: SubmitEvent) {
    e.preventDefault();
    if (shown) void follow();
    else void look();
  }
</script>

<Modal onclose={() => !busy && onclose()} label={t("Seguir canal pelo link")} width={420}>
  <form class="follow" onsubmit={submit}>
    <h2>{t("Seguir canal pelo link")}</h2>

    <label class="lbl" for="channel-link">{t("Link do canal")}</label>
    <div class="line">
      <!-- svelte-ignore a11y_autofocus -->
      <input
        id="channel-link"
        class="inp"
        type="text"
        bind:value={link}
        placeholder="https://whatsapp.com/channel/…"
        autocomplete="off"
        spellcheck="false"
        autofocus
      />
      <button type="button" class="btn small" disabled={busy || !trimmed || !connected} onclick={look}>
        {#if busy && !shown}<LoaderCircle size={14} class="spin" />{/if}
        {t("Ver o canal")}
      </button>
    </div>

    {#if shown}
      <section class="preview" aria-label={t("Canal")}>
        <strong class="pname">
          {shown.name}
          {#if shown.verified}<span class="verified" title={t("Canal verificado")} role="img" aria-label={t("Canal verificado")}><BadgeCheck size={15} /></span>{/if}
        </strong>
        <span class="muted">{followers(shown.subscribers)}</span>
        {#if shown.description?.trim()}<p class="desc">{shown.description}</p>{/if}
        {#if shown.following}<p class="note">{t("Você já segue este canal.")}</p>{/if}
      </section>
    {/if}

    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="dialog-actions">
      <button type="button" class="btn" onclick={onclose} disabled={busy}>{t("Cancelar")}</button>
      {#if shown}
        <button type="submit" class="btn btn-primary" disabled={busy || !connected}>
          {#if busy}<LoaderCircle size={14} class="spin" />{/if}
          {shown.following ? t("Abrir o canal") : t("Seguir")}
        </button>
      {/if}
    </div>
  </form>
</Modal>

<style>
  .follow h2 {
    margin: 0 0 10px;
    font-size: 17px;
  }
  .lbl {
    display: block;
    margin: 10px 0 4px;
    font-size: 13px;
    font-weight: 500;
  }
  .line {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .inp {
    flex: 1;
    min-width: 0;
    box-sizing: border-box;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    outline: none;
  }
  .inp:focus {
    border-color: var(--primary);
  }
  .preview {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-top: 12px;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-subtle, var(--bg));
  }
  .pname {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 15px;
    overflow-wrap: anywhere;
  }
  .verified {
    display: inline-flex;
    color: var(--accent);
  }
  .muted {
    font-size: 12px;
    color: var(--text-muted);
  }
  .desc {
    margin: 4px 0 0;
    max-height: 140px;
    overflow-y: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-size: 13px;
  }
  .note {
    margin: 4px 0 0;
    font-size: 12px;
    color: var(--text-muted);
  }
  .error {
    margin: 8px 0 0;
    font-size: 13px;
    color: var(--danger);
  }
  .btn.small {
    height: 36px;
    flex-shrink: 0;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .dialog-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 14px;
  }
  .follow :global(.spin) {
    animation: cf-spin 1s linear infinite;
  }
  @keyframes cf-spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
