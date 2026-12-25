<script lang="ts">
  import { onMount } from "svelte";
  import { Plus, Pencil, Trash2, X } from "@lucide/svelte";
  import { api, type ServiceView } from "../api";
  import { t } from "../i18n.svelte";
  import Modal from "../Modal.svelte";
  import { createItem, items, type Of } from "./records";
  let {
    service,
    onclose,
    oninsert,
  }: {
    service: ServiceView;
    onclose: () => void;
    oninsert: (subject: string, body: string) => void;
  } = $props();
  let saved = $state<Of<"template">[]>([]);
  let editing = $state<Of<"template"> | null>(null);
  let deleting = $state("");
  let error = $state("");
  let busy = $state(true);
  let ready = $state(false);

  onMount(() => {
    api
      .centralList(service)
      .then((rows) => {
        saved = items(rows, "template");
        ready = true;
      })
      .catch((e) => (error = String(e)))
      .finally(() => (busy = false));
  });
  async function save(row: Of<"template">, remove = false) {
    if (busy) return;
    busy = true;
    error = "";
    const data = { ...row.data, title: row.data.title.trim(), subject: row.data.subject.trim() };
    try {
      const rows = await api.centralChange(service, { ...row, data }, remove);
      saved = items(rows, "template");
      editing = null;
      deleting = "";
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<Modal label={t("Modelos de e-mail")} {onclose} width={560}>
  <div class="line">
    <h2>{t("Modelos de e-mail")}</h2>
    <button class="icon-btn" aria-label={t("Fechar")} onclick={onclose}><X size={16} /></button>
  </div>
  <p>{service.mail?.user} · {t("Só nesta conta e neste computador.")}</p>
  {#if editing}
    {@const item = editing}
    <form
      onsubmit={(e) => {
        e.preventDefault();
        void save(item);
      }}
    >
      <label class="field"
        >{t("Nome do modelo")}<input
          class="input"
          maxlength="40"
          required
          bind:value={item.data.title}
        /></label
      >
      <label class="field"
        >{t("Assunto opcional")}<input class="input" maxlength="240" bind:value={item.data.subject} /></label
      >
      <label class="field"
        >{t("Texto do modelo")}<textarea
          class="input"
          required
          rows="7"
          maxlength="8000"
          bind:value={item.data.body}
        ></textarea></label
      >
      <div class="line">
        <button class="btn" type="button" onclick={() => (editing = null)}>{t("Cancelar")}</button>
        <button class="btn btn-primary" disabled={busy || !item.data.body.trim() || !item.data.title.trim()}
          >{t("Salvar modelo")}</button
        >
      </div>
    </form>
  {:else if ready}
    <p>{t("O texto entra antes da sua mensagem. O assunto só é preenchido se estiver vazio.")}</p>
    <button
      class="btn"
      disabled={busy}
      onclick={() => (editing = createItem({ kind: "template", title: "", subject: "", body: "" }))}
    >
      <Plus size={15} />{t("Novo modelo")}
    </button>
    {#each saved as row (row.key)}
      <article>
        <div class="line">
          <h3>{row.data.title}</h3>
          <button class="btn" disabled={busy} onclick={() => oninsert(row.data.subject, row.data.body)}
            >{t("Inserir")}</button
          >
          <button
            class="icon-btn"
            disabled={busy}
            aria-label={t("Editar modelo")}
            onclick={() => (editing = { ...row, data: { ...row.data } })}><Pencil size={15} /></button
          >
          <button
            class="icon-btn"
            disabled={busy}
            aria-label={t("Remover modelo")}
            onclick={() => (deleting = row.key)}><Trash2 size={15} /></button
          >
        </div>
        {#if row.data.subject}<strong>{row.data.subject}</strong>{/if}
        <pre>{row.data.body}</pre>
        {#if deleting === row.key}
          <div class="line">
            <button class="btn" onclick={() => (deleting = "")}>{t("Cancelar")}</button>
            <button class="btn btn-danger" disabled={busy} onclick={() => save(row, true)}
              >{t("Remover modelo")}</button
            >
          </div>
        {/if}
      </article>
    {/each}
  {/if}
  {#if error}<p role="alert">{error}</p>{/if}
</Modal>

<style>
  .line {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
    align-items: center;
  }
  h2,
  h3 {
    margin: 0;
    flex: 1;
    min-width: 0;
    font-size: 16px;
    overflow-wrap: anywhere;
  }
  p,
  pre {
    font: inherit;
    color: var(--text-muted);
    line-height: 1.5;
    font-size: 13px;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  pre {
    max-height: 140px;
    overflow: auto;
  }
  h3 {
    font-size: 14px;
  }
  strong {
    display: block;
    overflow-wrap: anywhere;
    margin-top: 8px;
  }
  form {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 12px;
  }
  textarea {
    resize: vertical;
    min-height: 120px;
  }
  article {
    border-top: 1px solid var(--border);
    margin-top: 12px;
    padding-top: 12px;
  }
  [role="alert"] {
    color: var(--danger);
  }
</style>
