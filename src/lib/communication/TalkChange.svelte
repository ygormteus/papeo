<script lang="ts">
  import { onMount } from "svelte";
  import { Pencil, Trash2, X } from "@lucide/svelte";
  import { api, type ServiceView, type TalkMessage } from "../api";
  import { t } from "../i18n.svelte";
  import Modal from "../Modal.svelte";
  import { matchesScope, scopeOf } from "./records";

  let {
    service,
    room,
    name,
    message,
    onclose,
    onsaved,
  }: {
    service: ServiceView;
    room: string;
    name: string;
    message: TalkMessage;
    onclose: () => void;
    onsaved: (text: string | null) => void;
  } = $props();
  let mode = $state<"view" | "edit" | "delete">("view");
  let draft = $state("");
  let rights = $state({ edit: false, delete: false });
  let loading = $state(true);
  let busy = $state(false);
  let error = $state("");
  let alive = true;
  const title = $derived(
    mode === "edit" ? t("Editar mensagem") : mode === "delete" ? t("Apagar mensagem?") : t("Alterar mensagem"),
  );
  onMount(() => {
    const owner = scopeOf(service);
    draft = message.text;
    void api
      .talkChange(service, room, message, { kind: "inspect" })
      .then((r) => {
        if (alive && matchesScope(service, owner)) rights = r;
      })
      .catch((e) => {
        if (alive) error = String(e);
      })
      .finally(() => (loading = false));
    return () => {
      alive = false;
    };
  });
  async function save() {
    if (busy || error || mode === "view") return;
    const owner = scopeOf(service);
    const next = mode === "delete" ? null : draft.trim();
    if (next !== null && (!next || next === message.text)) return;
    busy = true;
    try {
      await api.talkChange(
        service,
        room,
        message,
        next === null ? { kind: "delete" } : { kind: "edit", text: next },
      );
      if (alive && matchesScope(service, owner)) onsaved(next);
    } catch (e) {
      if (alive) error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<Modal
  label={title}
  onclose={() => {
    if (!busy) onclose();
  }}
>
  <div class="edit-talk">
    <header>
      <h2>{title}</h2>
      <button class="icon-btn" disabled={busy} aria-label={t("Fechar")} onclick={onclose}
        ><X size={17} /></button
      >
    </header>
    <p>{service.name} · {name}</p>
    {#if mode === "edit"}
      <textarea
        rows="6"
        class="input"
        aria-label={t("Novo texto da mensagem")}
        maxlength="32000"
        disabled={busy}
        bind:value={draft}
      ></textarea>
    {:else}
      <blockquote>{message.text}</blockquote>
    {/if}
    {#if error}<p role="alert">{error}</p>
    {:else if loading}<p role="status">{t("Consultando permissões do Talk…")}</p>
    {:else if !rights.edit && !rights.delete}<p>
        {t("O Talk não permite alterar esta mensagem. Atualize a conversa.")}
      </p>
    {:else if mode === "view"}
      <footer>
        {#if rights.delete}<button class="btn" onclick={() => (mode = "delete")}
            ><Trash2 size={15} />{t("Apagar mensagem")}</button
          >{/if}
        {#if rights.edit}<button class="btn btn-primary" onclick={() => (mode = "edit")}
            ><Pencil size={15} />{t("Editar mensagem")}</button
          >{/if}
      </footer>
    {:else}
      <p>
        {t(
          "A mudança vale para a sala inteira. Cópias já recebidas por integrações ou notificações podem permanecer.",
        )}
      </p>
      <footer>
        <button class="btn" disabled={busy} onclick={() => (mode = "view")}>{t("Voltar")}</button>
        <button
          class="btn btn-primary"
          class:danger={mode === "delete"}
          disabled={busy || (mode === "edit" && (!draft.trim() || draft.trim() === message.text))}
          onclick={save}
        >
          {mode === "edit" ? t("Salvar alteração") : t("Apagar para todos")}
        </button>
      </footer>
    {/if}
  </div>
</Modal>

<style>
  .edit-talk {
    display: grid;
    gap: 14px;
    font-size: 13px;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  header,
  footer {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  h2 {
    font-size: 17px;
    flex: 1;
  }
  p,
  h2,
  blockquote {
    margin: 0;
  }
  p {
    color: var(--text-muted);
    line-height: 1.5;
  }
  blockquote {
    color: var(--text);
    max-height: 32vh;
    overflow: auto;
    padding: 12px;
    background: var(--bg-subtle);
    border-radius: 10px;
    white-space: pre-wrap;
  }
  textarea {
    width: 100%;
    height: auto;
    max-height: 36vh;
    resize: vertical;
  }
  footer {
    justify-content: flex-end;
  }
  .danger {
    background: var(--danger);
    color: white;
  }
  [role="alert"] {
    color: var(--danger);
  }
</style>
