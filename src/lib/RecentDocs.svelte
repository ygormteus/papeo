<script lang="ts">
  // Lista de documentos recentes (spec 35 R30): na tela Documentos e no
  // cartão do Início. Lê ao montar e a cada aviso `papeo://docs`.
  import { onMount } from "svelte";
  import { FilePen, FileSpreadsheet, FileText, FolderSearch, X } from "@lucide/svelte";
  import { api, onDocs, sheetApi, type RecentDoc } from "./api";
  import { locale, t } from "./i18n.svelte";
  import { sheetError } from "./sheet/errors";

  let {
    limit = 20,
    onfail,
    onchange,
  }: {
    limit?: number;
    /** Erro já traduzido para mostrar. */
    onfail: (message: string) => void;
    /** Quantos há (o cartão do Início some com a lista vazia). */
    onchange?: (count: number) => void;
  } = $props();

  let docs = $state<RecentDoc[]>([]);

  async function load() {
    try {
      docs = await api.recentDocs();
    } catch {
      docs = [];
    }
    onchange?.(docs.length);
  }

  onMount(() => {
    void load();
    const off = onDocs(() => void load());
    return () => void off.then((fn) => fn());
  });

  const when = (at: number) => {
    const d = new Date(at * 1000);
    const today = new Date();
    const same = d.toDateString() === today.toDateString();
    return same
      ? d.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" })
      : d.toLocaleDateString(locale(), { day: "2-digit", month: "short", year: d.getFullYear() === today.getFullYear() ? undefined : "numeric" });
  };

  const fail = (e: unknown) => onfail(sheetError(e));

  function open(doc: RecentDoc) {
    if (!doc.exists) return;
    const opener = doc.kind === "pdf" ? sheetApi.openPdf : doc.kind === "docx" ? sheetApi.openDoc : sheetApi.openSheet;
    opener(doc.path).catch(fail);
  }
</script>

{#if docs.length}
  <ul class="docs">
    {#each docs.slice(0, limit) as doc (doc.path)}
      <li class:missing={!doc.exists}>
        <button class="open" onclick={() => open(doc)} disabled={!doc.exists} title={doc.path}>
          {#if doc.kind === "pdf"}<FileText size={18} />{:else if doc.kind === "docx"}<FilePen size={18} />{:else}<FileSpreadsheet size={18} />{/if}
          <span class="text">
            <span class="name">{doc.name}</span>
            <span class="dir">{doc.exists ? doc.dir : t("Não encontrado: {pasta}", { pasta: doc.dir })}</span>
          </span>
          <span class="when">{when(doc.at)}</span>
        </button>
        {#if doc.exists}
          <button class="icon-btn" onclick={() => api.revealDoc(doc.path).catch((e) => onfail(String(e)))} title={t("Mostrar na pasta")} aria-label={t("Mostrar {nome} na pasta", { nome: doc.name })}>
            <FolderSearch size={16} />
          </button>
        {/if}
        <button class="icon-btn" onclick={() => api.forgetDoc(doc.path).catch((e) => onfail(String(e)))} title={t("Remover da lista")} aria-label={t("Remover {nome} da lista", { nome: doc.name })}>
          <X size={16} />
        </button>
      </li>
    {/each}
  </ul>
{/if}

<style>
  .docs {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  li {
    display: flex;
    align-items: center;
    gap: 4px;
    border-top: 1px solid var(--border);
  }

  li:first-child {
    border-top: 0;
  }

  .open {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 8px;
    border: 0;
    border-radius: 8px;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .open:hover:not(:disabled) {
    background: var(--bg-hover);
  }

  .open:focus-visible,
  .icon-btn:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .open:disabled {
    cursor: default;
  }

  .missing .open {
    opacity: 0.55;
  }

  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .name,
  .dir {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .dir,
  .when {
    color: var(--text-muted);
    font-size: 12px;
  }

  .when {
    flex-shrink: 0;
  }

  .icon-btn {
    flex-shrink: 0;
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--text-muted);
    cursor: pointer;
  }

  .icon-btn:hover {
    background: var(--bg-hover);
    color: var(--text);
  }
</style>
