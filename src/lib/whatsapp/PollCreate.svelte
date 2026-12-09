<script lang="ts">
  // Nova enquete (spec 52, R51): pergunta, de 2 a 12 opções e várias respostas.
  import { LoaderCircle, X } from "@lucide/svelte";
  import Modal from "../Modal.svelte";
  import { t } from "../i18n.svelte";

  let {
    busy,
    error,
    onsubmit,
    onclose,
  }: {
    busy: boolean;
    error: string;
    onsubmit: (question: string, options: string[], multi: boolean) => void;
    onclose: () => void;
  } = $props();

  const MAX_OPTIONS = 12;

  let nextId = 2;
  let question = $state("");
  let options = $state<{ id: number; text: string }[]>([
    { id: 0, text: "" },
    { id: 1, text: "" },
  ]);
  let multi = $state(true);
  let list = $state<HTMLElement>();

  const filled = $derived(options.map((o) => o.text.trim()).filter(Boolean));
  const duplicated = $derived(new Set(filled).size !== filled.length);
  const valid = $derived(question.trim() !== "" && filled.length >= 2 && !duplicated);

  function edit() {
    // Quando a última opção ganha texto, aparece uma vazia.
    const last = options[options.length - 1];
    if (last.text.trim() && options.length < MAX_OPTIONS) options.push({ id: nextId++, text: "" });
  }

  function remove(i: number) {
    options.splice(i, 1);
    if (options.length < MAX_OPTIONS && options[options.length - 1].text.trim()) options.push({ id: nextId++, text: "" });
  }

  function inputs() {
    return [...(list?.querySelectorAll<HTMLInputElement>("input.opt") ?? [])];
  }

  function optKey(e: KeyboardEvent, i: number) {
    if (e.key !== "Enter") return;
    e.preventDefault();
    inputs()[i + 1]?.focus();
  }

  function questionKey(e: KeyboardEvent) {
    if (e.key !== "Enter") return;
    e.preventDefault();
    inputs()[0]?.focus();
  }

  function submit(e: SubmitEvent) {
    e.preventDefault();
    if (busy || !valid) return;
    onsubmit(question.trim(), filled, multi);
  }
</script>

<Modal onclose={() => !busy && onclose()} label={t("Nova enquete")} width={420}>
  <form class="poll" onsubmit={submit}>
    <h2>{t("Nova enquete")}</h2>

    <label class="lbl" for="poll-question">{t("Pergunta")}</label>
    <!-- svelte-ignore a11y_autofocus -->
    <input
      id="poll-question"
      class="inp"
      type="text"
      bind:value={question}
      maxlength={255}
      autocomplete="off"
      placeholder={t("Faça uma pergunta")}
      onkeydown={questionKey}
      autofocus
    />

    <span class="lbl" id="poll-opts">{t("Opções")}</span>
    <ul class="opts" bind:this={list} aria-labelledby="poll-opts">
      {#each options as o, i (o.id)}
        <li class="opt-row">
          <input
            class="inp opt"
            type="text"
            bind:value={o.text}
            maxlength={100}
            autocomplete="off"
            placeholder={t("Opção {n}", { n: i + 1 })}
            aria-label={t("Opção {n}", { n: i + 1 })}
            oninput={edit}
            onkeydown={(e) => optKey(e, i)}
          />
          {#if options.length > 2}
            <button type="button" class="x" title={t("Tirar a opção {n}", { n: i + 1 })} aria-label={t("Tirar a opção {n}", { n: i + 1 })} onclick={() => remove(i)}>
              <X size={14} />
            </button>
          {/if}
        </li>
      {/each}
    </ul>
    {#if duplicated}<p class="error" role="alert">{t("As opções não podem se repetir.")}</p>{/if}

    <label class="check">
      <input type="checkbox" bind:checked={multi} />
      <span>{t("Permitir várias respostas")}</span>
    </label>

    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="dialog-actions">
      <button type="button" class="btn" onclick={onclose} disabled={busy}>{t("Cancelar")}</button>
      <button type="submit" class="btn btn-primary" disabled={busy || !valid}>
        {#if busy}<LoaderCircle size={14} class="spin" />{/if}
        {t("Enviar a enquete")}
      </button>
    </div>
  </form>
</Modal>

<style>
  .poll h2 {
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
  .opts {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: min(280px, 40vh);
    overflow-y: auto;
  }
  .opt-row {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .x {
    display: inline-grid;
    place-items: center;
    width: 30px;
    height: 30px;
    flex-shrink: 0;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text-muted);
  }
  .x:hover,
  .x:focus-visible {
    background: var(--bg-hover);
    color: var(--text);
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 12px;
    font-size: 14px;
    cursor: pointer;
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
  .poll :global(.spin) {
    animation: poll-spin 1s linear infinite;
  }
  @keyframes poll-spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
