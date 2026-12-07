<script lang="ts">
  // Tela Documentos (spec 35 R29, R30; spec 36 R11; spec 50 R1, R2): criar e
  // abrir planilhas e documentos de texto, abrir PDFs e a lista de recentes.
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { Cloud, FilePen, FilePlus2, FileStack, FileText, FolderOpen, LoaderCircle, Upload, X } from "@lucide/svelte";
  import { api, errorMessage, onTalkLogin, SHEET_ERROR, sheetApi, type CloudAccount } from "./api";
  import CloudBrowser from "./files/CloudBrowser.svelte";
  import { t } from "./i18n.svelte";
  import RecentDocs from "./RecentDocs.svelte";
  import { sheetError } from "./sheet/errors";
  import { mergeWithPasswords } from "./pdfMerge";
  import PasswordAsk from "./PasswordAsk.svelte";
  import { passwordAsk } from "./pdfPassword.svelte";

  let notice = $state("");
  let count = $state(0);
  /** Montada na camada `docs-*`, que recebe arquivos soltos com o caminho. */
  const layer = (window as { __PAPEO_VIEW?: string }).__PAPEO_VIEW === "documents";
  let dragging = $state(false);

  onMount(() => {
    if (!layer) return;
    // Mesmo tema da interface (o backend troca depois por `eval`).
    document.documentElement.dataset.theme = (window as { __PAPEO_THEME?: string }).__PAPEO_THEME ?? "light";
    const offs = [
      listen<string>(SHEET_ERROR, (e) => (notice = sheetError(e.payload))),
      listen("pdf-locked", () => passwordAsk.clear(true)),
      listen<boolean>("papeo://docs-drag", (e) => {
        dragging = e.payload;
        if (dragging) notice = "";
      }),
    ];
    return () => offs.forEach((p) => void p.then((off) => off()));
  });

  // ---- Arquivos do Nextcloud (spec 51, R2)

  let accounts = $state<CloudAccount[]>([]);
  let cloudOpen = $state(false);
  let accountId = $state("");
  let connecting = $state(false);
  let info = $state<{ text: string; action?: { label: string; run: () => void } } | null>(null);
  const account = $derived(accounts.find((a) => a.id === accountId));

  async function loadAccounts() {
    try {
      accounts = await api.cloudAccounts();
      if (!accounts.some((a) => a.id === accountId)) accountId = accounts.find((a) => a.connected)?.id ?? accounts[0]?.id ?? "";
    } catch {
      accounts = [];
    }
  }

  onMount(() => {
    void loadAccounts();
    const off = onTalkLogin((r) => {
      if (r.id !== accountId) return;
      connecting = false;
      if (r.ok) void loadAccounts();
      else if (r.error) notice = r.error;
    });
    return () => void off.then((f) => f());
  });

  async function connectCloud() {
    if (!account) return;
    notice = "";
    connecting = true;
    try {
      await api.cloudLogin(account.id);
    } catch (err) {
      connecting = false;
      notice = errorMessage(err);
    }
  }

  function cancelConnect() {
    connecting = false;
    if (account) void api.cloudLoginCancel(account.id);
  }

  async function disconnectCloud() {
    if (!account) return;
    try {
      await api.cloudLogout(account.id);
      await loadAccounts();
    } catch (err) {
      notice = errorMessage(err);
    }
  }

  /** Na camada, aparece só com a lista já lida: a troca com a tela de
   *  baixo (igual) não pisca. */
  let shown = false;
  /** Lista lida ao menos uma vez (antes disso, nem o aviso de vazia). */
  let loaded = $state(false);
  function listed(n: number) {
    count = n;
    loaded = true;
    if (layer && !shown) {
      shown = true;
      // Um quadro depois, com a lista já desenhada.
      requestAnimationFrame(() => void api.docsReady());
    }
  }

  const call = (action: Promise<void>) => {
    notice = "";
    action.catch((e) => (notice = sheetError(e)));
  };
</script>

