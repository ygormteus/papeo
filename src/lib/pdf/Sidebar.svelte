<script lang="ts">
  import { tick, untrack } from "svelte";
  import {
    ArrowDown,
    ArrowUp,
    ChevronRight,
    Copy,
    FileInput,
    FileOutput,
    FilePlus2,
    FileUp,
    RotateCcw,
    RotateCw,
    Trash2,
  } from "@lucide/svelte";
  import { t } from "../i18n.svelte";
  import { pdfApi, type PdfOutlineItem, type PdfProtect, type PdfProtection } from "../api";
  import { PERM_REASON, can } from "./protection";
  import { dropAt, dropTo, isNoop, moved, pick, stepTo } from "./pages";
  import Thumb from "./Thumb.svelte";
  import AnnotList from "./AnnotList.svelte";
  import type { PdfEditor } from "./editor.svelte";
  import { pageAt, thumbLayout, thumbSize } from "./layout";

  // Painel lateral (spec 36 R4): miniaturas virtualizadas (só as visíveis no
  // painel pedem imagem) e, se o PDF tiver, o sumário em árvore recolhível.
  let { pages, rot, current, outline, thumbUrl, ongo, editor, rev, onannot, onsay, protection, onprotect }: {
    pages: { w: number; h: number }[];
    /** Giro do documento (graus), seguido pelas miniaturas. */
    rot: number;
    /** Página corrente (base 0), marcada e mantida à vista. */
    current: number;
    outline: PdfOutlineItem[];
    thumbUrl: (page: number) => string;
    /** Leva à página (base 0). */
    ongo: (page: number, keepFocus?: boolean) => void;
    /** Anotações do documento (spec 37 R13) e a versão delas. */
    editor: PdfEditor;
    rev: number;
    /** Leva à anotação e a seleciona. */
    onannot: (page: number, index: number) => void;
    /** Aviso curto na barra (páginas extraídas, erro). */
    onsay: (text: string) => void;
    /** Proteção do PDF (spec 46 R8): sem "montar páginas", as ferramentas
     *  de página ficam desativadas. */
    protection: PdfProtection | null;
    /** Proteção da cópia de "Extrair páginas" (R15); `null` se cancelou. */
    onprotect: (title: string) => Promise<PdfProtect | null>;
  } = $props();
  const canPages = $derived(can(protection, "assemble"));
  const busy = $derived(editor.busy || !canPages);

  // ---- páginas no modo de edição (spec 37 R24, R25) ----

  /** Páginas escolhidas (posições, em ordem). */
  let sel = $state<number[]>([]);
  let anchor = -1;
  // Fora do modo de edição ou com páginas a menos, a escolha some.
  $effect(() => {
    const n = pages.length;
    const on = editor.on;
    untrack(() => {
      if (!on) sel = [];
      else if (sel.some((p) => p >= n)) sel = sel.filter((p) => p < n);
    });
  });
  /** As escolhidas, ou a página corrente. */
  const target = $derived(sel.length ? sel : [Math.min(current, Math.max(0, pages.length - 1))]);

  function choose(i: number, e: MouseEvent) {
    if (editor.on) {
      const mode = e.shiftKey ? "range" : e.ctrlKey || e.metaKey ? "toggle" : "one";
      sel = pick(sel, anchor, i, mode);
      if (mode !== "range") anchor = i;
    }
    // No modo de edição o foco fica nas miniaturas (Delete, Alt+↑/↓).
    ongo(i, editor.on);
  }

  async function rotatePages(quarters: 1 | 3) {
    await editor.rotatePages(target, quarters);
  }
  async function deletePages() {
    if (target.length >= pages.length) return;
    if (await editor.deletePages(target)) sel = [];
  }
  async function duplicatePages() {
    if (await editor.duplicatePages(target)) sel = [];
  }
  async function move(to: number, chosen = target) {
    if (isNoop(chosen, to)) return;
    if (await editor.movePages(chosen, to)) {
      sel = moved(chosen, to);
      ongo(sel[0], true);
      // O foco acompanha a página movida (teclado e leitor de tela).
      await tick();
      list?.querySelector<HTMLElement>(`[data-index="${sel[0]}"]`)?.focus();
    }
  }
  function step(dir: -1 | 1) {
    const to = stepTo(target, pages.length, dir);
    if (to !== null) void move(to);
  }
  /** Depois da última escolhida (ou da corrente). */
  const after = $derived(target[target.length - 1] + 1);
  async function insertBlank() {
    const near = pages[after - 1] ?? pages[0] ?? { w: 595, h: 842 };
    if (await editor.insertBlank(after, near.w, near.h)) {
      sel = [after];
      ongo(after, true);
    }
  }
  /** Páginas de outro PDF depois das escolhidas ou, com `before`, antes
   *  da primeira (R25). */
  async function insertFrom(before = false) {
    if (await editor.insertFrom(before ? target[0] : after)) sel = [];
  }
  let extracting = false;
  async function extract() {
    if (extracting) return;
    extracting = true;
    try {
      const protect = await onprotect(t("Extrair páginas"));
      if (!protect) return;
      const path = await pdfApi.extract(target, protect);
      if (path) onsay(t("Páginas salvas em {path}", { path }));
    } catch (e) {
      onsay(
        e === "exists"
          ? t("Já existe um arquivo com esse nome. Escolha outro.")
          : e === "openElsewhere"
            ? t("Esse arquivo está aberto em outra janela do Papeo. Feche-a ou escolha outro nome.")
            : e === "extractOwnFile"
              ? t("As páginas extraídas precisam de outro nome: este é o arquivo aberto.")
              : e === "ownerRequired"
                ? t("Mudar a proteção pede a senha de dono (Desbloquear permissões…).")
                : e === "permAssemble"
                  ? t(PERM_REASON.assemble)
                  : t("Não foi possível extrair as páginas."),
      );
    } finally {
      extracting = false;
    }
  }

  /** Arrastar miniaturas para reordenar: começa depois de alguns pixels. */
  let drag = $state<{ list: number[]; y0: number; active: boolean; drop: number; id: number } | null>(null);
  /** O clique que termina um arrasto não escolhe página. */
  let dragged = false;
  function dragStart(i: number, e: PointerEvent) {
    if (!editor.on || !canPages || e.button !== 0 || e.shiftKey || e.ctrlKey || e.metaKey) return;
    drag = { list: sel.includes(i) ? sel : [i], y0: e.clientY, active: false, drop: i, id: e.pointerId };
  }
  function dragMove(e: PointerEvent) {
    const d = drag;
    if (!d || e.pointerId !== d.id || !list) return;
    if (!d.active && Math.abs(e.clientY - d.y0) < 6) return;
    d.active = true;
    const box = list.getBoundingClientRect();
    // Perto da borda, a lista rola.
    if (e.clientY < box.top + 24) list.scrollTop -= 12;
    else if (e.clientY > box.bottom - 24) list.scrollTop += 12;
    listTop = list.scrollTop;
    d.drop = dropAt(tl.tops, tl.heights, e.clientY - box.top + list.scrollTop);
  }
  function dragEnd(e: PointerEvent) {
    const d = drag;
    if (!d || e.pointerId !== d.id) return;
    drag = null;
    if (!d.active) return;
    dragged = true;
    setTimeout(() => (dragged = false), 0);
    void move(dropTo(d.list, d.drop), d.list);
  }
  function onkeys(e: KeyboardEvent) {
    if (!editor.on || !canPages) return;
    if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      void deletePages();
    } else if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
      e.preventDefault();
      step(e.key === "ArrowUp" ? -1 : 1);
    }
  }

  let tab = $state<"thumbs" | "outline" | "annots">("thumbs");
  const active = $derived(tab === "outline" && !outline.length ? "thumbs" : tab);

  let list: HTMLDivElement | undefined = $state();
  let listTop = $state(0);
  let listH = $state(400);
  const tl = $derived(thumbLayout(pages, rot));
  const visible = $derived.by(() => {
    const out: number[] = [];
    if (!pages.length) return out;
    const a = pageAt(tl.tops, Math.max(0, listTop - listH * 0.5));
    const b = pageAt(tl.tops, listTop + listH * 1.5);
    for (let i = a; i <= b; i++) out.push(i);
    return out;
  });

  // Mantém a página corrente à vista ao rolar o documento (e ao abrir a aba).
  $effect(() => {
    const el = list;
    const i = current;
    const top = tl.tops[i];
    if (active !== "thumbs" || !el || top === undefined) return;
    const bottom = top + tl.heights[i];
    const st = el.scrollTop;
    const h = el.clientHeight;
    if (top < st + 4 || bottom > st + h - 4) el.scrollTop = Math.max(0, top - (h - tl.heights[i]) / 2);
    listTop = el.scrollTop;
  });

  let expanded = $state<Record<string, boolean>>({});
  const isOpen = (key: string, depth: number) => expanded[key] ?? depth < 1;
  const toggle = (key: string, depth: number) => (expanded[key] = !isOpen(key, depth));
