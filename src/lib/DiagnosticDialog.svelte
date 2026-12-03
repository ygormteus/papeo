<script lang="ts">
  // Copiar diagnóstico (spec 48): pré-visualização só leitura do relatório.
  // Nada é copiado nem gravado antes do clique (R2); Esc ou "Fechar" fecha
  // sem copiar nem gravar (R5).
  import { onMount } from "svelte";
  import Modal from "./Modal.svelte";
  import { t } from "./i18n.svelte";
  import { api, type DiagnosticReport } from "./api";

  let { onclose }: { onclose: () => void } = $props();

  let report = $state<DiagnosticReport | null>(null);
  let error = $state("");
  let status = $state("");
  let busy = $state(false);
  let copyButton = $state<HTMLButtonElement>();

  onMount(() => {
    api
      .diagnosticReport()
      .then((r) => {
        report = r;
        // Foco inicial em "Copiar" (R5), quando o relatório chega.
        queueMicrotask(() => copyButton?.focus());
      })
      .catch((e) => (error = String(e)));
  });

  const removed = $derived(
    !report || report.removed === 0
      ? ""
      : report.removed === 1
        ? t("1 trecho removido pela varredura.")
        : t("{n} trechos removidos pela varredura.", { n: report.removed }),
  );

  async function copy() {
    if (!report) return;
    try {
      // Exatamente o texto mostrado (R3).
      await navigator.clipboard.writeText(report.text);
      status = t("Copiado");
    } catch {
      status = t("Não foi possível copiar. Use “Salvar em arquivo…”.");
    }
  }

  async function save() {
    if (!report || busy) return;
    busy = true;
    try {
      if (await api.diagnosticSave(report.text)) status = t("Salvo");
    } catch (e) {
      status = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<Modal {onclose} label={t("Diagnóstico")} width={600}>
  <h2 id="diag-title">{t("Diagnóstico")}</h2>
  <p class="hint">
    {t("O relatório não leva nomes de contas, conversas, endereços nem caminhos.")}
    {t("Confira antes de enviar: nada sai do computador sem você colar ou salvar.")}
  </p>
  {#if error}
    <p class="error" role="alert">{error}</p>
  {:else if !report}
    <p class="hint" role="status">{t("Gerando o relatório…")}</p>
  {:else}
    <textarea
      readonly
      class="report"
      aria-label={t("Texto do diagnóstico")}
      aria-describedby="diag-removed"
      spellcheck="false"
      value={report.text}
    ></textarea>
    <p id="diag-removed" class="hint small">{removed}</p>
  {/if}
  <div class="actions">
    <span class="status" role="status" aria-live="polite">{status}</span>
    <button class="btn" onclick={onclose}>{t("Fechar")}</button>
    <button class="btn" onclick={save} disabled={!report || busy}>{t("Salvar em arquivo…")}</button>
    <button class="btn btn-primary" bind:this={copyButton} onclick={copy} disabled={!report}>{t("Copiar")}</button>
  </div>
</Modal>

<style>
  h2 {
    margin: 0 0 6px;
    font-size: 18px;
    font-weight: 600;
  }

  .hint {
    margin: 0 0 12px;
    color: var(--text-muted);
    font-size: 13px;
  }

  .hint.small {
    min-height: 1em;
    margin: 6px 0 12px;
    font-size: 12.5px;
  }

  .error {
    margin: 0 0 12px;
    color: var(--danger);
  }

  .report {
    display: block;
    box-sizing: border-box;
    width: 100%;
    height: min(46vh, 360px);
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg-subtle, var(--bg-hover));
    color: var(--text);
    font: 12px/1.45 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    resize: none;
    white-space: pre;
    overflow: auto;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
  }

  .status {
    flex: 1;
    min-width: 8em;
    font-size: 13px;
    color: var(--text-muted);
  }
</style>
