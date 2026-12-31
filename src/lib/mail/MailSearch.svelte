<script lang="ts">
  // Filtros da pesquisa e procura nas outras pastas (spec 66).
  import { FolderSearch, LoaderCircle, Search } from "@lucide/svelte";
  import { t } from "../i18n.svelte";
  import { api, type MailFilter, type MailFolder, type MailSearchTerms, type ServiceView } from "../api";
  import { folderName } from "./folders";

  let {
    service,
    folders,
    folder,
    query,
    filter,
    offline,
    terms = $bindable(),
    onsearch,
    onclear,
    onfolder,
  }: {
    service: ServiceView;
    folders: MailFolder[];
    folder: string;
    /** Texto da caixa de busca. */
    query: string;
    filter: MailFilter;
    offline: boolean;
    terms: MailSearchTerms;
    onsearch: () => void;
    onclear: () => void;
    /** Abre a mesma busca em outra pasta. */
    onfolder: (path: string) => void;
  } = $props();

  /** Teto da procura em todas as pastas (R4). */
  const LIMIT_MS = 60_000;

  const reversed = $derived(!!terms.since && !!terms.until && terms.since > terms.until);
  const empty = $derived(!query.trim() && !Object.values(terms).some((v) => v.trim()));
  const others = $derived(folders.filter((f) => f.path !== folder));

  let seq = 0;
  let busy = $state(false);
  let done = $state(0);
  let asked = $state(false);
  let missed = $state(0);
  let found = $state<{ path: string; n: number }[]>([]);

  // Mudou a pergunta: a resposta anterior não vale mais.
  const question = $derived(JSON.stringify([service.id, query.trim(), filter, terms]));
  $effect(() => {
    void question;
    return stop;
  });
  function stop() {
    seq++;
    busy = asked = false;
    found = [];
  }

  async function everywhere() {
    if (busy || empty || reversed) return;
    const mine = ++seq;
    const list = others;
    const until = Date.now() + LIMIT_MS;
    busy = asked = true;
    done = missed = 0;
    found = [];
    // Uma pasta por vez: a conexão atende um pedido de cada vez.
    for (const f of list) {
      if (Date.now() > until) {
        missed += list.length - done;
        break;
      }
      const n = await api.mailSearchFolder(service, f.path, query.trim(), filter, $state.snapshot(terms)).catch(() => null);
      if (mine !== seq) return;
      done++;
      if (n === null) missed++;
      else if (n) found.push({ path: f.path, n });
    }
    busy = false;
  }
</script>

<form
  class="advanced"
  aria-label={t("Filtros da busca")}
  onsubmit={(e) => {
    e.preventDefault();
    if (!reversed) onsearch();
  }}
>
  <label>{t("De")}<input class="input" bind:value={terms.from} maxlength="200" autocapitalize="off" spellcheck="false" /></label>
  <label>{t("Para ou Cc")}<input class="input" bind:value={terms.to} maxlength="200" autocapitalize="off" spellcheck="false" /></label>
  <label class="wide">{t("Assunto")}<input class="input" bind:value={terms.subject} maxlength="200" /></label>
  <label>{t("Desde")}<input class="input" type="date" bind:value={terms.since} max={terms.until || undefined} /></label>
  <label>{t("Até")}<input class="input" type="date" bind:value={terms.until} min={terms.since || undefined} /></label>
  {#if reversed}<p class="wide error" role="alert">{t("A data inicial vem depois da final.")}</p>{/if}
  <div class="wide actions">
    <button class="btn btn-primary" disabled={offline || reversed}><Search size={14} /> {t("Buscar")}</button>
    <button type="button" class="btn" onclick={onclear}>{t("Limpar")}</button>
    {#if others.length}
      <button type="button" class="btn" disabled={offline || busy || empty || reversed} onclick={everywhere}>
        {#if busy}<LoaderCircle size={14} class="spin" />{:else}<FolderSearch size={14} />{/if}
        {t("Procurar em outras pastas")}
      </button>
    {/if}
  </div>
  {#if asked}
    <div class="wide found" role="status">
      {#if busy}
        <span>{t("Procurando: {n} de {total} pastas.", { n: done, total: others.length })}</span>
      {:else if !found.length}
        <span>{t("Nada encontrado nas outras pastas.")}</span>
      {/if}
      {#each found as f (f.path)}
        {@const box = folders.find((x) => x.path === f.path)}
        <button type="button" class="chip" onclick={() => onfolder(f.path)}>{box ? folderName(box) : f.path} ({f.n})</button>
      {/each}
      {#if !busy && missed}
        <span class="error">{missed === 1 ? t("Uma pasta não respondeu.") : t("{n} pastas não responderam.", { n: missed })}</span>
      {/if}
    </div>
  {/if}
</form>

<style>
  .advanced {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
    padding: 10px 12px;
    border-bottom: 1px solid var(--border);
    background: var(--bg-subtle);
  }
  label {
    display: grid;
    gap: 3px;
    font-size: 12px;
    color: var(--text-muted);
  }
  .input {
    width: 100%;
    min-width: 0;
    box-sizing: border-box;
  }
  .wide {
    grid-column: 1 / -1;
  }
  .actions,
  .found {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .chip {
    padding: 3px 10px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    cursor: pointer;
  }
  .chip:hover {
    background: var(--bg-hover);
  }
  .error {
    margin: 0;
    font-size: 12.5px;
    color: var(--danger);
  }
</style>
