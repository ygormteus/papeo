<script lang="ts">
  // Janela de um documento de texto (spec 50). Desenha o documento como uma
  // folha contínua na largura da página do arquivo, com cabeçalho e rodapé
  // da primeira seção esmaecidos, notas no fim e comentários na margem (R3).
  // Anexo aberto para ver fica só para leitura até "Editar" (R19).
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { Download, ExternalLink, Minus, Pencil, Plus, Save, X } from "@lucide/svelte";
  import Modal from "./Modal.svelte";
  import { WRITER_ASK_CLOSE, isMac, writerApi } from "./api";
  import { t, tk } from "./i18n.svelte";
  import { sheetError } from "./sheet/errors";
  import { countWords, fromDoc, paragraphs, paraText, type Block } from "./writer/model";
  import { renderBlocks, type RenderCtx } from "./writer/render";
  import { imageType, pt } from "./writer/style";
  import type { DocOut, WriterMeta } from "./writer/types";

  let meta = $state<WriterMeta>({
    title: "",
    path: null,
    modified: false,
    readOnly: false,
    attachment: false,
    trackRevisions: false,
    lang: "pt-BR",
  });
  let doc = $state.raw<DocOut | null>(null);
  let body = $state.raw<Block[]>([]);
  let failure = $state("");
  let notice = $state("");
  let theme = $state("light");
  let zoom = $state(1);
  let askClose = $state(false);
  let busy = $state(false);
  /** O aviso de "controlar alterações" ligado já foi fechado (R13). */
  let trackSeen = $state(false);

  let headerEl: HTMLDivElement | undefined = $state();
  let bodyEl: HTMLDivElement | undefined = $state();
  let footerEl: HTMLDivElement | undefined = $state();
  let notesEl: HTMLOListElement | undefined = $state();

  const KINDS: Record<string, string> = {
    contentControl: tk("controle de conteúdo"),
    textBox: tk("caixa de texto"),
    shape: tk("forma"),
    chart: tk("gráfico"),
    smartArt: tk("SmartArt"),
    equation: tk("equação"),
    object: tk("objeto incorporado"),
    linkedImage: tk("imagem vinculada"),
    embedded: tk("conteúdo incorporado"),
    subDocument: tk("subdocumento"),
  };
  const kindLabel = (kind: string) => {
    if (kind.startsWith("field:")) return t("campo {nome}", { nome: kind.slice(6).trim().split(/\s+/)[0] ?? "" });
    const known = KINDS[kind];
    return known ? t(known) : t("conteúdo não editável");
  };

  const section = $derived(doc?.sections[0] ?? { width: 11906, height: 16838, margins: [1417, 1417, 1417, 1417] as [number, number, number, number] });
  const revisions = $derived(body.some(hasRevision));
  const words = $derived.by(() => {
    let n = 0;
    for (const p of paragraphs(body)) n += countWords(paraText(p));
    return n;
  });
  const comments = $derived(doc?.comments ?? []);

  function hasRevision(b: Block): boolean {
    if (b.t === "p") return b.lock === "revision";
    if (b.t === "table") return b.lock === "revision" || b.rows.some((r) => r.cells.some((c) => c.blocks.some(hasRevision)));
    return b.blocks.some(hasRevision);
  }

  // ---- tema e título ----

  const systemDark = window.matchMedia("(prefers-color-scheme: dark)");
  $effect(() => {
    document.documentElement.dataset.theme = theme;
  });
  $effect(() => {
    document.title = meta.title + (meta.modified ? " •" : "");
  });

  // ---- desenho ----

  function ctx(d: DocOut): RenderCtx {
    // Número de cada nota pela ordem das chamadas no texto.
    const numbers = new Map<string, number>();
    const walk = (blocks: Block[]) => {
      for (const p of paragraphs(blocks))
        for (const it of p.items)
          if (it.t === "keep" && it.item.t === "note") numbers.set(`${it.item.foot}:${it.item.id}`, it.item.number);
    };
    walk(body);
    return {
      kindLabel,
      text: {
        pageBreak: t("Quebra de página"),
        sectionBreak: t("Quebra de seção"),
        columnBreak: t("Quebra de coluna"),
        locked: {
          revision: t("Parágrafo com alterações controladas: aceite ou rejeite no Word para editar."),
          field: t("Parágrafo com campo que o Papeo não edita."),
        },
      },
      linkTitle: (i) => {
        const l = d.links[i];
        const target = l?.url ?? (l?.anchor ? `#${l.anchor}` : "");
        return target ? `${target}\n${t("{tecla}+clique para abrir", { tecla: isMac ? "⌘" : "Ctrl" })}` : "";
      },
      noteNumber: (foot, id) => numbers.get(`${foot}:${id}`) ?? 0,
    };
  }

  function draw() {
    if (!doc || !bodyEl) return;
    const c = ctx(doc);
    bodyEl.replaceChildren(...renderBlocks(body, c));
    headerEl?.replaceChildren(...renderBlocks(fromDoc(doc, doc.header), c));
    footerEl?.replaceChildren(...renderBlocks(fromDoc(doc, doc.footer), c));
    if (notesEl) {
      const items = doc.notes.map((n) => {
        const li = document.createElement("li");
        li.value = c.noteNumber?.(n.foot, n.id) || 0;
        li.append(...renderBlocks(fromDoc(doc!, n.blocks), c));
        return li;
      });
      notesEl.replaceChildren(...items);
    }
    void loadImages();
  }

  const urls = new Map<string, Promise<string>>();
  async function loadImages() {
    const imgs = document.querySelectorAll<HTMLImageElement>("img.w-img[data-part]");
    for (const img of imgs) {
      const part = img.dataset.part!;
      let url = urls.get(part);
      if (!url) {
        url = writerApi.image(part).then((bytes) => URL.createObjectURL(new Blob([bytes], { type: imageType(part) })));
        urls.set(part, url);
      }
      url.then((u) => (img.src = u)).catch(() => img.classList.add("broken"));
    }
  }

  $effect(() => {
    // Redesenha quando o documento, o idioma (os `t()` do desenho) ou o
    // contêiner mudam.
    void doc;
    void body;
    void bodyEl;
    draw();
  });

  async function load() {
    try {
      const [m, d] = await Promise.all([writerApi.meta(), writerApi.doc()]);
      meta = m;
      doc = d;
      body = fromDoc(d);
    } catch (e) {
      failure = sheetError(e);
    }
  }

  // ---- links (R21) ----

  function onclick(e: MouseEvent) {
    const a = (e.target as Element).closest?.("a.w-link") as HTMLAnchorElement | null;
    if (!a) return;
    e.preventDefault();
    if (!(isMac ? e.metaKey : e.ctrlKey)) return;
    const i = Number(a.dataset.link);
    // Link para um marcador do próprio documento: o Papeo ainda não navega.
    if (doc?.links[i]?.url) writerApi.openLink(i).catch(fail);
  }

  // ---- modo leitura do anexo (R19) ----

  async function startEditing() {
    try {
      await writerApi.edit();
      meta = await writerApi.meta();
    } catch (e) {
      fail(e);
    }
  }

  async function saveDownload() {
    try {
      const path = await writerApi.saveDownload();
      say(t("Salvo em {caminho}", { caminho: path }));
    } catch (e) {
      fail(e);
    }
  }

  // ---- salvar e fechar (R15–R17) ----

  function fail(e: unknown) {
    say(sheetError(e));
  }

  let noticeTimer: ReturnType<typeof setTimeout> | undefined;
  function say(text: string) {
    notice = text;
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => (notice = ""), 6000);
  }

  /** Disco mudou desde a abertura (R17): sobrescrever ou salvar como. */
  let diskAsk = $state<((choice: "overwrite" | "saveAs" | null) => void) | null>(null);

  /** Grava; `null` se a pessoa desistiu. */
  async function store(as: boolean): Promise<string | null> {
    busy = true;
    try {
      if (as) return await writerApi.saveAs();
      try {
        return await writerApi.save();
      } catch (e) {
        if (e !== "changedOnDisk") throw e;
        const choice = await new Promise<"overwrite" | "saveAs" | null>((done) => (diskAsk = done));
        diskAsk = null;
        if (choice === "overwrite") return await writerApi.save(true);
        if (choice === "saveAs") return await writerApi.saveAs();
        return null;
      }
    } finally {
      busy = false;
      meta = await writerApi.meta().catch(() => meta);
    }
  }

  async function save(as: boolean) {
    if (busy || meta.readOnly) return;
    try {
      const path = await store(as);
      if (path) say(t("Salvo em {caminho}", { caminho: path }));
    } catch (e) {
      fail(e);
    }
  }

  async function requestClose() {
    const fresh = await writerApi.meta().catch(() => meta);
    if (fresh.modified) askClose = true;
    else await writerApi.close(false).catch(fail);
  }

  function cancelAsk() {
    askClose = false;
    void writerApi.cancelClose();
  }

  async function saveAndClose() {
    askClose = false;
    try {
      const path = await store(false);
      if (path !== null) await writerApi.close(false);
      else void writerApi.cancelClose();
    } catch (e) {
      void writerApi.cancelClose();
      fail(e);
    }
  }

  async function discardAndClose() {
    askClose = false;
    await writerApi.close(true).catch(fail);
  }

  // ---- zoom e teclado (R28) ----

  const setZoom = (z: number) => (zoom = Math.min(2, Math.max(0.5, Math.round(z * 10) / 10)));

  function onwindowkeydown(e: KeyboardEvent) {
    if (e.defaultPrevented) return;
    const mod = isMac ? e.metaKey : e.ctrlKey;
    if (!mod || e.altKey) return;
    const key = e.key.toLowerCase();
    if (key === "s") {
      e.preventDefault();
      if (!askClose && !diskAsk) void save(e.shiftKey);
    } else if (key === "w") {
      e.preventDefault();
      void requestClose();
    } else if (key === "=" || key === "+") {
      e.preventDefault();
      setZoom(zoom + 0.1);
    } else if (key === "-") {
      e.preventDefault();
      setZoom(zoom - 0.1);
    } else if (key === "0") {
      e.preventDefault();
      zoom = 1;
    }
  }

  onMount(() => {
    const onScheme = (e: MediaQueryListEvent) => (theme = e.matches ? "dark" : "light");
    theme = systemDark.matches ? "dark" : "light";
    systemDark.addEventListener("change", onScheme);
    let unlisten: (() => void) | undefined;
    listen(WRITER_ASK_CLOSE, () => void requestClose()).then((fn) => (unlisten = fn));
    void load();
    return () => {
      systemDark.removeEventListener("change", onScheme);
      unlisten?.();
      for (const u of urls.values()) void u.then((x) => URL.revokeObjectURL(x)).catch(() => {});
    };
  });
