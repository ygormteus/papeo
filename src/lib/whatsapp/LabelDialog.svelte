<script lang="ts">
  // Etiqueta de uma mensagem (spec 57, R1 e R2): nome, anotação opcional e,
  // numa etiqueta já posta, a data dela e "Tirar a etiqueta".
  import { LoaderCircle, Tag } from "@lucide/svelte";
  import Modal from "../Modal.svelte";
  import { locale, t } from "../i18n.svelte";
  import type { WaLabel } from "../api";
  import { LABEL_NAME_MAX, LABEL_NOTE_MAX, cleanName, sameName } from "./labels";

  let {
    label,
    preview,
    names,
    hint = "",
    busy,
    error,
    onsubmit,
    onremove,
    onclose,
  }: {
    /** A etiqueta que a mensagem já tem (mudar ou tirar), ou nada (nova). */
    label: WaLabel | null;
    /** Uma linha da mensagem, para a pessoa ver o que está etiquetando. */
    preview: string;
    /** Nomes já usados na conta, do mais recente para trás. */
    names: string[];
    /** O que a etiqueta nova guarda, quando não é o do WhatsApp (spec 60). */
    hint?: string;
    busy: boolean;
    error: string;
    onsubmit: (name: string, note: string) => void;
    onremove: () => void;
    onclose: () => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let name = $state(label?.name ?? "");
  // svelte-ignore state_referenced_locally
  let note = $state(label?.note ?? "");

  const clean = $derived(cleanName(name));
  const suggestions = $derived(names.filter((n) => !sameName(n, clean)).slice(0, 8));
  const stamp = $derived(
    label
      ? new Date(label.at * 1000).toLocaleString(locale(), { day: "2-digit", month: "2-digit", year: "numeric", hour: "2-digit", minute: "2-digit" })
      : "",
  );

  function submit(e: SubmitEvent) {
    e.preventDefault();
    if (busy || !clean) return;
    onsubmit(clean, note.trim());
  }
</script>

<Modal onclose={() => !busy && onclose()} label={label ? t("Etiqueta da mensagem") : t("Etiquetar a mensagem")} width={420}>
  <form class="label-form" onsubmit={submit}>
    <h2><Tag size={16} /> {label ? t("Etiqueta da mensagem") : t("Etiquetar a mensagem")}</h2>
    {#if preview}<p class="preview">{preview}</p>{/if}

    <label class="lbl" for="wa-label-name">{t("Nome da etiqueta")}</label>
    <!-- svelte-ignore a11y_autofocus -->
    <input
      id="wa-label-name"
      class="inp"
      type="text"
      bind:value={name}
      maxlength={LABEL_NAME_MAX}
      autocomplete="off"
      placeholder={t("Ex.: ISS, folha de pagamento")}
      autofocus
    />
    {#if suggestions.length}
      <div class="chips" role="group" aria-label={t("Etiquetas já usadas")}>
        {#each suggestions as s (s)}
          <button type="button" class="chip" onclick={() => (name = s)} disabled={busy}>{s}</button>
        {/each}
      </div>
    {/if}

    <label class="lbl" for="wa-label-note">{t("Anotação (opcional)")}</label>
    <textarea id="wa-label-note" class="inp" bind:value={note} maxlength={LABEL_NOTE_MAX} rows="3"></textarea>

    <p class="hint">
      {#if label}
        {t("Etiquetada em {data}. A data não muda ao editar.", { data: stamp })}
      {:else}
        {hint || t("O Papeo guarda o dia e a hora da etiqueta e uma cópia do texto (e do áudio) neste computador.")}
      {/if}
    </p>

    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="dialog-actions">
      {#if label}
        <button type="button" class="btn btn-danger remove" onclick={onremove} disabled={busy}>{t("Tirar a etiqueta")}</button>
      {/if}
      <button type="button" class="btn" onclick={onclose} disabled={busy}>{t("Cancelar")}</button>
      <button type="submit" class="btn btn-primary" disabled={busy || !clean}>
        {#if busy}<LoaderCircle size={14} class="spin" />{/if}
        {label ? t("Salvar") : t("Etiquetar")}
      </button>
    </div>
  </form>
</Modal>

<style>
  h2 {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0 0 10px;
    font-size: 17px;
  }
  .preview {
    margin: 0 0 4px;
    padding: 6px 10px;
    border-left: 3px solid var(--border-strong);
    border-radius: 4px;
    background: var(--bg-subtle);
    color: var(--text-muted);
    font-size: 13px;
    overflow: hidden;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow-wrap: anywhere;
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
  textarea.inp {
    resize: vertical;
    min-height: 64px;
    max-height: 200px;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 6px;
  }
  .chip {
    max-width: 100%;
    padding: 3px 10px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--bg-subtle);
    color: var(--text);
    font: inherit;
    font-size: 12.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    cursor: pointer;
  }
  .chip:hover,
  .chip:focus-visible {
    border-color: var(--primary);
  }
  .hint {
    margin: 8px 0 0;
    font-size: 12px;
    color: var(--text-muted);
  }
  .error {
    margin: 8px 0 0;
    font-size: 13px;
    color: var(--danger);
  }
  .dialog-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 14px;
  }
  .remove {
    margin-right: auto;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .label-form :global(.spin) {
    animation: label-spin 1s linear infinite;
  }
  @keyframes label-spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
