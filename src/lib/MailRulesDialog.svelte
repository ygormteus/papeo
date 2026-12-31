<script lang="ts">
  // Regras para e-mails novos de uma conta (spec 71).
  import { untrack } from "svelte";
  import { ArrowDown, ArrowUp, Plus, Trash2 } from "@lucide/svelte";
  import Modal from "./Modal.svelte";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import { api, errorMessage, type MailFolder, type MailRule, type MailRuleRun, type ServiceView } from "./api";
  import { folderName } from "./mail/folders";
  import { t } from "./i18n.svelte";

  let {
    service,
    folders,
    offline = false,
    onclose,
    onapplied,
    ontoast,
  }: {
    service: ServiceView;
    folders: MailFolder[];
    offline?: boolean;
    onclose: () => void;
    /** As regras mexeram na Caixa de Entrada. */
    onapplied: (run?: MailRuleRun) => void;
    ontoast: (text: string) => void;
  } = $props();

  const MAX = 50;
  type Row = MailRule & { n: number };
  let seq = 0;
  let rows = $state<Row[]>(untrack(() => (service.mail?.rules ?? []).map((r) => ({ ...r, n: ++seq }))));
  const plain = () =>
    rows.map(({ from, to, subject, folder, seen, flagged, enabled }): MailRule => ({
      from: from.trim(),
      to: to.trim(),
      subject: subject.trim(),
      folder,
      seen,
      flagged,
      enabled,
    }));
  let saved = $state(untrack(() => JSON.stringify(plain())));
  const dirty = $derived(JSON.stringify(plain()) !== saved);
  let busy = $state(false);
  let error = $state("");
  let asking = $state(false);
  let list: HTMLElement | undefined = $state();

  // Nada de excluir: a Lixeira não é destino. Rascunhos e Enviados não
  // recebem e-mail de fora.
  const targets = $derived(
    folders.filter((f) => !f.role || f.role === "archive" || f.role === "junk"),
  );

  function add() {
    rows.push({ n: ++seq, from: "", to: "", subject: "", folder: "", seen: false, flagged: false, enabled: true });
    error = "";
    requestAnimationFrame(() => list?.querySelector<HTMLInputElement>("li:last-child input.input")?.focus());
  }
  function move(i: number, step: 1 | -1) {
    const [r] = rows.splice(i, 1);
    rows.splice(i + step, 0, r);
  }

  async function save(close: boolean): Promise<boolean> {
    if (busy) return false;
    const next = plain();
    if (next.some((r) => !r.from && !r.to && !r.subject)) {
      error = t("Informe de quem, para quem ou o assunto da regra.");
      return false;
    }
    if (next.some((r) => !r.folder && !r.seen && !r.flagged)) {
      error = t("Escolha o que a regra faz.");
      return false;
    }
    busy = true;
    error = "";
    try {
      if (dirty) await api.setMailRules(service.id, next);
      saved = JSON.stringify(next);
      if (close) onclose();
      return true;
    } catch (err) {
      error = errorMessage(err);
      return false;
    } finally {
      busy = false;
    }
  }

  async function apply() {
    asking = false;
    if (busy) return;
    busy = true;
    error = "";
    let run: MailRuleRun | undefined;
    try {
      run = await api.mailApplyRules(service);
      if (run.failed.length) {
        error = t("Estas pastas não receberam e-mails: {pastas}. Confira se elas ainda existem.", { pastas: run.failed.join(", ") });
      } else if (run.unmarked) {
        error = t("O servidor recusou marcar alguns e-mails. Eles ficaram na Caixa de Entrada.");
      } else {
        ontoast(
          run.moved || run.marked
            ? t("Regras aplicadas: {movidas} movidas, {marcadas} marcadas.", { movidas: run.moved, marcadas: run.marked })
            : t("Nenhum e-mail da Caixa de Entrada combina com as regras."),
        );
        onclose();
      }
    } catch (err) {
      error = errorMessage(err);
    } finally {
      busy = false;
      // Também na falha: parte pode já ter mudado de pasta.
      onapplied(run);
    }
  }
</script>