</script>

<svelte:window onkeydown={onwindowkeydown} />

<div class="writer">
  <header class="bar">
    <span class="title" title={meta.path ?? meta.title}>{meta.title}</span>
    <span class="grow"></span>
    {#if meta.readOnly}
      <button class="btn small" onclick={() => void startEditing()}><Pencil size={15} />{t("Editar")}</button>
      {#if meta.attachment}
        <button class="btn small" onclick={() => void saveDownload()}><Download size={15} />{t("Salvar nos downloads")}</button>
        <button class="btn small" onclick={() => writerApi.openApp().catch(fail)}><ExternalLink size={15} />{t("Abrir no app")}</button>
      {/if}
    {:else}
      <button class="btn small" onclick={() => void save(false)} disabled={busy} title={`${isMac ? "⌘" : "Ctrl"}+S`}><Save size={15} />{t("Salvar")}</button>
      <button class="btn small" onclick={() => void save(true)} disabled={busy}>{t("Salvar como…")}</button>
    {/if}
  </header>

  {#if meta.readOnly}
    <div class="banner info" role="status">{t("Somente leitura. Escolha Editar para alterar o documento.")}</div>
  {/if}
  {#if revisions}
    <div class="banner" role="status">{t("Este documento tem alterações controladas. Os parágrafos com alterações ficam travados: aceite ou rejeite as alterações no Word para editá-los.")}</div>
  {/if}
  {#if meta.trackRevisions && !trackSeen && !meta.readOnly}
    <div class="banner" role="status">
      <span>{t("O controle de alterações está ligado neste documento, mas as edições feitas no Papeo não serão marcadas como alterações.")}</span>
      <button class="icon-btn ghost" onclick={() => (trackSeen = true)} aria-label={t("Fechar aviso")}><X size={14} /></button>
    </div>
  {/if}
  {#if notice}
    <div class="banner" role="alert">
      <span>{notice}</span>
      <button class="icon-btn ghost" onclick={() => (notice = "")} aria-label={t("Fechar aviso")}><X size={14} /></button>
    </div>
  {/if}

  <main class="scroll" onclick={onclick} role="presentation">
    {#if failure}
      <p class="failure" role="alert">{failure}</p>
    {:else}
      <div class="desk" style:zoom>
        <article
          class="page"
          lang={meta.lang}
          style:width={pt(section.width)}
          style:min-height={pt(section.height)}
          style:padding={`${pt(Math.max(section.margins[0], 0))} ${pt(section.margins[1])} ${pt(Math.max(section.margins[2], 0))} ${pt(section.margins[3])}`}
          style:tab-size={pt(doc?.defaultTab ?? 720)}
        >
          <div class="w-header" bind:this={headerEl} aria-hidden="true"></div>
          <div class="w-body" bind:this={bodyEl}></div>
          {#if doc?.notes.length}
            <ol class="w-notes" bind:this={notesEl} aria-label={t("Notas")}></ol>
          {/if}
          <div class="w-footer" bind:this={footerEl} aria-hidden="true"></div>
        </article>
        {#if comments.length}
          <aside class="comments" aria-label={t("Comentários")}>
            {#each comments as c (c.id)}
              <div class="comment">
                <strong>{c.author || t("Sem autor")}</strong>
                {#if c.date}<time>{new Date(c.date).toLocaleDateString(meta.lang)}</time>{/if}
                <p>{c.blocks.map((b) => (b.t === "p" ? b.items.map((i) => (i.t === "text" ? i.text : "")).join("") : "")).join("\n")}</p>
              </div>
            {/each}
          </aside>
        {/if}
      </div>
    {/if}
  </main>

  <footer class="status">
    <span role="status">{t("{n} palavras", { n: words.toLocaleString(meta.lang) })}</span>
    {#if !meta.readOnly}
      <span class="state" class:dirty={meta.modified}>{meta.modified ? t("Alterações não salvas") : t("Salvo")}</span>
    {/if}
    <span class="grow"></span>
    <button class="icon-btn ghost" onclick={() => setZoom(zoom - 0.1)} aria-label={t("Diminuir zoom")} disabled={zoom <= 0.5}><Minus size={14} /></button>
    <input class="zoom" type="range" min="50" max="200" step="10" value={Math.round(zoom * 100)} oninput={(e) => setZoom(+e.currentTarget.value / 100)} aria-label={t("Zoom")} />
    <button class="icon-btn ghost" onclick={() => setZoom(zoom + 0.1)} aria-label={t("Aumentar zoom")} disabled={zoom >= 2}><Plus size={14} /></button>
    <span class="pct">{Math.round(zoom * 100)}%</span>
  </footer>
</div>

{#if askClose}
  <Modal onclose={cancelAsk} label={t("Salvar alterações em {titulo}?", { titulo: meta.title })} width={440}>
    <h2 class="dlg-title">{t("Salvar alterações em {titulo}?", { titulo: meta.title })}</h2>
    <p class="dlg-text">{t("Se você não salvar, as alterações serão perdidas.")}</p>
    <div class="dlg-actions">
      <button class="btn btn-danger" onclick={() => void discardAndClose()}>{t("Não salvar")}</button>
      <span class="grow"></span>
      <button class="btn" onclick={cancelAsk}>{t("Cancelar")}</button>
      <!-- svelte-ignore a11y_autofocus -->
      <button class="btn btn-primary" onclick={() => void saveAndClose()} autofocus>{t("Salvar")}</button>
    </div>
  </Modal>
{/if}

{#if diskAsk}
  {@const done = diskAsk}
  <Modal onclose={() => done(null)} label={t("O arquivo mudou no disco")} width={460}>
    <h2 class="dlg-title">{t("O arquivo mudou no disco")}</h2>
    <p class="dlg-text">{t("Outro programa alterou {titulo} depois que ele foi aberto aqui. Salvar por cima apaga essas mudanças.", { titulo: meta.title })}</p>
    <div class="dlg-actions">
      <button class="btn btn-danger" onclick={() => done("overwrite")}>{t("Sobrescrever")}</button>
      <span class="grow"></span>
      <button class="btn" onclick={() => done(null)}>{t("Cancelar")}</button>
      <!-- svelte-ignore a11y_autofocus -->
      <button class="btn btn-primary" onclick={() => done("saveAs")} autofocus>{t("Salvar como…")}</button>
    </div>
  </Modal>
{/if}

<style>
  .writer {
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--bg);
    color: var(--text);
  }

  .bar,
  .status {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 12px;
    background: var(--bg-sidebar);
    flex: none;
  }

  .bar {
    border-bottom: 1px solid var(--border);
  }

  .status {
    border-top: 1px solid var(--border);
    font-size: 12.5px;
    color: var(--text-muted);
    padding-block: 3px;
  }

  .title {
    font-weight: 600;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .bar .btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .grow {
    flex: 1;
  }

  .banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--warn-border);
    background: var(--warn-bg);
    color: var(--warn-text);
    font-size: 13px;
  }

  .banner.info {
    border-bottom-color: var(--border);
    background: var(--bg-subtle);
    color: var(--text);
  }

  .banner .icon-btn {
    width: 24px;
    height: 24px;
    flex: none;
  }

  .scroll {
    flex: 1;
    overflow: auto;
    background: var(--bg-subtle);
  }

  .failure {
    margin: 40px auto;
    max-width: 520px;
    text-align: center;
    color: var(--text-muted);
  }

  .desk {
    display: flex;
    justify-content: center;
    align-items: flex-start;
    gap: 16px;
    padding: 24px 16px 48px;
    width: max-content;
    min-width: 100%;
    box-sizing: border-box;
  }

  /* A folha é sempre papel branco, também no tema escuro (como no Word). */
  .page {
    flex: none;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    background: #fff;
    color: #000;
    color-scheme: light;
    box-shadow: 0 1px 3px rgb(0 0 0 / 0.18);
    font-family: "Calibri", "Carlito", "Segoe UI", sans-serif;
    font-size: 11pt;
    line-height: 1.15;
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
    overflow-wrap: break-word;
  }

  .w-body {
    flex: 1;
  }

  .w-header,
  .w-footer {
    opacity: 0.45;
  }

  .w-header:not(:empty) {
    margin-bottom: 18pt;
  }

  .w-footer:not(:empty) {
    margin-top: 18pt;
  }

  .w-notes {
    margin: 18pt 0 0;
    padding: 6pt 0 0 18pt;
    border-top: 0.5pt solid #999;
    font-size: 9pt;
  }

  .page :global(.w-p) {
    margin: 0;
    white-space: pre-wrap;
    min-height: 1lh;
  }

  .page :global(.w-list) {
    display: inline-block;
    text-indent: 0;
    padding-right: 0.4em;
    box-sizing: border-box;
    white-space: pre;
  }

  .page :global(.w-link) {
    color: inherit;
    cursor: pointer;
  }

  .page :global(.w-img) {
    max-width: 100%;
    object-fit: contain;
    vertical-align: bottom;
  }

  .page :global(.w-img.broken) {
    outline: 1px dashed #999;
  }

  .page :global(.w-kept) {
    background: rgb(0 0 0 / 0.06);
    border-radius: 2px;
  }

  .page :global(.w-kept.empty) {
    color: #666;
    font-style: italic;
  }

  .page :global(.w-kept-block) {
    position: relative;
    margin: 4pt 0;
    padding: 6pt 8pt;
    border: 1px dashed #aaa;
    border-radius: 4px;
  }

  .page :global(.w-kept-tag) {
    display: block;
    font: 600 8pt var(--font);
    color: #666;
    margin-bottom: 2pt;
  }

  .page :global(.w-locked) {
    background-image: linear-gradient(90deg, rgb(217 119 6 / 0.5) 2px, transparent 2px);
    background-repeat: no-repeat;
  }

  .page :global(.w-page-break),
  .page :global(.w-section),
  .page :global(.w-col-break) {
    display: block;
    margin: 6pt 0;
    border-top: 1px dashed #999;
    font: 8pt var(--font);
    color: #888;
    text-align: center;
    text-indent: 0;
    line-height: 1.6;
  }

  .page :global(.w-comment-ref) {
    display: inline-block;
    width: 0;
    height: 1em;
    border-left: 2px solid #e0a800;
    vertical-align: text-bottom;
  }

  .page :global(.w-note sup) {
    font-size: 0.65em;
  }

  .page :global(.w-table) {
    border-collapse: collapse;
    table-layout: fixed;
    margin: 0;
  }

  .page :global(.w-cell) {
    padding: 0 5.4pt;
    overflow-wrap: anywhere;
  }

  .page :global(ins),
  .page :global(del) {
    text-decoration-thickness: 1px;
  }

  .comments {
    flex: none;
    width: 220px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    font-size: 12.5px;
  }

  .comment {
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-left: 3px solid #e0a800;
    border-radius: var(--radius-sm);
    background: var(--bg);
  }

  .comment time {
    margin-left: 6px;
    color: var(--text-muted);
  }

  .comment p {
    margin: 4px 0 0;
    white-space: pre-wrap;
  }

  .state.dirty {
    color: var(--warn-text);
  }

  .state.dirty::before {
    content: "● ";
  }

  .zoom {
    width: 110px;
  }

  .pct {
    width: 40px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  .status .icon-btn {
    width: 24px;
    height: 24px;
  }

  .dlg-title {
    margin: 0 0 8px;
    font-size: 18px;
    font-weight: 600;
  }

  .dlg-text {
    margin: 0 0 20px;
    color: var(--text-muted);
  }

  .dlg-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }
</style>
