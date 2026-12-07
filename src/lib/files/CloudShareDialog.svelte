<script lang="ts">
  // Links públicos de um arquivo ou pasta do Nextcloud (spec 51, R25–R26):
  // criar com senha, validade e permissão opcionais (as que o servidor
  // exige viram obrigatórias), copiar, ver e apagar os que já existem.
  // Com `oninsert`, o link criado ou escolhido vai para o texto do e-mail.
  import { Copy, Link2, Trash2 } from "@lucide/svelte";
  import { onMount, tick } from "svelte";
  import { api, errorMessage, type CloudEntry, type CloudShare, type CloudSharePolicy } from "../api";
  import { t } from "../i18n.svelte";
  import Modal from "../Modal.svelte";

  let {
    id,
    entry,
    onclose,
    onnotice,
    oninsert,
  }: {
    id: string;
    entry: CloudEntry;
    onclose: () => void;
    onnotice: (text: string) => void;
    /** Inserir o link (no e-mail); sem isto, só copiar. */
    oninsert?: (url: string) => void;
  } = $props();

  let policy = $state<CloudSharePolicy | null>(null);
  let shares = $state<CloudShare[]>([]);
  let loading = $state(true);
  let error = $state("");
  let password = $state("");
  let expire = $state("");
  let edit = $state(false);
  let busy = $state(false);

  /** `AAAA-MM-DD` na data local. */
  const ymd = (d: Date) =>
    `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  const today = () => ymd(new Date());
  const maxDate = $derived.by(() => {
    if (!policy?.expireDays) return undefined;
    const d = new Date();
    d.setDate(d.getDate() + policy.expireDays);
    return ymd(d);
  });

  onMount(async () => {
    try {
      const [p, list] = await Promise.all([api.cloudSharePolicy(id), api.cloudShareList(id, entry.path)]);
      policy = p;
      shares = list;
      if (p.expireRequired && maxDate) expire = maxDate;
    } catch (err) {
      error = errorMessage(err);
    } finally {
      loading = false;
    }
  });

  const missing = $derived(
    !!policy && ((policy.passwordRequired && !password) || (policy.expireRequired && !expire)),
  );

  async function create(ev: SubmitEvent) {
    ev.preventDefault();
    if (busy || missing) return;
    busy = true;
    error = "";
    try {
      const share = await api.cloudShareCreate(id, entry.path, password || null, expire || null, edit);
      shares = [share, ...shares];
      password = "";
      if (oninsert) await insert(share.url);
      else await copy(share.url);
    } catch (err) {
      error = errorMessage(err);
    } finally {
      busy = false;
    }
  }

  /** Fecha antes: com o diálogo aberto, o resto da página não recebe foco. */
  async function insert(url: string) {
    const run = oninsert;
    onclose();
    await tick();
    run?.(url);
  }

  async function copy(url: string) {
    try {
      await navigator.clipboard.writeText(url);
      onnotice(t("Link copiado."));
    } catch {
      onnotice(url);
    }
  }

  async function remove(share: CloudShare) {
    try {
      await api.cloudShareDelete(id, share.id);
      shares = shares.filter((s) => s.id !== share.id);
    } catch (err) {
      error = errorMessage(err);
    }
  }
</script>

<Modal {onclose} label={t("Link público de {nome}", { nome: entry.name })} width={460}>
  <h2>{t("Link público de {nome}", { nome: entry.name })}</h2>
  {#if loading}
    <p class="muted">{t("Carregando…")}</p>
  {:else if policy && !policy.enabled}
    <p class="muted">{t("O Nextcloud não permite links públicos.")}</p>
  {:else if policy}
    <form onsubmit={create}>
      <label>
        <span>{policy.passwordRequired ? t("Senha (o Nextcloud exige)") : t("Senha (opcional)")}</span>
        <input type="password" bind:value={password} autocomplete="new-password" maxlength="200" required={policy.passwordRequired} />
      </label>
      <label>
        <span>{policy.expireRequired ? t("Validade (o Nextcloud exige)") : t("Validade (opcional)")}</span>
        <input type="date" bind:value={expire} min={today()} max={maxDate} required={policy.expireRequired} />
      </label>
      <label>
        <span>{t("Quem tem o link pode")}</span>
        <select bind:value={edit}>
          <option value={false}>{t("Só ver")}</option>
          <option value={true}>{entry.dir ? t("Ver, enviar e editar") : t("Ver e editar")}</option>
        </select>
      </label>
      <div class="actions">
        <button type="button" class="btn" onclick={onclose}>{t("Fechar")}</button>
        <button type="submit" class="btn btn-primary" disabled={busy || missing}>
          <Link2 size={15} /> {oninsert ? t("Criar e inserir o link") : t("Criar e copiar o link")}
        </button>
      </div>
    </form>
  {/if}
  {#if error}<p class="bad" role="alert">{error}</p>{/if}
  {#if shares.length}
    <h3>{t("Links que já existem")}</h3>
    <ul>
      {#each shares as s (s.id)}
        <li>
          <span class="url" title={s.url}>{s.url}</span>
          <span class="meta">
            {[s.password ? t("com senha") : "", s.expiration ? t("até {data}", { data: s.expiration }) : "", s.edit ? t("pode editar") : ""]
              .filter(Boolean)
              .join(" · ")}
          </span>
          {#if oninsert}
            <button class="btn small" onclick={() => void insert(s.url)}>{t("Inserir")}</button>
          {/if}
          <button class="icon-btn ghost" onclick={() => copy(s.url)} aria-label={t("Copiar o link")} title={t("Copiar o link")}><Copy size={15} /></button>
          <button class="icon-btn ghost" onclick={() => remove(s)} aria-label={t("Apagar o link")} title={t("Apagar o link")}><Trash2 size={15} /></button>
        </li>
      {/each}
    </ul>
  {/if}
</Modal>

<style>
  h2 {
    margin: 0 0 12px;
    font-size: 18px;
    font-weight: 600;
  }
  h3 {
    margin: 18px 0 6px;
    font-size: 14px;
    font-weight: 600;
  }
  form {
    display: grid;
    gap: 10px;
  }
  label {
    display: grid;
    gap: 4px;
    font-size: 13px;
    color: var(--text-muted);
  }
  input,
  select {
    padding: 7px 9px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-input, var(--bg));
    color: var(--text);
    font: inherit;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 6px;
  }
  .actions .btn-primary {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto auto;
    align-items: center;
    gap: 2px 6px;
    padding: 4px 0;
    font-size: 13px;
  }
  .url {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    grid-column: 1;
    grid-row: 2;
    font-size: 11.5px;
    color: var(--text-muted);
  }
  .btn.small {
    padding: 2px 10px;
    font-size: 12.5px;
  }
  .muted {
    color: var(--text-muted);
  }
  .bad {
    color: var(--danger);
    font-size: 13px;
  }
</style>
