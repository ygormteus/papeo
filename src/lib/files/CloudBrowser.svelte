<script module lang="ts">
  /** Última pasta de cada conta enquanto o app está aberto (R5). */
  const lastPath = new Map<string, string>();
  /** Miniaturas (`data:`) só na memória, por conta e arquivo, com teto
   *  (as mais antigas saem). Falhas não ficam: tentam de novo depois. */
  const thumbs = new Map<string, string>();
  const THUMBS_MAX = 300;
  function keepThumb(key: string, data: string) {
    thumbs.delete(key);
    thumbs.set(key, data);
    while (thumbs.size > THUMBS_MAX) thumbs.delete(thumbs.keys().next().value!);
  }
</script>

<script lang="ts">
  // Navegador dos arquivos do Nextcloud (spec 51, etapa 1): pastas,
  // favoritos, compartilhados comigo, busca, abrir e baixar. Usado na aba
  // "Arquivos" do leitor do Nextcloud e em Documentos > Abrir do Nextcloud.
  import {
    ArrowLeft,
    ChevronRight,
    Download,
    File,
    FileSpreadsheet,
    FileText,
    Folder,
    FolderLock,
    FolderOpen,
    Globe,
    Image,
    LoaderCircle,
    RefreshCw,
    Search,
    Share2,
    Star,
    X,
  } from "@lucide/svelte";
  import { api, errorMessage, isMac, type CloudEntry, type CloudOpened } from "../api";
  import { t } from "../i18n.svelte";
  import { size, when } from "../mail/format";

  let {
    id,
    server = "",
    backLabel = "",
    onback,
    onopened,
    onnotice,
    openUrl,
    revealSaved,
  }: {
    id: string;
    /** Endereço do Nextcloud: oferece "Abrir no site" (R30). */
    server?: string;
    /** Botão de voltar no alto (ex.: às conversas do Talk). */
    backLabel?: string;
    onback?: () => void;
    /** Arquivo aberto (para fechar um seletor, por exemplo). */
    onopened?: (how: CloudOpened, entry: CloudEntry) => void;
    /** Aviso curto para a pessoa (salvo, erro de uma ação). */
    onnotice: (text: string, action?: { label: string; run: () => void }) => void;
    /** Abre um endereço no navegador (sem ele, nada de "Abrir no site"). */
    openUrl?: (url: string) => void;
    /** Mostra um arquivo salvo em Downloads na pasta dele. */
    revealSaved?: (path: string) => void;
  } = $props();

  type View = "folder" | "favorites" | "shared" | "search";
  type Sort = "name" | "modified" | "size";

  let view = $state<View>("folder");
  // svelte-ignore state_referenced_locally
  let path = $state(lastPath.get(id) ?? "");
  let entries = $state<CloudEntry[]>([]);
  let synced = $state(false);
  let truncated = $state(false);
  let loading = $state(false);
  let error = $state("");
  let query = $state("");
  let sort = $state<Sort>("name");
  let desc = $state(false);
  let busy = $state<string | null>(null);
  let shownThumbs = $state<Record<string, string>>({});
  /** Pedido mais recente: respostas antigas (troca rápida de pasta) são descartadas. */
  let seq = 0;
  let searchTimer: ReturnType<typeof setTimeout> | undefined;

  const revealLabel = isMac ? t("Mostrar no Finder") : t("Mostrar no Explorer");

  async function load(next: View = view, nextPath = path) {
    // Uma busca agendada não passa por cima da aba escolhida depois.
    if (next !== "search") clearTimeout(searchTimer);
    const n = ++seq;
    loading = true;
    error = "";
    try {
      let list: CloudEntry[];
      let isSynced = false;
      let isTruncated = false;
      if (next === "folder") {
        const listing = await api.cloudList(id, nextPath);
        list = listing.entries;
        isSynced = listing.synced;
        isTruncated = listing.truncated;
      } else if (next === "favorites") list = await api.cloudFavorites(id);
      else if (next === "shared") list = await api.cloudShared(id);
      else list = query.trim() ? await api.cloudSearch(id, query) : [];
      if (n !== seq) return;
      view = next;
      path = nextPath;
      if (next === "folder") lastPath.set(id, nextPath);
      entries = list;
      synced = isSynced;
      truncated = isTruncated;
    } catch (err) {
      // Sem rede (R31): a lista que estava na tela fica.
      if (n === seq) error = errorMessage(err);
    } finally {
      if (n === seq) loading = false;
    }
  }

  $effect(() => {
    void id;
    void load("folder", lastPath.get(id) ?? "");
  });

  const crumbs = $derived(
    path
      ? path.split("/").map((name, i, all) => ({ name, path: all.slice(0, i + 1).join("/") }))
      : [],
  );

  const sorted = $derived.by(() => {
    const list = [...entries];
    const dirFirst = (a: CloudEntry, b: CloudEntry) => Number(b.dir) - Number(a.dir);
    const by = {
      name: (a: CloudEntry, b: CloudEntry) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" }),
      modified: (a: CloudEntry, b: CloudEntry) => a.modified - b.modified,
      size: (a: CloudEntry, b: CloudEntry) => a.size - b.size,
    }[sort];
    // Pastas sempre antes (R4); a direção vale dentro de cada grupo.
    return list.sort((a, b) => dirFirst(a, b) || (desc ? -by(a, b) : by(a, b)));
  });

  function setSort(next: Sort) {
    if (sort === next) desc = !desc;
    else {
      sort = next;
      desc = next !== "name";
    }
  }

  function showSite(entry?: CloudEntry) {
    if (!server || !openUrl) return;
    const dir = entry ? (entry.dir ? entry.path : entry.path.split("/").slice(0, -1).join("/")) : path;
    openUrl(`${server}/index.php/apps/files/?dir=${encodeURIComponent("/" + dir)}`);
  }

  function encryptedNotice(entry: CloudEntry) {
    onnotice(
      t("Esta pasta tem criptografia de ponta a ponta e só abre no site ou no app do Nextcloud."),
      server && openUrl ? { label: t("Abrir no site"), run: () => showSite(entry) } : undefined,
    );
  }

  async function activate(entry: CloudEntry) {
    if (entry.encrypted) return encryptedNotice(entry);
    if (entry.dir) {
      query = "";
      return load("folder", entry.path);
    }
    if (busy) return;
    busy = entry.path;
    try {
      const how = await api.cloudOpen(id, entry.path);
      if (how.how === "saved") {
        saved(entry.name, how.path);
      }
      onopened?.(how, entry);
    } catch (err) {
      onnotice(errorMessage(err));
    } finally {
      busy = null;
    }
  }

  function saved(name: string, file: string) {
    onnotice(
      t("{nome} foi salvo em Downloads.", { nome: name }),
      revealSaved ? { label: t("Mostrar na pasta"), run: () => revealSaved(file) } : undefined,
    );
  }

  async function download(entry: CloudEntry) {
    if (busy) return;
    busy = entry.path;
    try {
      saved(entry.name, await api.cloudDownload(id, entry.path));
    } catch (err) {
      onnotice(errorMessage(err));
    } finally {
      busy = null;
    }
  }

  async function reveal(entry: CloudEntry) {
    try {
      await api.cloudReveal(id, entry.path);
    } catch (err) {
      onnotice(errorMessage(err));
    }
  }

  function onSearch() {
    clearTimeout(searchTimer);
    if (!query.trim()) {
      if (view === "search") void load("folder", path);
      return;
    }
    searchTimer = setTimeout(() => void load("search"), 350);
  }

  /** Miniatura carregada só quando a linha aparece na tela. */
  function thumb(node: HTMLElement, entry: CloudEntry) {
    const key = `${id}\u0000${entry.fileId}`;
    if (!entry.hasPreview || !entry.fileId) return;
    const hit = thumbs.get(key);
    if (hit) {
      shownThumbs[key] = hit;
      return;
    }
    const io = new IntersectionObserver((seen) => {
      if (!seen.some((s) => s.isIntersecting)) return;
      io.disconnect();
      api
        .cloudThumb(id, entry.fileId)
        .then((data) => {
          if (!data) return;
          keepThumb(key, data);
          shownThumbs[key] = data;
        })
        .catch(() => {});
    });
    io.observe(node);
    return { destroy: () => io.disconnect() };
  }

  function kindIcon(e: CloudEntry) {
    if (e.dir) return e.encrypted ? FolderLock : Folder;
    const ext = e.name.split(".").pop()?.toLowerCase() ?? "";
    if (["xlsx", "xls", "csv", "ods"].includes(ext)) return FileSpreadsheet;
    if (["pdf", "docx", "doc", "odt", "txt", "md"].includes(ext)) return FileText;
    if (["jpg", "jpeg", "png", "gif", "webp", "heic", "svg"].includes(ext)) return Image;
    return File;
  }

  const folderOf = (e: CloudEntry) => {
    const dir = e.path.split("/").slice(0, -1).join("/");
    return dir ? dir : t("Início");
  };