</script>

{#snippet nodes(items: PdfOutlineItem[], depth: number, path: string)}
  {#each items as it, n (n)}
    {@const key = `${path}.${n}`}
    {@const open = isOpen(key, depth)}
    <div class="row" style:padding-left="{4 + depth * 14}px">
      {#if it.children.length}
        <button
          type="button"
          class="tg"
          aria-expanded={open}
          aria-label={open ? t("Recolher") : t("Expandir")}
          title={open ? t("Recolher") : t("Expandir")}
          onclick={() => toggle(key, depth)}
        >
          <span class="chev" class:open><ChevronRight size={14} /></span>
        </button>
      {:else}
        <span class="tg"></span>
      {/if}
      <button type="button" class="ti" disabled={it.page === null} title={it.title} onclick={() => it.page !== null && ongo(it.page)}>
        {it.title}
      </button>
    </div>
    {#if open && it.children.length}
      {@render nodes(it.children, depth + 1, key)}
    {/if}
  {/each}
{/snippet}

<svelte:window onpointermove={dragMove} onpointerup={dragEnd} onpointercancel={() => (drag = null)} />

<aside class="side" aria-label={t("Painel lateral")}>
  <div class="tabs" role="tablist">
    <button type="button" role="tab" aria-selected={active === "thumbs"} class:on={active === "thumbs"} onclick={() => (tab = "thumbs")}>
      {t("Miniaturas")}
    </button>
    {#if outline.length}
      <button type="button" role="tab" aria-selected={active === "outline"} class:on={active === "outline"} onclick={() => (tab = "outline")}>
        {t("Sumário")}
      </button>
    {/if}
    <button type="button" role="tab" aria-selected={active === "annots"} class:on={active === "annots"} onclick={() => (tab = "annots")}>
      {t("Anotações")}
    </button>
  </div>
  {#if active === "thumbs"}
    {#if editor.on}
      <div class="pagebar" role="toolbar" aria-label={t("Páginas")}>
        <button type="button" title={t("Girar à esquerda")} aria-label={t("Girar à esquerda")} disabled={busy} onclick={() => rotatePages(3)}>
          <RotateCcw size={15} />
        </button>
        <button type="button" title={t("Girar à direita")} aria-label={t("Girar à direita")} disabled={busy} onclick={() => rotatePages(1)}>
          <RotateCw size={15} />
        </button>
        <button
          type="button"
          title={t("Mover para cima (Alt+↑)")}
          aria-label={t("Mover para cima")}
          disabled={busy || stepTo(target, pages.length, -1) === null}
          onclick={() => step(-1)}
        >
          <ArrowUp size={15} />
        </button>
        <button
          type="button"
          title={t("Mover para baixo (Alt+↓)")}
          aria-label={t("Mover para baixo")}
          disabled={busy || stepTo(target, pages.length, 1) === null}
          onclick={() => step(1)}
        >
          <ArrowDown size={15} />
        </button>
        <button type="button" title={t("Duplicar")} aria-label={t("Duplicar")} disabled={busy} onclick={duplicatePages}>
          <Copy size={15} />
        </button>
        <button
          type="button"
          title={t("Excluir (Delete)")}
          aria-label={t("Excluir páginas")}
          disabled={busy || target.length >= pages.length}
          onclick={deletePages}
        >
          <Trash2 size={15} />
        </button>
        <button type="button" title={t("Página em branco depois")} aria-label={t("Página em branco depois")} disabled={busy} onclick={insertBlank}>
          <FilePlus2 size={15} />
        </button>
        <button
          type="button"
          title={t("Inserir de outro PDF antes…")}
          aria-label={t("Inserir de outro PDF antes…")}
          disabled={busy}
          onclick={() => insertFrom(true)}
        >
          <FileInput size={15} />
        </button>
        <button
          type="button"
          title={t("Inserir de outro PDF depois…")}
          aria-label={t("Inserir de outro PDF depois…")}
          disabled={busy}
          onclick={() => insertFrom()}
        >
          <FileUp size={15} />
        </button>
        <button type="button" title={t("Extrair páginas…")} aria-label={t("Extrair páginas…")} disabled={!canPages} onclick={extract}>
          <FileOutput size={15} />
        </button>
      </div>
      {#if !canPages}<p class="selinfo">{t(PERM_REASON.assemble)}</p>{/if}
      <p class="selinfo" aria-live="polite">
        {sel.length > 1 ? t("{n} páginas escolhidas", { n: sel.length }) : t("Página {n}", { n: target[0] + 1 })}
      </p>
    {/if}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="list"
      bind:this={list}
      bind:clientHeight={listH}
      aria-label={t("Miniaturas das páginas")}
      onscroll={(e) => (listTop = e.currentTarget.scrollTop)}
      onkeydown={onkeys}
    >
      <div class="space" style:height="{tl.total}px">
        {#each visible as i (i)}
          {@const s = thumbSize(pages[i], rot)}
          <button
            type="button"
            class="item"
            class:cur={i === current}
            class:sel={editor.on && sel.includes(i)}
            class:lift={drag?.active && drag.list.includes(i)}
            aria-current={i === current ? "page" : undefined}
            aria-pressed={editor.on ? sel.includes(i) : undefined}
            data-index={i}
            aria-label={t("Página {n}", { n: i + 1 })}
            style:top="{tl.tops[i]}px"
            style:height="{tl.heights[i]}px"
            onclick={(e) => !dragged && choose(i, e)}
            onpointerdown={(e) => dragStart(i, e)}
          >
            <Thumb url={thumbUrl(i)} w={s.w} h={s.h} iw={s.iw} ih={s.ih} {rot} />
            <span class="num">{i + 1}</span>
          </button>
        {/each}
        {#if drag?.active}
          <div class="drop" style:top="{(drag.drop < pages.length ? tl.tops[drag.drop] : tl.total) - 2}px"></div>
        {/if}
      </div>
    </div>
  {:else if active === "outline"}
    <nav class="tree" aria-label={t("Sumário do documento")}>
      {@render nodes(outline, 0, "o")}
    </nav>
  {:else}
    <AnnotList {editor} {rev} pageCount={pages.length} ongo={onannot} />
  {/if}
</aside>

<style>
  .side {
    width: 200px;
    flex-shrink: 0;
    display: flex;
    flex-direction: column;
    min-height: 0;
    background: var(--bg-sidebar);
    border-right: 1px solid var(--border);
  }
  .tabs {
    display: flex;
    gap: 2px;
    padding: 6px 6px 0;
    border-bottom: 1px solid var(--border);
  }
  .tabs button {
    flex: 1;
    min-width: 0;
    padding: 5px 4px 6px;
    border: 0;
    border-bottom: 2px solid transparent;
    background: transparent;
    color: var(--text-muted);
    font: inherit;
    cursor: pointer;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tabs button.on {
    color: var(--text);
    border-bottom-color: var(--accent);
  }
  .list,
  .tree {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
  }
  .space {
    position: relative;
  }
  .item {
    position: absolute;
    left: 6px;
    right: 6px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    padding: 0;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text-muted);
    font: inherit;
    cursor: pointer;
  }
  .item:hover {
    background: var(--bg-hover);
  }
  .item.cur {
    color: var(--text);
    box-shadow: 0 0 0 2px var(--accent);
  }
  .num {
    font-variant-numeric: tabular-nums;
    line-height: 18px;
  }
  .item.sel {
    background: var(--accent-soft, var(--bg-hover));
    color: var(--text);
  }
  .item.lift {
    opacity: 0.5;
  }
  .drop {
    position: absolute;
    left: 8px;
    right: 8px;
    height: 3px;
    border-radius: 2px;
    background: var(--accent);
    pointer-events: none;
  }
  .pagebar {
    display: flex;
    flex-wrap: wrap;
    gap: 2px;
    padding: 6px 6px 2px;
  }
  .pagebar button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 26px;
    padding: 0;
    border: 0;
    border-radius: 5px;
    background: transparent;
    color: var(--text);
    cursor: pointer;
  }
  .pagebar button:hover:not(:disabled) {
    background: var(--bg-hover);
  }
  .pagebar button:disabled {
    color: var(--text-faint);
    cursor: default;
  }
  .pagebar button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .selinfo {
    margin: 0;
    padding: 0 10px 4px;
    color: var(--text-muted);
    font-size: 12px;
  }
  .tree {
    padding: 6px 0;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 2px;
    padding-right: 6px;
  }
  .tg {
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
    width: 18px;
    height: 24px;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
  }
  .chev {
    display: inline-flex;
    transition: transform 0.12s;
  }
  .chev.open {
    transform: rotate(90deg);
  }
  .ti {
    flex: 1;
    min-width: 0;
    padding: 3px 4px;
    border: 0;
    border-radius: 5px;
    background: transparent;
    color: var(--text);
    font: inherit;
    text-align: start;
    cursor: pointer;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ti:hover:not(:disabled) {
    background: var(--bg-hover);
  }
  .ti:disabled {
    color: var(--text-faint);
    cursor: default;
  }

  /* Janela estreita: o painel sobrepõe o documento em vez de espremê-lo. */
  @media (max-width: 520px) {
    .side {
      position: absolute;
      z-index: 5;
      top: 0;
      bottom: 0;
      left: 0;
      box-shadow: var(--shadow-pop);
    }
  }
</style>
