<script lang="ts">
  // Grupo novo (spec 52, R54): nome e participantes das conversas ou pelo número.
  import { LoaderCircle } from "@lucide/svelte";
  import Modal from "../Modal.svelte";
  import { t } from "../i18n.svelte";
  import PeoplePicker from "./PeoplePicker.svelte";

  let {
    contacts,
    busy,
    error,
    onsubmit,
    onclose,
  }: {
    contacts: { jid: string; name: string; phone?: string | null }[];
    busy: boolean;
    error: string;
    onsubmit: (name: string, members: string[]) => void;
    onclose: () => void;
  } = $props();

  let name = $state("");
  let members = $state<string[]>([]);

  const valid = $derived(name.trim() !== "" && members.length >= 1);

  function submit(e: SubmitEvent) {
    e.preventDefault();
    if (busy || !valid) return;
    onsubmit(name.trim(), members);
  }
</script>

<Modal onclose={() => !busy && onclose()} label={t("Grupo novo")} width={420}>
  <form class="group" onsubmit={submit}>
    <h2>{t("Grupo novo")}</h2>

    <label class="lbl" for="group-name">{t("Nome do grupo")}</label>
    <!-- svelte-ignore a11y_autofocus -->
    <input id="group-name" class="inp" type="text" bind:value={name} maxlength={100} autocomplete="off" autofocus />

    <span class="lbl">{t("Participantes")}</span>
    <PeoplePicker {contacts} bind:selected={members} />

    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="dialog-actions">
      <button type="button" class="btn" onclick={onclose} disabled={busy}>{t("Cancelar")}</button>
      <button type="submit" class="btn btn-primary" disabled={busy || !valid}>
        {#if busy}<LoaderCircle size={14} class="spin" />{/if}
        {t("Criar grupo")}
      </button>
    </div>
  </form>
</Modal>

<style>
  .group h2 {
    margin: 0 0 10px;
    font-size: 17px;
  }
  .lbl {
    display: block;
    margin: 10px 0 4px;
    font-size: 13px;
    font-weight: 500;
  }
  .inp {
    width: 100%;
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
  .error {
    margin: 8px 0 0;
    font-size: 13px;
    color: var(--danger);
  }
  .dialog-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 14px;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .group :global(.spin) {
    animation: group-spin 1s linear infinite;
  }
  @keyframes group-spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
