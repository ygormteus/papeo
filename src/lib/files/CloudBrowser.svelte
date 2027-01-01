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
  // Navegador dos arquivos do Nextcloud (spec 51): pastas, favoritos,
  // compartilhados comigo, busca, abrir e baixar (etapa 1); enviar, criar
  // pasta, renomear, mover, copiar e excluir (etapa 2). Usado na aba
  // "Arquivos" do leitor do Nextcloud e na tela Arquivos (`CloudFiles`).
  import {
    ArrowLeft,
    Copy,
    FilePen,
    FolderInput,
    FolderPlus,
    Link2,
    MoreHorizontal,
    Pencil,
    Trash2,
    Upload,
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
  import { onDestroy, tick } from "svelte";
  import {
    api,
    errorMessage,
    isCloudAuthError,
    isMac,
    onCloudTransfer,
    type CloudConflict,
    type CloudEntry,
    type CloudOpened,
    type MenuItem,
  } from "../api";
  import ConfirmDialog from "../ConfirmDialog.svelte";
  import ContextMenu from "../ContextMenu.svelte";
  import CloudShareDialog from "./CloudShareDialog.svelte";
  import Modal from "../Modal.svelte";
  import { t, tk } from "../i18n.svelte";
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
    onpick,
    onauth,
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
    /** O servidor recusou a conexão (`true`) ou voltou a listar (`false`). */
    onauth?: (refused: boolean) => void;
    /** Abre um endereço no navegador (sem ele, nada de "Abrir no site"). */
    openUrl?: (url: string) => void;
    /** Mostra um arquivo salvo em Downloads na pasta dele. */
    revealSaved?: (path: string) => void;
    /** Modo escolher (anexar, compartilhar): clicar num arquivo o escolhe;
     * sem enviar, organizar nem baixar. */
    onpick?: (entry: CloudEntry) => void;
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
      onauth?.(false);
    } catch (err) {
      // Sem rede (R31): a lista que estava na tela fica.
      if (n === seq) error = errorMessage(err);
      if (n === seq && isCloudAuthError(err)) onauth?.(true);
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
    if (onpick) return onpick(entry);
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
    // Só imagens (R37): a prévia de texto ou PDF vira um quadrado branco.
    if (!entry.hasPreview || !entry.fileId || kindIcon(entry) !== Image) return;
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

  // ---- Etapa 2: enviar e organizar (R12–R17)

  type Transfer = {
    transfer: string;
    name: string;
    /** Arquivo no computador. */
    local: string;
    folder: string;
    sent: number;
    total: number;
    state: "waiting" | "sending" | "done" | "error" | "cancelled";
    error?: string;
  };
  let transfers = $state<Transfer[]>([]);
  let menu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);
  /** Nome a digitar: nova pasta ou renomear. */
  let naming = $state<{ entry?: CloudEntry; value: string; error: string } | null>(null);
  let removing = $state<CloudEntry | null>(null);
  /** Links públicos do item (R25). */
  let sharing = $state<CloudEntry | null>(null);
  /** Escolhendo a pasta de destino de mover/copiar (R15). */
  let moving = $state<{ entry: CloudEntry; copy: boolean } | null>(null);
  let conflict = $state<{ name: string; resolve: (c: CloudConflict | null) => void } | null>(null);
  let queueRunning = false;

  const stopProgress = onCloudTransfer((p) => {
    const tr = transfers.find((x) => x.transfer === p.transfer);
    if (tr && tr.state === "sending") {
      tr.sent = p.sent;
      tr.total = p.total;
    }
  });
  onDestroy(() => {
    void stopProgress.then((f) => f());
    // Pergunta aberta numa tela que sai: o envio fica "pulado".
    conflict?.resolve(null);
  });

  const nameOf = (local: string) => local.split(/[\\/]/).pop() ?? local;
  const pending = $derived(transfers.filter((x) => x.state === "waiting" || x.state === "sending").length);

  async function pickAndUpload() {
    let files: string[];
    try {
      files = await api.cloudPick();
    } catch (err) {
      onnotice(errorMessage(err));
      return;
    }
    const folder = path;
    for (const local of files)
      transfers.push({ transfer: crypto.randomUUID(), name: nameOf(local), local, folder, sent: 0, total: 0, state: "waiting" });
    void runQueue();
  }

  /** Um envio por vez, na ordem da escolha. */
  async function runQueue() {
    if (queueRunning) return;
    queueRunning = true;
    try {
      for (let next = transfers.find((x) => x.state === "waiting"); next; next = transfers.find((x) => x.state === "waiting"))
        await send(next);
    } finally {
      queueRunning = false;
    }
  }

  function askConflict(name: string) {
    return new Promise<CloudConflict | null>((resolve) => (conflict = { name, resolve }));
  }

  async function send(item: Transfer) {
    item.state = "sending";
    item.sent = 0;
    item.error = undefined;
    let mode: CloudConflict = "ask";
    let etag: string | null = null;
    try {
      for (;;) {
        const r = await api.cloudUpload(id, item.transfer, item.folder, item.local, mode, etag);
        if (r.status === "done") {
          item.state = "done";
          item.name = nameOf(r.path);
          if (view === "folder" && path === item.folder) void load("folder", path);
          return;
        }
        const choice = await askConflict(r.name);
        conflict = null;
        if (!choice) {
          item.state = "cancelled";
          return;
        }
        mode = choice;
        etag = r.etag;
      }
    } catch (err) {
      const t0 = transfers.find((x) => x.transfer === item.transfer);
      if (t0?.state === "cancelled") return;
      item.state = "error";
      item.error = errorMessage(err);
    }
  }

  function cancelTransfer(item: Transfer) {
    if (item.state === "sending") void api.cloudTransferCancel(item.transfer);
    item.state = "cancelled";
  }

  function retry(item: Transfer) {
    item.transfer = crypto.randomUUID();
    item.state = "waiting";
    void runQueue();
  }

  function clearDone() {
    transfers = transfers.filter((x) => x.state === "waiting" || x.state === "sending");
  }

  /** Botão que abriu o menu ou o diálogo: recebe o foco de volta. */
  let returnTo: HTMLElement | null = null;
  function restoreFocus() {
    void tick().then(() => {
      if (naming || sharing || removing) return;
      const el = returnTo;
      returnTo = null;
      if (el?.isConnected) el.focus();
    });
  }

  function openMenu(ev: MouseEvent, entry: CloudEntry) {
    returnTo = ev.currentTarget as HTMLElement;
    const r = returnTo.getBoundingClientRect();
    const items: MenuItem[] = [
      ...(editable(entry) ? [{ label: tk("Editar no Papeo"), icon: FilePen, run: () => void edit(entry) }] : []),
      { label: tk("Renomear"), icon: Pencil, run: () => (naming = { entry, value: entry.name, error: "" }) },
      { label: tk("Mover para…"), icon: FolderInput, run: () => startMove(entry, false) },
      { label: tk("Copiar para…"), icon: Copy, run: () => startMove(entry, true) },
      { label: tk("Compartilhar link…"), icon: Link2, run: () => (sharing = entry) },
      { label: tk("Excluir"), icon: Trash2, danger: true, run: () => (removing = entry) },
    ];
    menu = { x: r.left, y: r.bottom + 4, items };
  }

  /** Planilha, documento ou PDF: o Papeo edita e salva de volta (R18). */
  const editable = (e: CloudEntry) => !e.dir && /\.(xlsx|csv|docx|pdf)$/i.test(e.name);

  async function edit(entry: CloudEntry) {
    if (busy) return;
    busy = entry.path;
    try {
      await api.cloudEdit(id, entry.path);
    } catch (err) {
      onnotice(errorMessage(err));
    } finally {
      busy = null;
    }
  }

  function startMove(entry: CloudEntry, copy: boolean) {
    moving = { entry, copy };
    if (view !== "folder") {
      query = "";
      void load("folder", path);
    }
  }

  const parentPath = (p: string) => p.split("/").slice(0, -1).join("/");

  async function finishMove() {
    if (!moving) return;
    const { entry, copy } = moving;
    try {
      await api.cloudMove(id, entry.path, path, entry.name, copy);
      moving = null;
      onnotice(copy ? t("{nome} foi copiado.", { nome: entry.name }) : t("{nome} foi movido.", { nome: entry.name }));
      void load("folder", path);
    } catch (err) {
      onnotice(errorMessage(err));
    }
  }

  function closeNaming() {
    naming = null;
    restoreFocus();
  }

  async function submitName(ev: SubmitEvent) {
    ev.preventDefault();
    const current = naming;
    if (!current) return;
    const value = current.value.trim();
    if (!value) return;
    try {
      if (current.entry) await api.cloudMove(id, current.entry.path, parentPath(current.entry.path), value, false);
      else await api.cloudMkdir(id, path, value);
      naming = null;
      restoreFocus();
      void load();
    } catch (err) {
      current.error = errorMessage(err);
    }
  }

  async function remove() {
    const entry = removing;
    removing = null;
    restoreFocus();
    if (!entry) return;
    try {
      await api.cloudDelete(id, entry.path);
      onnotice(t("{nome} foi para a lixeira do Nextcloud.", { nome: entry.name }));
      void load();
    } catch (err) {
      onnotice(errorMessage(err));
    }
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
      <span class="tools" hidden={!!onpick}>
        <button class="btn small" onclick={pickAndUpload} disabled={!!moving}><Upload size={14} /> {t("Enviar arquivos")}</button>
        <button class="btn small" onclick={(ev) => {
            returnTo = ev.currentTarget;
            naming = { value: "", error: "" };
          }} disabled={!!moving}><FolderPlus size={14} /> {t("Nova pasta")}</button>
      </span>
      {#if synced}<span class="synced" title={t("Esta pasta também está no computador, pelo app do Nextcloud.")}>{t("No computador")}</span>{/if}
      {#if server && openUrl}<button class="link-btn site" onclick={() => showSite()}><Globe size={13} /> {t("Abrir no site")}</button>{/if}
    </nav>
  {:else if view === "search"}
    <p class="crumbs muted">{t("Resultados da busca no Nextcloud")}</p>
  {/if}

  {#if moving}
    <div class="moving" role="status">
      <span>{moving.copy ? t("Escolha a pasta para copiar {nome}.", { nome: moving.entry.name }) : t("Escolha a pasta para mover {nome}.", { nome: moving.entry.name })}</span>
      <button class="btn btn-primary small" onclick={finishMove} disabled={view !== "folder" || (!moving.copy && parentPath(moving.entry.path) === path)}>{moving.copy ? t("Copiar para cá") : t("Mover para cá")}</button>
      <button class="btn small" onclick={() => (moving = null)}>{t("Cancelar")}</button>
    </div>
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
          {#if !e.dir && !onpick}
            <button class="icon-btn ghost" onclick={() => download(e)} disabled={!!busy} aria-label={t("Baixar {nome}", { nome: e.name })} title={t("Baixar")}><Download size={15} /></button>
          {/if}
          {#if synced && view === "folder" && !onpick}
            <button class="icon-btn ghost" onclick={() => reveal(e)} aria-label={`${revealLabel}: ${e.name}`} title={revealLabel}><FolderOpen size={15} /></button>
          {/if}
          {#if view !== "shared" && !e.encrypted && !onpick}
            <button class="icon-btn ghost" onclick={(ev) => openMenu(ev, e)} disabled={!!moving} aria-haspopup="menu" aria-label={t("Mais ações: {nome}", { nome: e.name })} title={t("Mais ações")}><MoreHorizontal size={15} /></button>
          {/if}
        </span>
      </div>
    {/each}
  </div>

  {#if transfers.length}
    <section class="transfers" aria-label={t("Envios de arquivos")}>
      <header>
        <strong>{pending ? t("Enviando {n} arquivo(s)", { n: String(pending) }) : t("Envios de arquivos")}</strong>
        {#if transfers.length > pending}<button class="link-btn" onclick={clearDone}>{t("Limpar a lista")}</button>{/if}
      </header>
      <ul>
        {#each transfers as x (x.transfer)}
          <li>
            <span class="t-name" title={x.name}>{x.name}</span>
            {#if x.state === "sending"}
              <progress max={x.total || 1} value={x.sent} aria-label={t("Progresso de {nome}", { nome: x.name })}></progress>
              <button class="link-btn" onclick={() => cancelTransfer(x)}>{t("Cancelar")}</button>
            {:else if x.state === "waiting"}
              <span class="muted">{t("Na fila")}</span>
              <button class="link-btn" onclick={() => cancelTransfer(x)}>{t("Cancelar")}</button>
            {:else if x.state === "done"}
              <span class="ok">{t("Enviado")}</span>
            {:else if x.state === "cancelled"}
              <span class="muted">{t("Cancelado")}</span>
              <button class="link-btn" onclick={() => retry(x)}>{t("Tentar de novo")}</button>
            {:else}
              <span class="bad" title={x.error}>{x.error}</span>
              <button class="link-btn" onclick={() => retry(x)}>{t("Tentar de novo")}</button>
            {/if}
          </li>
        {/each}
      </ul>
    </section>
  {/if}
</div>

{#if menu}
  <ContextMenu x={menu.x} y={menu.y} items={menu.items} maxX={window.innerWidth} onclose={() => {
      menu = null;
      restoreFocus();
    }} />
{/if}

{#if naming}
  <Modal onclose={closeNaming} label={naming.entry ? t("Renomear") : t("Nova pasta")} width={400}>
    <form onsubmit={submitName}>
      <h2>{naming.entry ? t("Renomear") : t("Nova pasta")}</h2>
      <!-- svelte-ignore a11y_autofocus -->
      <input class="name-input" bind:value={naming.value} autofocus aria-label={t("Nome")} maxlength="250" />
      {#if naming.error}<p class="bad" role="alert">{naming.error}</p>{/if}
      <div class="actions">
        <button type="button" class="btn" onclick={closeNaming}>{t("Cancelar")}</button>
        <button type="submit" class="btn btn-primary" disabled={!naming.value.trim()}>{naming.entry ? t("Renomear") : t("Criar")}</button>
      </div>
    </form>
  </Modal>
{/if}

{#if sharing}
  <CloudShareDialog {id} entry={sharing} onclose={() => {
    sharing = null;
    restoreFocus();
  }} onnotice={(text) => onnotice(text)} />
{/if}

{#if removing}
  <ConfirmDialog
    title={t("Excluir {nome}?", { nome: removing.name })}
    message={t("O item vai para a lixeira do Nextcloud, de onde pode ser restaurado pelo site.")}
    confirmLabel={t("Excluir")}
    onclose={() => {
      removing = null;
      restoreFocus();
    }}
    onconfirm={remove}
  />
{/if}

{#if conflict}
  {@const c = conflict}
  <ConfirmDialog
    title={t("{nome} já existe nesta pasta", { nome: c.name })}
    message={t("Substituir a versão do Nextcloud (a anterior fica no histórico de versões) ou manter os dois arquivos?")}
    confirmLabel={t("Substituir")}
    cancelLabel={t("Manter os dois")}
    danger={false}
    onclose={() => c.resolve(null)}
    oncancel={() => c.resolve("keep")}
    onconfirm={() => c.resolve("replace")}
  />
{/if}

<style>
  .browser {
    /* Colunas pela largura do próprio navegador (painel ou tela cheia). */
    container-type: inline-size;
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
  .tools[hidden] {
    display: none;
  }
  .tools {
    display: inline-flex;
    gap: 6px;
    margin-right: 6px;
    order: -1;
    width: 100%;
    padding-bottom: 4px;
  }
  .btn.small {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 4px 10px;
    font-size: 12.5px;
  }
  .moving {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    margin: 0 12px 8px;
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--accent-soft, rgba(37, 99, 235, 0.12));
    font-size: 13px;
  }
  .moving span {
    flex: 1 1 200px;
  }
  .transfers {
    border-top: 1px solid var(--border);
    padding: 8px 12px;
    max-height: 30%;
    overflow: auto;
    font-size: 12.5px;
  }
  .transfers header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 4px;
  }
  .transfers ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .transfers li {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 3px 0;
  }
  .t-name {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .transfers progress {
    flex: 0 1 140px;
    min-width: 60px;
  }
  .transfers .bad {
    max-width: 50%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ok {
    color: var(--success, #1a7f37);
  }
  .bad {
    color: var(--danger);
  }
  h2 {
    margin: 0 0 12px;
    font-size: 18px;
    font-weight: 600;
  }
  .name-input {
    width: 100%;
    box-sizing: border-box;
    padding: 7px 9px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-input, var(--bg));
    color: var(--text);
    font: inherit;
  }
  form .bad {
    margin: 8px 0 0;
    font-size: 13px;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 16px;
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
    grid-template-columns: minmax(0, 1fr) 90px 110px 112px;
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
  @container (max-width: 620px) {
    .row {
      grid-template-columns: minmax(0, 1fr) 64px 112px;
    }
    .col-date {
      display: none;
    }
  }
</style>
