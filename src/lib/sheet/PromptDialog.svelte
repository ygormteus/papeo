<script lang="ts">
  import Modal from "../Modal.svelte";
  import { t } from "../i18n.svelte";

  let {
    title,
    label,
    value,
    unit,
    onclose,
    onconfirm,
  }: {
    title: string;
    label: string;
    value: string;
    /** Unidade mostrada ao lado (caracteres, pontos). */
    unit: string;
    onclose: () => void;
    /** Número digitado; `null` volta ao padrão (campo vazio). */
    onconfirm: (n: number | null) => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let text = $state(value);
  const parsed = $derived.by(() => {
    const s = text.trim().replace(",", ".");
    if (s === "") return null;
    const n = Number(s);
    return Number.isFinite(n) && n >= 0 && n <= 1000 ? n : undefined;
  });

  function submit(e: Event) {
    e.preventDefault();
    if (parsed !== undefined) onconfirm(parsed);
  }
</script>

<Modal {onclose} label={title} width={360}>
  <form onsubmit={submit}>
    <h2>{title}</h2>
    <div class="field">
      <label for="sheet-prompt">{label}</label>
      <div class="row">
        <!-- svelte-ignore a11y_autofocus -->
        <input id="sheet-prompt" class="input" bind:value={text} inputmode="decimal" autocomplete="off" autofocus />
        <span class="unit">{unit}</span>
      </div>
      <p class="hint">{t("Deixe vazio para voltar ao padrão.")}</p>
    </div>
    <div class="actions">
      <button type="button" class="btn" onclick={onclose}>{t("Cancelar")}</button>
      <button type="submit" class="btn btn-primary" disabled={parsed === undefined}>{t("Aplicar")}</button>
    </div>
  </form>
</Modal>

<style>
  h2 {
    margin: 0 0 14px;
    font-size: 18px;
    font-weight: 600;
  }

  .row {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .row .input {
    flex: 1;
    min-width: 0;
  }

  .unit {
    color: var(--text-muted);
  }

  .hint {
    margin: 2px 0 0;
    font-size: 12.5px;
    color: var(--text-muted);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 18px;
  }
</style>