<Modal {onclose} label={t("Regras em {conta}", { conta: service.name })} width={620}>
  <h2>{t("Regras para e-mails novos")}</h2>
  <p class="hint">
    {t("Vale a primeira regra que combinar, de cima para baixo. Elas só funcionam com o Papeo aberto e nunca excluem nada.")}
  </p>
  {#if rows.length}
    <ol bind:this={list}>
      {#each rows as r, i (r.n)}
        {@const name = t("Regra {n}", { n: i + 1 })}
        <li class:off={!r.enabled} aria-label={name}>
          <div class="top">
            <label class="check"><input type="checkbox" bind:checked={r.enabled} /> <strong>{name}</strong></label>
            <button class="icon-btn ghost" disabled={i === 0} onclick={() => move(i, -1)} aria-label={t("Subir a {nome}", { nome: name })} title={t("Subir")}><ArrowUp size={15} /></button>
            <button class="icon-btn ghost" disabled={i === rows.length - 1} onclick={() => move(i, 1)} aria-label={t("Descer a {nome}", { nome: name })} title={t("Descer")}><ArrowDown size={15} /></button>
            <button class="icon-btn ghost" onclick={() => rows.splice(i, 1)} aria-label={t("Remover a {nome}", { nome: name })} title={t("Remover")}><Trash2 size={15} /></button>
          </div>
          <div class="grid">
            <label>{t("De")}<input class="input" bind:value={r.from} maxlength="200" placeholder={t("nome@exemplo.com ou @exemplo.com")} autocapitalize="off" spellcheck="false" /></label>
            <label>{t("Para ou Cc")}<input class="input" bind:value={r.to} maxlength="200" autocapitalize="off" spellcheck="false" /></label>
            <label>{t("Assunto contém")}<input class="input" bind:value={r.subject} maxlength="200" /></label>
            <label>{t("Mover para")}
              <select class="input" bind:value={r.folder}>
                <option value="">{t("Não mover")}</option>
                {#each targets as f (f.path)}<option value={f.path}>{folderName(f)}</option>{/each}
                {#if r.folder && !targets.some((f) => f.path === r.folder)}<option value={r.folder}>{t("{pasta} (não encontrada)", { pasta: r.folder })}</option>{/if}
              </select>
            </label>
          </div>
          <div class="marks">
            <label class="check"><input type="checkbox" bind:checked={r.seen} /> {t("Marcar como lida")}</label>
            <label class="check"><input type="checkbox" bind:checked={r.flagged} /> {t("Marcar com estrela")}</label>
          </div>
        </li>
      {/each}
    </ol>
  {:else}
    <p class="none">{t("Nenhuma regra ainda. Exemplo: o que vier de @loja.com vai para a pasta Compras.")}</p>
  {/if}
  <button class="btn" onclick={add} disabled={busy || rows.length >= MAX}><Plus size={15} /> {t("Nova regra")}</button>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <div class="actions">
    <button
      class="btn apply"
      disabled={busy || offline || !rows.some((r) => r.enabled)}
      onclick={async () => {
        if (await save(false)) asking = true;
      }}>{t("Aplicar aos que já chegaram…")}</button
    >
    <button class="btn" onclick={onclose} disabled={busy}>{t("Cancelar")}</button>
    <button class="btn btn-primary" onclick={() => save(true)} disabled={busy}>{t("Salvar")}</button>
  </div>
</Modal>

{#if asking}
  <ConfirmDialog
    title={t("Aplicar as regras agora?")}
    message={t("As regras foram salvas. Todos os e-mails da Caixa de Entrada que combinarem serão movidos ou marcados no servidor.")}
    confirmLabel={t("Aplicar agora")}
    danger={false}
    onclose={() => (asking = false)}
    onconfirm={apply}
  />
{/if}

<style>
  h2 {
    margin: 0 0 6px;
    font-size: 18px;
    font-weight: 600;
  }
  .hint,
  .none {
    margin: 0 0 12px;
    color: var(--text-muted);
    font-size: 13px;
    line-height: 1.45;
  }
  ol {
    list-style: none;
    margin: 0 0 12px;
    padding: 0;
    display: grid;
    gap: 10px;
  }
  li {
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg-subtle);
  }
  li.off .grid,
  li.off .marks {
    opacity: 0.6;
  }
  .top,
  .marks,
  .check {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .top .check {
    flex: 1;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
    gap: 8px;
    margin: 8px 0;
  }
  .grid label {
    display: grid;
    gap: 3px;
    min-width: 0;
    color: var(--text-muted);
    font-size: 12px;
  }
  .grid .input {
    width: 100%;
    min-width: 0;
    box-sizing: border-box;
  }
  .marks {
    flex-wrap: wrap;
    gap: 6px 16px;
    font-size: 13px;
  }
  .error {
    margin: 10px 0 0;
    color: var(--danger);
    font-size: 13px;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 16px;
  }
  .apply {
    margin-right: auto;
  }
</style>
