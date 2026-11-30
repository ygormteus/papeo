<script lang="ts">
  import { onMount, tick } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
  import { Minus, Plus, RotateCw, MoveHorizontal, Maximize, PanelLeft, Search, Printer, Download } from "@lucide/svelte";
  import {
    PDF_WORKER_FAILED,
    isMac,
    isWindows,
    pdfApi,
    type PdfLink,
    type PdfMeta,
    type PdfOutlineItem,
    type PdfRect,
  } from "./api";
  import { setLang, t } from "./i18n.svelte";
  import Page from "./pdf/Page.svelte";
  import SearchBar from "./pdf/SearchBar.svelte";
  import PrintView from "./pdf/PrintView.svelte";
  import Sidebar from "./pdf/Sidebar.svelte";
  import { createPageData } from "./pdf/data";
  import { PAD, boxPoint, buildLayout, clampZoom, pageAt, pageBox, scaleBand } from "./pdf/layout";
  import { PdfSearch, type PdfHit } from "./pdf/search.svelte";

  // Janela de um PDF (spec 36, tarefas 2 e 3): rolagem contínua virtual. Só as
  // páginas a ±1 tela da área visível existem no DOM (e têm imagem, texto
  // selecionável, links e realces da busca), mais o painel lateral e a busca.

  let meta = $state<PdfMeta>({
    title: "",
    path: null,
    pages: [],
    lang: "pt",
    position: null,
    signed: false,
    attachment: false,
    edit: { rev: 0, pages: [], canUndo: false, canRedo: false, modified: false },
  });
  let zoom = $state(1);
  let rot = $state(0);
  let scrollTop = $state(0);
  let viewW = $state(800);
  let viewH = $state(600);
  let dpr = $state(window.devicePixelRatio || 1);
  let failure = $state<string | null>(null);
  let pageInput = $state("1");
  let editing = false;
  let theme = $state("light");
  let scroller: HTMLDivElement | undefined = $state();
  let inner: HTMLDivElement | undefined = $state();
  let side = $state(false);
  let outline = $state.raw<PdfOutlineItem[]>([]);
  /** Aviso curto da barra (cópia salva, erro). */
  let notice = $state("");
  let noticeTimer: ReturnType<typeof setTimeout> | undefined;
  /** Impressão (R6): pergunta acima de 300 páginas, depois a preparação. */
  let printAsk = $state(false);
  let printUrls = $state.raw<string[]>([]);
  let printDone = $state(0);
  let printing = $state(false);
  let printGen = $state(0);
  /** A posição já foi restaurada (antes disso não se grava nada, R9). */
  let restored = $state(false);

  const label = (() => {
    try {
      return getCurrentWebviewWindow().label;
    } catch {
      return "pdf-1";
    }
  })();
  const base = isWindows ? "http://papeo-pdf.localhost" : "papeo-pdf://localhost";
  const mock = () => (window as { __PAPEO_PDF_MOCK?: (p: number, w: number, h: number) => string }).__PAPEO_PDF_MOCK;

  const layout = $derived(buildLayout(meta.pages, zoom, rot));
  const innerW = $derived(Math.max(viewW, layout.maxW + PAD * 2));
  const visible = $derived.by(() => {
    const out: number[] = [];
    if (!meta.pages.length) return out;
    const a = pageAt(layout.tops, Math.max(0, scrollTop - viewH));
    const b = pageAt(layout.tops, scrollTop + viewH * 2);
    for (let i = a; i <= b; i++) out.push(i);
    return out;
  });
  const current = $derived(meta.pages.length ? pageAt(layout.tops, scrollTop + viewH / 2) : 0);

  const pageData = createPageData();
  const search = new PdfSearch(() => current, reveal);
  const NO_MARKS: { r: PdfRect; cur: boolean }[] = [];

  /** Realces da busca na página `i` (o resultado atual marcado). */
  function marksFor(i: number) {
    const ids = search.byPage.get(i);
    if (!ids) return NO_MARKS;
    const out: { r: PdfRect; cur: boolean }[] = [];
    for (const id of ids) for (const r of search.hits[id].rects) out.push({ r, cur: id === search.index });
    return out;
  }

  /** Rola até centralizar o 1º retângulo do resultado. */
  function reveal(hit: PdfHit) {
    const el = scroller;
    const p = meta.pages[hit.page];
    const r = hit.rects[0];
    if (!el || !p || !r) return;
    const c = boxPoint(p, zoom, rot, (r[0] + r[2]) / 2, (r[1] + r[3]) / 2);
    const b = pageBox(p, zoom, rot);
    el.scrollTop = Math.max(0, layout.tops[hit.page] + c.y - el.clientHeight / 2);
    el.scrollLeft = Math.max(0, (innerW - b.w) / 2 + c.x - el.clientWidth / 2);
    scrollTop = el.scrollTop;
  }

  function openLink(page: number, l: PdfLink, n: number) {
    if (l.page !== undefined && l.page !== null) goTo(l.page + 1);
    else if (l.uri) pdfApi.openLink(page, n).catch(() => {});
    // O foco não fica no botão do link (as teclas de rolagem voltam a valer).
    scroller?.focus();
  }

  function closeSearch() {
    search.close();
    scroller?.focus();
  }

  $effect(() => {
    document.documentElement.dataset.theme = theme;
  });
  $effect(() => {
    document.title = meta.title;
  });
  $effect(() => {
    const c = current + 1;
    if (!editing) pageInput = String(c);
  });

  function url(i: number): string {
    const m = mock();
    const p = meta.pages[i];
    if (m) return m(i, p.w, p.h);
    return `${base}/${label}/${i}/${scaleBand(zoom, dpr, p)}.png`;
  }
  // ---- imprimir, salvar cópia, posição ----

  const PRINT_WARN = 300;
  /** Ações que mostram que o diálogo de impressão já fechou. */
  const PRINT_DONE_EVENTS = ["pointerdown", "keydown", "wheel"] as const;
  function say(text: string) {
    notice = text;
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => (notice = ""), 6000);
  }
  function printUrl(i: number, scale: number): string {
    const m = mock();
    const p = meta.pages[i];
    if (m) return m(i, p.w, p.h);
    return `${base}/${label}/${i}/${scale}.png`;
  }
  function askPrint() {
    if (printing || !meta.pages.length || failure) return;
    if (meta.pages.length > PRINT_WARN) printAsk = true;
    else startPrint();
  }
  /** Monta as páginas (≈150 dpi; acima de 300 páginas, menos) e imprime. */
  function startPrint() {
    printAsk = false;
    const scale = meta.pages.length > PRINT_WARN ? 1.5 : 2;
    printGen++;
    printDone = 0;
    printing = true;
    // Por página, a maior escala que caiba no teto de pixels (até `scale`).
    printUrls = meta.pages.map((p, i) => printUrl(i, Math.min(scale, scaleBand(scale, 1, p))));
  }
  function cancelPrint() {
    printGen++;
    printing = false;
    printUrls = [];
    scroller?.focus();
  }
  async function printReady() {
    const gen = printGen;
    await tick();
    if (gen !== printGen) return;
    printing = false;
    try {
      await pdfApi.print();
      // Reserva para quando `afterprint` não vem (impressão nativa do
      // macOS): a visão some na próxima ação da pessoa na janela (com o
      // diálogo de impressão aberto a janela não recebe nenhuma).
      const done = () => {
        for (const ev of PRINT_DONE_EVENTS) window.removeEventListener(ev, done, true);
        if (gen === printGen && !printing) printUrls = [];
      };
      for (const ev of PRINT_DONE_EVENTS) window.addEventListener(ev, done, true);
    } catch {
      say(t("Não foi possível preparar a impressão."));
      printUrls = [];
    }
  }
  function printFailed() {
    printing = false;
    printUrls = [];
    say(t("Não foi possível preparar a impressão."));
  }
  let saving = false;
  async function saveCopy() {
    if (saving) return;
    saving = true;
    try {
      const path = await pdfApi.saveCopy();
      if (path) say(t("Cópia salva em {path}", { path }));
    } catch (e) {
      say(
        e === "noSource"
          ? t("Este PDF não tem arquivo de origem para copiar.")
          : e === "exists"
            ? t("Já existe um arquivo com esse nome. Escolha outro.")
            : t("Não foi possível salvar a cópia."),
      );
    } finally {
      saving = false;
    }
  }
  // Grava a posição um instante depois de a pessoa parar (R9): a página no
  // topo da área visível (a que `goTo` põe no topo ao restaurar) e só se
  // mudou desde a abertura (PDF só aberto não entra no arquivo).
  const topPage = $derived(meta.pages.length ? pageAt(layout.tops, scrollTop + PAD) : 0);
  let opened = "";
  let moved = false;
  $effect(() => {
    const page = topPage;
    const z = zoom;
    if (!restored || !meta.path) return;
    const at = `${page}@${z}`;
    if (!opened) opened = at;
    // Depois de a pessoa sair do ponto de abertura, voltar a ele também grava.
    if (at !== opened) moved = true;
    if (!moved) return;
    const timer = setTimeout(() => pdfApi.position(page, z).catch(() => {}), 1000);
    return () => clearTimeout(timer);
  });

  /** Miniatura: mesma URL, na escala 0.25. */
  function thumbUrl(i: number): string {
    const m = mock();
    const p = meta.pages[i];
    if (m) return m(i, p.w, p.h);
    return `${base}/${label}/${i}/0.25.png`;
  }

  // ---- zoom e navegação ----

  /** Troca zoom/rotação mantendo o ponto de leitura (página + deslocamento relativo) sob `py`. */
  async function relayout(change: () => void, py = viewH / 2, px = viewW / 2) {
    const el = scroller;
    if (!el || !meta.pages.length) {
      change();
      return;
    }
    const y = el.scrollTop + py;
    const i = pageAt(layout.tops, y);
    const h = pageBox(meta.pages[i], zoom, rot).h;
    const rel = h > 0 ? (y - layout.tops[i]) / h : 0;
    const xr = innerW > 0 ? (el.scrollLeft + px) / innerW : 0.5;
    change();
    await tick();
    const nh = pageBox(meta.pages[i], zoom, rot).h;
    el.scrollTop = layout.tops[i] + rel * nh - py;
    el.scrollLeft = xr * innerW - px;
    scrollTop = el.scrollTop;
  }

  function setZoom(z: number, py?: number, px?: number) {
    const nz = clampZoom(z);
    if (Math.abs(nz - zoom) < 1e-6) return;
    void relayout(() => (zoom = nz), py, px);
  }
  const step = (f: number) => setZoom(zoom * f);

  function fitWidth() {
    const widest = Math.max(1, ...meta.pages.map((p) => pageBox(p, 1, rot).w));
    setZoom((viewW - PAD * 2 - 2) / widest);
  }
  function fitPage() {
    const p = meta.pages[current];
    if (!p) return;
    const b = pageBox(p, 1, rot);
    setZoom(Math.min((viewW - PAD * 2 - 2) / b.w, (viewH - PAD * 2) / b.h));
  }
  function rotate() {
    void relayout(() => (rot = (rot + 90) % 360));
  }

  function goTo(n: number) {
    const el = scroller;
    if (!el || !meta.pages.length) return;
    const i = Math.min(meta.pages.length - 1, Math.max(0, Math.round(n) - 1));
    el.scrollTop = layout.tops[i] - PAD / 2;
    scrollTop = el.scrollTop;
  }
  function commitPage() {
    editing = false;
    const n = parseInt(pageInput, 10);
    if (Number.isFinite(n)) goTo(n);
    else pageInput = String(current + 1);
  }

  function onwheel(e: WheelEvent) {
    if (!(e.ctrlKey || e.metaKey) || !scroller) return;
    e.preventDefault();
    const r = scroller.getBoundingClientRect();
    const dy = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
    setZoom(zoom * Math.exp(-Math.max(-120, Math.min(120, dy)) * 0.0025), e.clientY - r.top, e.clientX - r.left);
  }

  function onkeydown(e: KeyboardEvent) {
    const mod = isMac ? e.metaKey : e.ctrlKey;
    const key = e.key;
    if (mod && key.toLowerCase() === "w") {
      e.preventDefault();
      void pdfApi.close();
      return;
    }
    if (mod && (key === "=" || key === "+")) {
      e.preventDefault();
      step(1.25);
      return;
    }
    if (mod && (key === "-" || key === "_")) {
      e.preventDefault();
      step(0.8);
      return;
    }
    if (mod && key === "0") {
      e.preventDefault();
      setZoom(1);
      return;
    }
    if (mod && key.toLowerCase() === "p") {
      e.preventDefault();
      askPrint();
      return;
    }
    if (mod && key.toLowerCase() === "s") {
      e.preventDefault();
      void saveCopy();
      return;
    }
    if (mod && key.toLowerCase() === "f") {
      e.preventDefault();
      search.show();
      return;
    }
    if (key === "Escape" && search.open) {
      e.preventDefault();
      closeSearch();
      return;
    }
    const target = e.target instanceof Element ? e.target : null;
    // Ctrl/⌘+A seleciona só o texto das páginas (nos campos, o nativo).
    if (mod && key.toLowerCase() === "a" && !target?.closest("input, textarea") && inner) {
      e.preventDefault();
      getSelection()?.selectAllChildren(inner);
      return;
    }
    // Rolagem pelo teclado: nunca com Ctrl/⌘/Alt (Ctrl+C e afins ficam nativos).
    if (target?.closest("input, button, select, textarea") || !scroller || mod || e.altKey) return;
    const el = scroller;
    const page = el.clientHeight * 0.9;
    const move = (dy: number) => {
      e.preventDefault();
      el.scrollTop += dy;
    };
    if (key === "PageDown" || (key === " " && !e.shiftKey)) move(page);
    else if (key === "PageUp" || (key === " " && e.shiftKey)) move(-page);
    else if (key === "ArrowDown") move(48);
    else if (key === "ArrowUp") move(-48);
    else if (key === "ArrowRight") {
      e.preventDefault();
      el.scrollLeft += 48;
    } else if (key === "ArrowLeft") {
      e.preventDefault();
      el.scrollLeft -= 48;
    } else if (key === "Home") {
      e.preventDefault();
      el.scrollTop = 0;
    } else if (key === "End") {
      e.preventDefault();
      el.scrollTop = el.scrollHeight;
    }
  }

  const failureText = $derived(
    failure === "timeout"
      ? t("Este PDF não pôde ser exibido: o leitor demorou demais.")
      : failure === "memory"
        ? t("Este PDF não pôde ser exibido: faltou memória.")
        : failure
          ? t("Este PDF não pôde ser exibido: o leitor parou.")
          : "",
  );

  /** Abre ajustado à largura, sem passar de 100%. */
  function fitWidthInitial() {
    const widest = Math.max(1, ...meta.pages.map((p) => p.w));
    zoom = clampZoom(Math.min(1, (viewW - PAD * 2 - 2) / widest));
  }

  onMount(() => {
    const dark = window.matchMedia("(prefers-color-scheme: dark)");
    const onScheme = (e: MediaQueryListEvent) => (theme = e.matches ? "dark" : "light");
    theme = dark.matches ? "dark" : "light";
    dark.addEventListener("change", onScheme);
    const el = scroller!;
    el.addEventListener("wheel", onwheel, { passive: false });
    viewW = el.clientWidth;
    viewH = el.clientHeight;
    const ro = new ResizeObserver(() => {
      viewW = el.clientWidth;
      viewH = el.clientHeight;
      dpr = window.devicePixelRatio || 1;
    });
    ro.observe(el);
    // Outro monitor, outra densidade: o tamanho em CSS px não muda.
    let dppx: MediaQueryList | undefined;
    const onDpr = () => {
      dpr = window.devicePixelRatio || 1;
      watchDpr();
    };
    const watchDpr = () => {
      dppx?.removeEventListener("change", onDpr);
      dppx = window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`);
      dppx.addEventListener("change", onDpr);
    };
    watchDpr();
    let unlisten: (() => void) | undefined;
    listen<string>(PDF_WORKER_FAILED, (e) => (failure = e.payload || "crashed")).then((fn) => (unlisten = fn));
    pdfApi
      .meta()
      .then(async (m) => {
        setLang(m.lang);
        meta = m;
        const pos = m.position;
        if (pos && pos.page < m.pages.length) {
          // Volta onde a pessoa parou (R9).
          zoom = clampZoom(pos.zoom);
          await tick();
          goTo(pos.page + 1);
        } else if (m.pages.length) fitWidthInitial();
        restored = true;
      })
      .catch(() => (failure = "crashed"));
    // Sumário: pedido uma vez; a aba só existe se o PDF tiver marcadores.
    pdfApi
      .outline()
      .then((o) => (outline = o))
      .catch(() => {});
    el.focus();
    return () => {
      dark.removeEventListener("change", onScheme);
      el.removeEventListener("wheel", onwheel);
      ro.disconnect();
      dppx?.removeEventListener("change", onDpr);
      unlisten?.();
    };
  });
</script>

<svelte:window {onkeydown} oncontextmenu={(e) => e.preventDefault()} onafterprint={() => (printUrls = [])} />

<div class="pdf">
  <div class="bar" role="toolbar" aria-label={t("Ferramentas do leitor de PDF")}>
    <button
      aria-label={t("Painel lateral")}
      title={t("Painel lateral")}
      aria-pressed={side}
      class:on={side}
      onclick={() => (side = !side)}
    >
      <PanelLeft size={16} />
    </button>
    <span class="name" title={meta.path ?? meta.title}>{meta.title}</span>
    <span class="grow"></span>
    <button
      aria-label={t("Buscar no documento")}
      title={t("Buscar no documento")}
      aria-pressed={search.open}
      class:on={search.open}
      onclick={() => (search.open ? closeSearch() : search.show())}
    >
      <Search size={16} />
    </button>
    <button aria-label={t("Imprimir")} title={t("Imprimir")} onclick={askPrint} disabled={printing}>
      <Printer size={16} />
    </button>
    <button aria-label={t("Salvar uma cópia")} title={t("Salvar uma cópia")} onclick={() => void saveCopy()}>
      <Download size={16} />
    </button>
    <span class="sep"></span>
    <input
      class="pg"
      type="number"
      min="1"
      max={meta.pages.length}
      aria-label={t("Ir para a página")}
      title={t("Ir para a página")}
      bind:value={pageInput}
      onfocus={() => (editing = true)}
      onblur={commitPage}
      onkeydown={(e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          (e.currentTarget as HTMLInputElement).blur();
          scroller?.focus();
        }
      }}
    />
    <span class="muted">{t("de {n}", { n: meta.pages.length })}</span>
    <span class="sep"></span>
    <button aria-label={t("Diminuir zoom")} title={t("Diminuir zoom")} onclick={() => step(0.8)}><Minus size={16} /></button>
    <span class="zoom" aria-live="polite">{Math.round(zoom * 100)}%</span>
    <button aria-label={t("Aumentar zoom")} title={t("Aumentar zoom")} onclick={() => step(1.25)}><Plus size={16} /></button>
    <button aria-label={t("Ajustar à largura")} title={t("Ajustar à largura")} onclick={fitWidth}><MoveHorizontal size={16} /></button>
    <button aria-label={t("Ajustar à página")} title={t("Ajustar à página")} onclick={fitPage}><Maximize size={16} /></button>
    <button aria-label={t("Girar 90°")} title={t("Girar 90°")} onclick={rotate}><RotateCw size={16} /></button>
  </div>

  {#if failure}
    <div class="warn" role="alert">{failureText}</div>
  {/if}
  {#if printAsk}
    <div class="warn" role="alert">
      <span>{t("Este PDF tem {n} páginas. Imprimir pode demorar e usar muita memória.", { n: meta.pages.length })}</span>
      <button class="text" onclick={startPrint}>{t("Imprimir mesmo assim")}</button>
      <button class="text" onclick={() => ((printAsk = false), scroller?.focus())}>{t("Cancelar")}</button>
    </div>
  {/if}
  {#if printing}
    <div class="note" role="status">
      <span>{t("Preparando a impressão… {done} de {n}", { done: printDone, n: printUrls.length })}</span>
      <button class="text" onclick={cancelPrint}>{t("Cancelar")}</button>
    </div>
  {:else if notice}
    <div class="note" role="status">{notice}</div>
  {/if}

  <div class="body">
  {#if side}
    <Sidebar pages={meta.pages} {rot} {current} {outline} {thumbUrl} ongo={(i) => {
      goTo(i + 1);
      scroller?.focus();
    }} />
  {/if}
  <div
    class="scroller"
    bind:this={scroller}
    tabindex="-1"
    role="document"
    aria-label={t("Documento PDF")}
    onscroll={(e) => (scrollTop = e.currentTarget.scrollTop)}
  >
    <div class="inner" bind:this={inner} style:width="{innerW}px" style:height="{layout.total}px">
      {#each visible as i (i)}
        {@const p = meta.pages[i]}
        {@const b = pageBox(p, zoom, rot)}
        <div class="slot" style:top="{layout.tops[i]}px" style:left="{(innerW - b.w) / 2}px">
          <Page
            url={url(i)}
            w={b.w}
            h={b.h}
            iw={p.w * zoom}
            ih={p.h * zoom}
            {rot}
            label={t("Página {n}", { n: i + 1 })}
            index={i}
            {zoom}
            load={pageData}
            marks={marksFor(i)}
            onlink={openLink}
          />
        </div>
      {/each}
    </div>
  </div>
  {#if search.open}
    <SearchBar {search} onclose={closeSearch} />
  {/if}
  </div>
</div>

{#if printUrls.length}
  {#key printGen}
    <PrintView
      urls={printUrls}
      onprogress={(n) => (printDone = n)}
      onready={() => void printReady()}
      onfail={printFailed}
    />
  {/key}
{/if}

<style>
  .pdf {
    display: flex;
    flex-direction: column;
    height: 100vh;
    background: var(--bg-subtle);
    color: var(--text);
    font-family: var(--font);
    font-size: 13px;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 6px 10px;
    background: var(--bg);
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }
  .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .grow {
    flex: 1;
  }
  .sep {
    width: 1px;
    height: 18px;
    background: var(--border);
    margin: 0 6px;
  }
  .muted {
    color: var(--text-muted);
    margin-left: 4px;
    white-space: nowrap;
  }
  .zoom {
    min-width: 46px;
    text-align: center;
    font-variant-numeric: tabular-nums;
  }
  .pg {
    width: 52px;
    text-align: center;
    padding: 3px 4px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    appearance: textfield;
  }
  .pg::-webkit-inner-spin-button,
  .pg::-webkit-outer-spin-button {
    display: none;
  }
  button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text);
    cursor: pointer;
  }
  button:hover {
    background: var(--bg-hover);
  }
  button.on {
    background: var(--bg-hover);
    color: var(--accent);
  }
  .note {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 14px;
    background: var(--bg);
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
    overflow-wrap: anywhere;
  }
  button.text {
    width: auto;
    padding: 2px 8px;
    color: var(--accent);
  }
  @media print {
    .pdf {
      display: none;
    }
    :global(html),
    :global(body) {
      height: auto !important;
      overflow: visible !important;
      background: #fff !important;
    }
  }
  .warn {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
    padding: 8px 14px;
    background: var(--warn-bg);
    color: var(--warn-text);
    border-bottom: 1px solid var(--warn-border);
    flex-shrink: 0;
  }
  .body {
    position: relative;
    display: flex;
    flex: 1;
    min-height: 0;
  }
  .scroller {
    flex: 1;
    min-width: 0;
    min-height: 0;
    overflow: auto;
    outline: none;
  }
  .inner {
    position: relative;
  }
  .slot {
    position: absolute;
  }
</style>
