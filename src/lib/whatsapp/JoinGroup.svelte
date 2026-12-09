<script lang="ts">
  // Entrar num grupo por link (spec 52, R57): mostra o grupo antes de entrar.
  import { LoaderCircle } from "@lucide/svelte";
  import Modal from "../Modal.svelte";
  import { t } from "../i18n.svelte";
  import type { WaGroupPreview } from "../api";

  let {
    busy,
    error,
    preview,
    onpreview,
    onjoin,
    onclose,
  }: {
    busy: boolean;
    error: string;
    preview: WaGroupPreview | null;
    onpreview: (link: string) => void;
    onjoin: (link: string) => void;
    onclose: () => void;
  } = $props();

  let link = $state("");
  // O link da prévia mostrada: mudar o texto depois disso esconde a prévia.
  let previewed = $state("");

  const trimmed = $derived(link.trim());
  const showPreview = $derived(preview !== null && trimmed === previewed);

  function submit(e: SubmitEvent) {
    e.preventDefault();
    if (busy || !trimmed) return;
    if (showPreview) {
      onjoin(trimmed);
    } else {
      previewed = trimmed;
      onpreview(trimmed);
    }
  }
</script>

<Modal onclose={() => !busy && onclose()} label={t("Entrar num grupo")} width={420}>
  <form class="join" onsubmit={submit}>
    <h2>{t("Entrar num grupo")}</h2>

    <label class="lbl" for="join-link">{t("Link do grupo")}</label>
    <div class="line">
      <!-- svelte-ignore a11y_autofocus -->
      <input
        id="join-link"
        class="inp"
        type="text"
        bind:value={link}
        placeholder="https://chat.whatsapp.com/…"
        autocomplete="off"
        spellcheck="false"
        autofocus
      />
      <button type="button" class="btn small" disabled={busy || !trimmed} onclick={() => { previewed = trimmed; onpreview(trimmed); }}>
        {#if busy && !showPreview}<LoaderCircle size={14} class="spin" />{/if}
        {t("Ver o grupo")}
      </button>
    </div>

    {#if showPreview && preview}
      <section class="preview" aria-label={t("Grupo")}>
        <strong class="pname">{preview.name}</strong>
        {#if preview.size != null}<span class="muted">{t("{n} participantes", { n: preview.size })}</span>{/if}
        {#if preview.description?.trim()}<p class="desc">{preview.description}</p>{/if}
        {#if preview.approval}<p class="note">{t("Um administrador precisa aprovar a sua entrada.")}</p>{/if}
      </section>
    {/if}

    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="dialog-actions">
      <button type="button" class="btn" onclick={onclose} disabled={busy}>{t("Cancelar")}</button>
      {#if showPreview}
        <button type="submit" class="btn btn-primary" disabled={busy || !trimmed}>
          {#if busy}<LoaderCircle size={14} class="spin" />{/if}
          {t("Entrar no grupo")}
        </button>
      {/if}
    </div>
  </form>
</Modal>

<style>
  .join h2 {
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
    font-size: 15px;
    overflow-wrap: anywhere;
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
  .join :global(.spin) {
    animation: join-spin 1s linear infinite;
  }
  @keyframes join-spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
