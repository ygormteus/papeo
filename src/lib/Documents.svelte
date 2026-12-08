<script lang="ts">
  // Tela Documentos (spec 35 R29, R30; spec 36 R11; spec 50 R1, R2): criar e
  // abrir planilhas e documentos de texto, abrir PDFs e a lista de recentes.
  import { onMount } from "svelte";
  import { emit, listen } from "@tauri-apps/api/event";
  import { Cloud, FilePen, FilePlus2, FileStack, FolderOpen, Upload } from "@lucide/svelte";
  import { api, onCloudAccounts, SHEET_ERROR, SHOW_FILES, sheetApi } from "./api";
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

  // ---- Arquivos do Nextcloud (spec 51, R2): o cartão leva à tela
  // Arquivos da interface (a camada só avisa; quem troca de tela é o App).

  let hasCloud = $state(false);
  const readCloud = () =>
    api
      .cloudAccounts()
      .then((list) => (hasCloud = list.length > 0))
      .catch(() => {});
  onMount(() => {
    void readCloud();
    // A camada fica viva escondida: relê quando uma conta entra ou sai.
    const off = onCloudAccounts(() => void readCloud());
    return () => void off.then((f) => f());
  });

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
    <h1>{t("Documentos")}</h1>
    <p class="sub">{t("Planilhas, documentos do Word e PDFs no próprio Papeo.")}</p>
  </div>

  <!-- Também na interface: as duas versões da tela ficam iguais (a camada
       aparece por cima depois de montar). -->
  <section class="group" aria-labelledby="docs-create">
    <h2 class="group-title" id="docs-create">{t("Criar")}</h2>
    <div class="row two">
      <button class="action card" onclick={() => call(sheetApi.newSheet())}>
        <FilePlus2 size={20} />
        <span>
          <strong>{t("Nova planilha")}</strong>
          <small>{t("Pasta em branco com uma aba")}</small>
        </span>
      </button>
      <button class="action card" onclick={() => call(sheetApi.newDoc())}>
        <FilePen size={20} />
        <span>
          <strong>{t("Novo documento")}</strong>
          <small>{t("Texto em branco, em A4")}</small>
        </span>
      </button>
    </div>
  </section>

  <section class="group" aria-labelledby="docs-open">
    <h2 class="group-title" id="docs-open">{t("Abrir")}</h2>
    <div class="row open" class:solo={!hasCloud}>
      <button class="action card main" onclick={() => call(sheetApi.openAny())}>
        <FolderOpen size={26} />
        <span>
          <strong>{t("Abrir do computador…")}</strong>
          <small>{t("O Papeo escolhe o editor certo")}</small>
          <span class="chips" aria-hidden="true">
            <span class="chip">.xlsx</span><span class="chip">.csv</span><span class="chip">.docx</span><span class="chip">.pdf</span>
          </span>
        </span>
      </button>
      {#if hasCloud}
        <button class="action card" onclick={() => void emit(SHOW_FILES)}>
          <Cloud size={20} />
          <span>
            <strong>{t("Abrir do Nextcloud")}</strong>
            <small>{t("Vai para Arquivos")}</small>
          </span>
        </button>
      {/if}
      <button class="action card" onclick={() => call(mergeWithPasswords())}>
        <FileStack size={20} />
        <span>
          <strong>{t("Juntar PDFs…")}</strong>
          <small>{t("Vários PDFs num só, para ordenar e salvar")}</small>
        </span>
      </button>
    </div>
    <p class="dropzone"><Upload size={16} /> {t("ou arraste um arquivo .xlsx, .csv, .docx ou .pdf para esta tela")}</p>
  </section>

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

  .group {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .group-title {
    margin: 4px 0 0;
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .row {
    display: grid;
    gap: 12px;
  }

  .row.two {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }

  /* O botão principal ocupa as duas linhas da esquerda. */
  .row.open {
    grid-template-columns: minmax(0, 1.35fr) minmax(0, 1fr);
  }

  .row.open .main {
    grid-row: span 2;
  }

  .row.open.solo .main {
    grid-row: auto;
  }

  .action {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 14px 18px;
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

  .action > span {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .action small {
    color: var(--text-muted);
    font-size: 13px;
  }

  .action.main {
    flex-direction: column;
    align-items: flex-start;
    justify-content: center;
    gap: 12px;
    padding: 20px 22px;
    border-color: color-mix(in srgb, var(--accent) 55%, var(--border));
  }

  .action.main :global(svg) {
    color: var(--accent);
  }

  .action.main strong {
    font-size: 17px;
  }

  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 6px;
  }

  .chip {
    padding: 2px 8px;
    border-radius: 999px;
    background: var(--bg-subtle);
    border: 1px solid var(--border);
    color: var(--text-muted);
    font-size: 11.5px;
  }

  .dropzone {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    margin: 0;
    padding: 12px;
    border: 1.5px dashed var(--border);
    border-radius: var(--radius);
    color: var(--text-muted);
    font-size: 13px;
    text-align: center;
  }

  @media (max-width: 640px) {
    .row.two,
    .row.open {
      grid-template-columns: minmax(0, 1fr);
    }

    .row.open .main {
      grid-row: auto;
    }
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

  .btn.small {
    height: 30px;
    padding: 0 10px;
    font-size: 13px;
  }
</style>