</script>

<div class="browser">
  <div class="bar">
    {#if onback}
      <button class="icon-btn ghost" onclick={onback} aria-label={backLabel || t("Voltar")} title={backLabel || t("Voltar")}>
        <ArrowLeft size={17} />
      </button>
    {/if}
    <div class="tabs" role="tablist" aria-label={t("Arquivos do Nextcloud")}>
      <button role="tab" aria-selected={view === "folder" || view === "search"} class:on={view === "folder" || view === "search"} onclick={() => { query = ""; void load("folder", path); }}>
        <FolderOpen size={14} /> {t("Pastas")}
      </button>
      <button role="tab" aria-selected={view === "favorites"} class:on={view === "favorites"} onclick={() => { query = ""; void load("favorites"); }}>
        <Star size={14} /> {t("Favoritos")}
      </button>
      <button role="tab" aria-selected={view === "shared"} class:on={view === "shared"} onclick={() => { query = ""; void load("shared"); }}>
        <Share2 size={14} /> {t("Compartilhados comigo")}
      </button>
    </div>
    <div class="search">
      <Search size={14} />
      <input bind:value={query} oninput={onSearch} placeholder={t("Buscar em todos os arquivos")} aria-label={t("Buscar em todos os arquivos")} />
      {#if query}<button class="icon-btn ghost" onclick={() => { query = ""; onSearch(); }} aria-label={t("Limpar a busca")}><X size={13} /></button>{/if}
    </div>
    <button class="icon-btn ghost" onclick={() => load()} aria-label={t("Atualizar")} title={t("Atualizar")}>
      <RefreshCw size={15} class={loading ? "spin" : ""} />
    </button>
  </div>

  {#if view === "folder"}
    <nav class="crumbs" aria-label={t("Caminho")}>
      <button onclick={() => load("folder", "")} aria-current={path === "" ? "page" : undefined}>{t("Início")}</button>
      {#each crumbs as c (c.path)}
        <ChevronRight size={13} />
        <button onclick={() => load("folder", c.path)} aria-current={c.path === path ? "page" : undefined}>{c.name}</button>
      {/each}
      {#if synced}<span class="synced" title={t("Esta pasta também está no computador, pelo app do Nextcloud.")}>{t("No computador")}</span>{/if}
      {#if server && openUrl}<button class="link-btn site" onclick={() => showSite()}><Globe size={13} /> {t("Abrir no site")}</button>{/if}
    </nav>
  {:else if view === "search"}
    <p class="crumbs muted">{t("Resultados da busca no Nextcloud")}</p>
  {/if}

  {#if truncated && view === "folder"}
    <p class="crumbs muted">{t("Esta pasta tem itens demais; o Papeo mostra os primeiros 5000. Use a busca ou o site para o resto.")}</p>
  {/if}

  {#if error}
    <div class="error-bar" role="alert">
      {error}
      <button class="btn" onclick={() => load()}>{t("Tentar de novo")}</button>
    </div>
  {/if}

  <div class="table" role="table" aria-label={t("Arquivos")} aria-busy={loading}>
    <div class="row head" role="row">
      <button role="columnheader" class="col-name" onclick={() => setSort("name")} aria-sort={sort === "name" ? (desc ? "descending" : "ascending") : "none"}>{t("Nome")}</button>
      <button role="columnheader" class="col-size" onclick={() => setSort("size")} aria-sort={sort === "size" ? (desc ? "descending" : "ascending") : "none"}>{t("Tamanho")}</button>
      <button role="columnheader" class="col-date" onclick={() => setSort("modified")} aria-sort={sort === "modified" ? (desc ? "descending" : "ascending") : "none"}>{t("Modificado")}</button>
      <span class="col-actions" role="columnheader"><span class="sr">{t("Ações")}</span></span>
    </div>
    {#if !sorted.length && !loading && !error}
      <p class="empty">
        {view === "search" ? (query.trim() ? t("Nada encontrado.") : t("Digite para buscar.")) : view === "favorites" ? t("Nenhum favorito.") : view === "shared" ? t("Nada compartilhado com você.") : t("Pasta vazia.")}
      </p>
    {/if}
    {#each sorted as e (e.path)}
      {@const Icon = kindIcon(e)}
      {@const key = `${id}\u0000${e.fileId}`}
      <div class="row" role="row">
        <button class="col-name item" role="cell" onclick={() => activate(e)} disabled={busy === e.path} title={e.name}>
          <span class="icon" use:thumb={e}>
            {#if busy === e.path}<LoaderCircle size={18} class="spin" />
            {:else if shownThumbs[key]}<img src={shownThumbs[key]} alt="" />
            {:else}<Icon size={18} />{/if}
          </span>
          <span class="text">
            <span class="name">{e.name}</span>
            {#if view !== "folder"}<span class="where">{folderOf(e)}</span>{/if}
          </span>
          {#if e.favorite}<Star size={12} class="mark fav" aria-label={t("Favorito")} />{/if}
          {#if e.shared}<Share2 size={12} class="mark" aria-label={t("Compartilhado")} />{/if}
        </button>
        <span class="col-size" role="cell">{e.dir ? "" : size(e.size)}</span>
        <span class="col-date" role="cell">{when(e.modified)}</span>
        <span class="col-actions" role="cell">
          {#if !e.dir}
            <button class="icon-btn ghost" onclick={() => download(e)} disabled={!!busy} aria-label={t("Baixar {nome}", { nome: e.name })} title={t("Baixar")}><Download size={15} /></button>
          {/if}
          {#if synced && view === "folder"}
            <button class="icon-btn ghost" onclick={() => reveal(e)} aria-label={`${revealLabel}: ${e.name}`} title={revealLabel}><FolderOpen size={15} /></button>
          {/if}
        </span>
      </div>
    {/each}
  </div>
</div>

<style>
  .browser {
    display: flex;
    flex-direction: column;
    min-height: 0;
    height: 100%;
    background: var(--bg);
    color: var(--text);
  }
  .bar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    padding: 10px 12px;
    border-bottom: 1px solid var(--border);
  }
  .tabs {
    display: flex;
    gap: 2px;
    flex-wrap: wrap;
  }
  .tabs button {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: 0;
    background: transparent;
    color: var(--text-muted);
    padding: 6px 10px;
    border-radius: 7px;
    font: inherit;
    font-size: 13px;
    cursor: pointer;
  }
  .tabs button:hover {
    background: var(--hover, rgba(127, 127, 127, 0.12));
  }
  .tabs button.on {
    background: var(--accent-soft, rgba(37, 99, 235, 0.12));
    color: var(--text);
    font-weight: 600;
  }
  .search {
    flex: 1 1 180px;
    min-width: 140px;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 8px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-input, var(--bg));
    color: var(--text-muted);
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    background: transparent;
    color: var(--text);
    padding: 6px 0;
    font: inherit;
    font-size: 13px;
    outline: none;
  }
  .search:focus-within {
    border-color: var(--accent);
  }
  .crumbs {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 2px;
    padding: 8px 12px;
    font-size: 13px;
    color: var(--text-muted);
  }
  .crumbs button:not(.link-btn) {
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    padding: 2px 6px;
    border-radius: 5px;
    cursor: pointer;
    max-width: 220px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .crumbs button:hover {
    background: var(--hover, rgba(127, 127, 127, 0.12));
  }
  .crumbs button[aria-current="page"] {
    color: var(--text);
    font-weight: 600;
  }
  .link-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: 0;
    padding: 2px 4px;
    background: none;
    color: var(--accent);
    font: inherit;
    font-size: 13px;
    cursor: pointer;
  }
  .link-btn:hover {
    text-decoration: underline;
  }
  .synced {
    margin-left: 8px;
    font-size: 11px;
    padding: 1px 7px;
    border-radius: 99px;
    background: var(--accent-soft, rgba(37, 99, 235, 0.12));
    color: var(--text);
  }
  .crumbs .site {
    margin-left: auto;
  }
  .muted {
    color: var(--text-muted);
  }
  .error-bar {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 0 12px 8px;
    padding: 8px 10px;
    border-radius: 8px;
    color: var(--danger);
    background: color-mix(in srgb, var(--danger) 10%, transparent);
    font-size: 13px;
  }
  .error-bar .btn {
    margin-left: auto;
  }
  .table {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 0 6px 12px;
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 90px 110px 76px;
    align-items: center;
    gap: 8px;
    padding: 0 6px;
    border-radius: 8px;
  }
  .row:not(.head):hover,
  .row:not(.head):focus-within {
    background: var(--hover, rgba(127, 127, 127, 0.08));
  }
  .row.head {
    position: sticky;
    top: 0;
    z-index: 1;
    background: var(--bg);
    border-bottom: 1px solid var(--border);
    border-radius: 0;
  }
  .row.head button {
    border: 0;
    background: transparent;
    color: var(--text-muted);
    font: inherit;
    font-size: 12px;
    text-align: left;
    padding: 8px 0;
    cursor: pointer;
  }
  .row.head button[aria-sort="ascending"]::after {
    content: " ↑";
  }
  .row.head button[aria-sort="descending"]::after {
    content: " ↓";
  }
  .item {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    border: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
    text-align: left;
    padding: 6px 0;
    cursor: pointer;
  }
  .item:disabled {
    cursor: progress;
  }
  .icon {
    flex: none;
    width: 32px;
    height: 32px;
    display: grid;
    place-items: center;
    border-radius: 6px;
    overflow: hidden;
    color: var(--text-muted);
    background: var(--bg-subtle, rgba(127, 127, 127, 0.08));
  }
  .icon img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13.5px;
  }
  .where {
    font-size: 11.5px;
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .item :global(.mark) {
    flex: none;
    color: var(--text-muted);
  }
  .item :global(.mark.fav) {
    color: #e0a800;
  }
  .col-size,
  .col-date {
    font-size: 12.5px;
    color: var(--text-muted);
    white-space: nowrap;
  }
  .col-actions {
    display: flex;
    justify-content: flex-end;
    gap: 2px;
  }
  .empty {
    padding: 24px 12px;
    text-align: center;
    color: var(--text-muted);
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }
  .browser :global(.spin) {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .browser :global(.spin) {
      animation: none;
    }
  }
  @media (max-width: 620px) {
    .row {
      grid-template-columns: minmax(0, 1fr) 70px 64px;
    }
    .col-date {
      display: none;
    }
  }
</style>