<div class="page">
  <div class="head">
    <div>
      <h1>{t("Documentos")}</h1>
      <p class="sub">{t("Planilhas do Excel e documentos do Word editados no próprio Papeo, sem perder o resto do arquivo, e PDFs no leitor do Papeo.")}</p>
      <!-- Também na interface: as duas versões da tela ficam iguais (a camada
           aparece por cima depois de montar). -->
      <p class="hint">{t("Arraste um arquivo .xlsx, .csv, .docx ou .pdf para esta tela para abri-lo.")}</p>
    </div>
  </div>

  <div class="actions">
    <button class="action card" onclick={() => call(sheetApi.newSheet())}>
      <FilePlus2 size={22} />
      <span>
        <strong>{t("Nova planilha")}</strong>
        <small>{t("Pasta em branco com uma aba")}</small>
      </span>
    </button>
    <button class="action card" onclick={() => call(sheetApi.openSheet())}>
      <FolderOpen size={22} />
      <span>
        <strong>{t("Abrir planilha…")}</strong>
        <small>{t("Arquivo .xlsx ou .csv do computador")}</small>
      </span>
    </button>
    <button class="action card" onclick={() => call(sheetApi.newDoc())}>
      <FilePen size={22} />
      <span>
        <strong>{t("Novo documento")}</strong>
        <small>{t("Documento de texto em branco, em A4")}</small>
      </span>
    </button>
    <button class="action card" onclick={() => call(sheetApi.openDoc())}>
      <FolderOpen size={22} />
      <span>
        <strong>{t("Abrir documento…")}</strong>
        <small>{t("Arquivo .docx do computador")}</small>
      </span>
    </button>
    <button class="action card" onclick={() => call(sheetApi.openPdf())}>
      <FileText size={22} />
      <span>
        <strong>{t("Abrir PDF…")}</strong>
        <small>{t("Ler, buscar e imprimir no Papeo")}</small>
      </span>
    </button>
    <button class="action card" onclick={() => call(mergeWithPasswords())}>
      <FileStack size={22} />
      <span>
        <strong>{t("Juntar PDFs…")}</strong>
        <small>{t("Vários arquivos num PDF novo, para ordenar e salvar")}</small>
      </span>
    </button>
    {#if accounts.length}
      <button class="action card" onclick={() => (cloudOpen = !cloudOpen)} aria-expanded={cloudOpen}>
        <Cloud size={22} />
        <span>
          <strong>{t("Abrir do Nextcloud")}</strong>
          <small>{t("Planilhas, documentos e PDFs da sua nuvem")}</small>
        </span>
      </button>
    {/if}
  </div>

  {#if cloudOpen && accounts.length}
    <section class="card block cloud" aria-labelledby="cloud-title">
      <div class="block-head">
        <h2 id="cloud-title">{t("Nextcloud")}</h2>
        {#if accounts.length > 1}
          <select bind:value={accountId} aria-label={t("Conta do Nextcloud")}>
            {#each accounts as a (a.id)}<option value={a.id}>{a.name}</option>{/each}
          </select>
        {/if}
        <button class="icon-btn ghost" onclick={() => (cloudOpen = false)} aria-label={t("Fechar")}><X size={16} /></button>
      </div>
      {#if account && !account.connected}
        <div class="connect">
          <p>{t("Conecte {nome} para ver os arquivos. O Talk continua abrindo pelo site.", { nome: account.name })}</p>
          {#if connecting}
            <p class="muted"><LoaderCircle size={14} class="spin" /> {t("Aprove o acesso do Papeo na página que abriu no navegador…")}</p>
            <button class="btn" onclick={cancelConnect}>{t("Cancelar")}</button>
          {:else}
            <button class="btn btn-primary" onclick={connectCloud}>{t("Conectar ao Nextcloud")}</button>
          {/if}
          <p class="muted small-text">{t("O login acontece no navegador (com a verificação em duas etapas, se houver). O Papeo recebe uma senha de app que pode ser revogada nas configurações do Nextcloud.")}</p>
        </div>
      {:else if account}
        {#if info}
          <p class="info" role="status">
            {info.text}
            {#if info.action}<button class="link-btn" onclick={info.action.run}>{info.action.label}</button>{/if}
          </p>
        {/if}
        <div class="cloud-frame">
          {#key account.id}
            <CloudBrowser
              id={account.id}
              onnotice={(text, action) => (info = { text, action })}
            />
          {/key}
        </div>
        <div class="cloud-links">
          <!-- Senha de app recusada ou revogada no servidor (R3). -->
          {#if connecting}
            <span class="muted"><LoaderCircle size={14} class="spin" /> {t("Aprove o acesso do Papeo na página que abriu no navegador…")}</span>
            <button class="link-btn" onclick={cancelConnect}>{t("Cancelar")}</button>
          {:else}
            <button class="link-btn" onclick={connectCloud}>{t("Conectar de novo")}</button>
          {/if}
          {#if account.site}
            <button class="link-btn" onclick={disconnectCloud}>{t("Desconectar os arquivos")}</button>
          {/if}
        </div>
      {/if}
    </section>
  {/if}

  <!-- Na camada, o pedido de senha do "Juntar PDFs…" (spec 46 R20); na
       interface, o do App. -->
  {#if layer}<PasswordAsk />{/if}

  {#if dragging}
    <div class="drop" aria-hidden="true">
      <Upload size={32} />
      <span>{t("Solte para abrir")}</span>
    </div>
  {/if}

  {#if notice}
    <p class="notice" role="alert">{notice}</p>
  {/if}

  <section class="card block" aria-labelledby="docs-title">
    <div class="block-head">
      <h2 id="docs-title">{t("Recentes")}</h2>
      {#if count}
        <button class="btn small" onclick={() => api.clearDocs().catch((e) => (notice = String(e)))}>{t("Limpar lista")}</button>
      {/if}
    </div>
    <RecentDocs onfail={(m) => (notice = m)} onchange={listed} />
    {#if loaded && !count}
      <p class="empty">{t("Os arquivos que você abrir ou salvar aparecem aqui.")}</p>
    {/if}
  </section>
</div>

<style>
  .page {
    height: 100%;
    overflow-y: auto;
    padding: 30px 32px 40px;
    display: flex;
    flex-direction: column;
    gap: 16px;
    user-select: text;
    -webkit-user-select: text;
  }

  .page > :global(*) {
    width: 100%;
    max-width: 960px;
    margin-inline: auto;
  }

  h1 {
    margin: 0;
    font-size: 34px;
    font-weight: 500;
    letter-spacing: -0.02em;
  }

  .sub {
    margin: 4px 0 0;
    color: var(--text-muted);
    font-size: 16px;
  }

  .hint {
    margin: 6px 0 0;
    color: var(--text-faint);
    font-size: 13px;
  }

  .drop {
    position: fixed;
    inset: 12px;
    z-index: 10;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    width: auto;
    max-width: none;
    margin: 0;
    border: 2px dashed var(--accent);
    border-radius: var(--radius);
    background: color-mix(in srgb, var(--bg) 88%, transparent);
    color: var(--text);
    font-size: 17px;
    font-weight: 550;
    pointer-events: none;
  }

  .actions {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(240px, 1fr));
    gap: 12px;
  }

  .action {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 16px 18px;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .action:hover {
    background: var(--bg-hover);
  }

  .action:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .action span {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .action small {
    color: var(--text-muted);
    font-size: 13px;
  }

  .notice {
    margin: 0;
    padding: 10px 14px;
    border-radius: var(--radius-sm);
    background: var(--danger-bg);
    color: var(--danger);
  }

  .block {
    padding: 20px 22px 12px;
  }

  .block-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin-bottom: 8px;
  }

  h2 {
    margin: 0;
    font-size: 17px;
    font-weight: 600;
  }

  .empty {
    margin: 4px 0 8px;
    color: var(--text-muted);
  }

  .cloud .block-head {
    justify-content: flex-start;
  }

  .cloud .block-head h2 {
    margin-right: auto;
  }

  .cloud select {
    height: 30px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font: inherit;
    font-size: 13px;
  }

  .cloud-frame {
    height: min(560px, 70vh);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    overflow: hidden;
  }

  .connect {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
    padding: 4px 0 12px;
  }

  .connect p {
    margin: 0;
  }

  .muted {
    color: var(--text-muted);
  }

  .small-text {
    font-size: 12.5px;
  }

  .info {
    margin: 0 0 8px;
    font-size: 13px;
    color: var(--text-muted);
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
  .cloud-links {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 14px;
    margin-top: 8px;
  }

  .cloud :global(.spin) {
    animation: spin 1s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  .btn.small {
    height: 30px;
    padding: 0 10px;
    font-size: 13px;
  }
</style>
