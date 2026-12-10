<script lang="ts">
  // Transcrição de um arquivo de áudio do Talk ou de um anexo de e-mail
  // (spec 59, R4 e R5): andamento com "Cancelar", o texto com o aviso e
  // "Copiar". O texto não é guardado: quem abre a janela o mantém enquanto
  // a conversa ou a mensagem estiver aberta.
  import { onMount, untrack } from "svelte";
  import { AudioLines, Check, Copy, LoaderCircle } from "@lucide/svelte";
  import Modal from "./Modal.svelte";
  import { t } from "./i18n.svelte";
  import { api, errorMessage, onTranscribe } from "./api";

  let {
    name,
    text: kept = null,
    run,
    ondone,
    onclose,
  }: {
    /** Nome do arquivo. */
    name: string;
    /** Texto já feito nesta conversa ou mensagem, se houver. */
    text?: string | null;
    /** Pede a transcrição ao backend, com o número deste pedido. */
    run: (ticket: number) => Promise<string>;
    /** O texto ficou pronto (quem abriu guarda para a próxima vez). */
    ondone: (text: string) => void;
    onclose: () => void;
  } = $props();

  // O texto que quem abriu já tinha: só o ponto de partida.
  let text = $state<string | null>(untrack(() => kept));
  let busy = $state(false);
  let progress = $state({ done: 0, total: 0 });
  let error = $state("");
  let copied = $state(false);
  let cancelled = false;
  let gone = false;
  /** Número do pedido em curso: o andamento e o cancelar são só dele. */
  let ticket = 0;

  async function start() {
    if (busy) return;
    busy = true;
    cancelled = false;
    error = "";
    copied = false;
    progress = { done: 0, total: 0 };
    ticket = Math.floor(Math.random() * 2 ** 48) + 1;
    try {
      const made = await run(ticket);
      if (gone) return;
      text = made;
      ondone(made);
    } catch (err) {
      // Quem cancelou não precisa ler que cancelou.
      if (!cancelled && !gone) error = errorMessage(err);
    } finally {
      busy = false;
    }
  }

  function cancel() {
    if (cancelled) return;
    cancelled = true;
    void api.transcribeCancel(ticket).catch(() => {});
  }

  /** Fechar no meio cancela: o trabalho não segue sem a janela. */
  function close() {
    if (busy) cancel();
    onclose();
  }

  async function copy() {
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      copied = true;
    } catch (err) {
      error = errorMessage(err);
    }
  }

  onMount(() => {
    let off = () => {};
    void onTranscribe((r) => {
      if (r.ticket === ticket && !r.end) progress = { done: r.done, total: r.total };
    }).then((un) => (gone ? un() : (off = un)));
    if (text === null) void start();
    return () => {
      gone = true;
      off();
      if (busy) cancel();
    };
  });

  const line = $derived(
    progress.total > 1
      ? t("Transcrevendo neste computador: trecho {feito} de {total}", { feito: Math.min(progress.done + 1, progress.total), total: progress.total })
      : t("Transcrevendo neste computador…"),
  );
</script>

<Modal onclose={close} label={t("Transcrição do áudio")} width={560}>
  <div class="transcript">
    <h2><AudioLines size={16} /> {t("Transcrição do áudio")}</h2>
    <p class="file">{name}</p>
    {#if busy}
      <p class="busy" role="status"><LoaderCircle size={14} class="spin" /> <span>{line}</span></p>
    {:else if text !== null}
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <p class="text" tabindex="0">{text}</p>
      <p class="note">{t("Transcrito neste computador; pode ter erros.")} {t("O texto não fica guardado: copie o que precisar.")}</p>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="dialog-actions">
      {#if busy}
        <button type="button" class="btn" onclick={cancel}>{t("Cancelar")}</button>
      {:else}
        {#if text !== null}
          <button type="button" class="btn again" onclick={start}>{t("Transcrever de novo")}</button>
          <button type="button" class="btn btn-primary" onclick={copy}>
            {#if copied}<Check size={14} /> {t("Copiado")}{:else}<Copy size={14} /> {t("Copiar")}{/if}
          </button>
        {:else}
          <button type="button" class="btn again" onclick={start}>{error ? t("Tentar de novo") : t("Transcrever")}</button>
        {/if}
        <button type="button" class="btn" onclick={close}>{t("Fechar")}</button>
      {/if}
    </div>
  </div>
</Modal>

<style>
  h2 {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0 0 6px;
    font-size: 17px;
  }
  .file {
    margin: 0 0 10px;
    font-size: 13px;
    color: var(--text-muted);
    overflow-wrap: anywhere;
  }
  .busy {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin: 0;
    font-size: 13.5px;
    color: var(--text-muted);
  }
  .text {
    max-height: min(46vh, 360px);
    margin: 0;
    padding: 10px 12px;
    overflow-y: auto;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg-subtle);
    font-size: 14px;
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }
  .note {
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
  .again {
    margin-right: auto;
  }
  .btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .transcript :global(.spin) {
    animation: transcript-spin 1s linear infinite;
  }
  @keyframes transcript-spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
