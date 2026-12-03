<script lang="ts">
  // Diálogo de senha de PDF (spec 46 R1–R3, R9, R20, R24, R27): campo com
  // foco, "mostrar", Enter confirma, Esc cancela; a mensagem de senha
  // incorreta não fecha o diálogo e cada tentativa espera a anterior.
  import { tick } from "svelte";
  import { Eye, EyeOff } from "@lucide/svelte";
  import Modal from "./Modal.svelte";
  import { passwordAsk } from "./pdfPassword.svelte";
  import { t } from "./i18n.svelte";

  let value = $state("");
  let show = $state(false);
  let busy = $state(false);
  let error = $state("");
  let field: HTMLInputElement | undefined = $state();
  const req = $derived(passwordAsk.current);

  // Pedido novo: campo limpo e com foco.
  $effect(() => {
    const r = req;
    value = "";
    show = false;
    busy = false;
    error = r?.error ?? "";
    if (r) void tick().then(() => field?.focus());
  });
  // Bloqueio do app: o digitado some (R24).
  $effect(() => {
    void passwordAsk.wipe;
    value = "";
  });

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    const r = req;
    if (!r || busy || !value) return;
    busy = true;
    error = "";
    const typed = value;
    try {
      const why = await r.check(typed);
      if (passwordAsk.current !== r) return;
      if (why === null) {
        value = "";
        r.done(true);
        return;
      }
      error = why;
      value = "";
      await tick();
      field?.focus();
    } finally {
      busy = false;
    }
  }
</script>

{#if req}
  {@const r = req}
  <Modal onclose={() => !busy && r.done(false)} label={r.title} width={400}>
    <form class="ask" onsubmit={submit}>
      <h2>{r.title}</h2>
      <p class="msg">{r.message}</p>
      <label class="field" for="pdf-password">{r.label}</label>
      <div class="row">
        <input
          id="pdf-password"
          bind:this={field}
          bind:value
          type={show ? "text" : "password"}
          autocomplete="off"
          spellcheck="false"
          maxlength="127"
          aria-invalid={!!error}
          aria-describedby={error ? "pdf-password-error" : undefined}
          disabled={busy}
        />
        <button
          type="button"
          class="eye"
          aria-label={show ? t("Esconder a senha") : t("Mostrar a senha")}
          title={show ? t("Esconder a senha") : t("Mostrar a senha")}
          aria-pressed={show}
          onclick={() => ((show = !show), field?.focus())}
        >
          {#if show}<EyeOff size={16} />{:else}<Eye size={16} />{/if}
        </button>
      </div>
      {#if error}<p class="error" id="pdf-password-error" role="alert">{error}</p>{/if}
      {#if busy}<p class="wait" role="status">{t("Conferindo a senha…")}</p>{/if}
      <div class="foot">
        <button type="button" class="text" disabled={busy} onclick={() => r.done(false)}>{t("Cancelar")}</button>
        <button type="submit" class="text primary" data-action="password-ok" disabled={busy || !value}>{r.confirm}</button>
      </div>
    </form>
  </Modal>
{/if}

<style>
  .ask {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  h2 {
    margin: 0;
    font-size: 16px;
  }
  .msg {
    margin: 0;
    color: var(--text-muted);
    overflow-wrap: anywhere;
  }
  .field {
    font-weight: 600;
  }
  .row {
    display: flex;
    gap: 6px;
  }
  input {
    flex: 1;
    min-width: 0;
    padding: 6px 10px;
    border: 1px solid var(--border-strong);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
  }
  input[aria-invalid="true"] {
    border-color: var(--danger);
  }
  .eye {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 34px;
    border: 1px solid var(--border-strong);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
  }
  .error {
    margin: 0;
    color: var(--danger);
  }
  .wait {
    margin: 0;
    color: var(--text-muted);
  }
  .foot {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  button.text {
    padding: 6px 12px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
  }
  button.primary {
    background: var(--primary);
    color: var(--primary-text);
  }
  button:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
