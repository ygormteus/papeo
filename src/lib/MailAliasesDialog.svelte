<script lang="ts">
  import { untrack } from "svelte";
  import Modal from "./Modal.svelte";
  import { api, errorMessage, type ServiceView } from "./api";
  import { t } from "./i18n.svelte";

  // Outros endereços da pessoa numa conta de e-mail (spec 09, R20): não
  // entram nos destinatários de "Responder a todos".
  let { service, onclose }: { service: ServiceView; onclose: () => void } = $props();

  // Como abriu: salvar sem mexer não grava de novo.
  const opened = untrack(() => (service.mail?.aliases ?? []).join("\n"));
  let text = $state(opened);
  let busy = $state(false);
  let error = $state("");

  const parsed = $derived(
    text
      .split(/[\s,;]+/)
      .map((a) => a.trim())
      .filter(Boolean),
  );
  const invalid = $derived(parsed.filter((a) => !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(a)));

  async function save() {
    if (busy) return;
    if (text === opened) return onclose();
    if (invalid.length) {
      error = t("Endereço inválido: {endereco}", { endereco: invalid[0] });
      return;
    }
    // O backend guarda até 20: avisa em vez de descartar o resto calado.
    if (new Set(parsed.map((a) => a.toLowerCase())).size > 20) {
      error = t("Dá para informar até {n} endereços.", { n: 20 });
      return;
    }
    busy = true;
    error = "";
    try {
      await api.setMailAliases(service.id, parsed);
      onclose();
    } catch (err) {
      error = errorMessage(err);
    } finally {
      busy = false;
    }
  }
</script>

<Modal {onclose} label={t("Meus endereços em {conta}", { conta: service.name })} width={480}>
  <h2>{t("Meus outros endereços")}</h2>
  <p class="hint">
    {t("Além de {endereco}, por quais endereços você recebe nesta conta (apelido, endereço antigo)? Eles ficam fora de \"Responder a todos\", para a resposta não voltar para você.", { endereco: service.mail?.user ?? "" })}
  </p>
  <label class="field">
    <span>{t("Um endereço por linha")}</span>
    <textarea
      bind:value={text}
      rows="4"
      spellcheck="false"
      autocapitalize="off"
      placeholder="fiscal@exemplo.com"
      aria-invalid={invalid.length > 0}
      oninput={() => (error = "")}
    ></textarea>
  </label>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <div class="actions">
    <button class="btn" onclick={onclose} disabled={busy}>{t("Cancelar")}</button>
    <button class="btn btn-primary" onclick={save} disabled={busy}>{t("Salvar")}</button>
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
  .field {
    display: grid;
    gap: 4px;
    font-size: 13px;
  }
  .field span {
    color: var(--text-muted);
  }
  textarea {
    width: 100%;
    box-sizing: border-box;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-subtle);
    color: var(--text);
    font: inherit;
    resize: vertical;
  }
  .error {
    margin: 8px 0 0;
    color: var(--danger);
    font-size: 13px;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 16px;
  }
</style>
