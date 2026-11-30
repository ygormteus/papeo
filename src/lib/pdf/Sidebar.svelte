<script lang="ts">
  import { ChevronRight } from "@lucide/svelte";
  import { t } from "../i18n.svelte";
  import type { PdfOutlineItem } from "../api";
  import Thumb from "./Thumb.svelte";
  import AnnotList from "./AnnotList.svelte";
  import type { PdfEditor } from "./editor.svelte";
  import { pageAt, thumbLayout, thumbSize } from "./layout";

  // Painel lateral (spec 36 R4): miniaturas virtualizadas (só as visíveis no
  // painel pedem imagem) e, se o PDF tiver, o sumário em árvore recolhível.
  let { pages, rot, current, outline, thumbUrl, ongo, editor, rev, onannot }: {
    pages: { w: number; h: number }[];
    /** Giro do documento (graus), seguido pelas miniaturas. */
    rot: number;
    /** Página corrente (base 0), marcada e mantida à vista. */
    current: number;
    outline: PdfOutlineItem[];
    thumbUrl: (page: number) => string;
    /** Leva à página (base 0). */
    ongo: (page: number) => void;
    /** Anotações do documento (spec 37 R13) e a versão delas. */
    editor: PdfEditor;
    rev: number;
    /** Leva à anotação e a seleciona. */
    onannot: (page: number, index: number) => void;
  } = $props();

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
    <div
      class="list"
      bind:this={list}
      bind:clientHeight={listH}
      aria-label={t("Miniaturas das páginas")}
      onscroll={(e) => (listTop = e.currentTarget.scrollTop)}
    >
      <div class="space" style:height="{tl.total}px">
        {#each visible as i (i)}
          {@const s = thumbSize(pages[i], rot)}
          <button
            type="button"
            class="item"
            class:cur={i === current}
            aria-current={i === current ? "page" : undefined}
            aria-label={t("Página {n}", { n: i + 1 })}
            style:top="{tl.tops[i]}px"
            style:height="{tl.heights[i]}px"
            onclick={() => ongo(i)}
          >
            <Thumb url={thumbUrl(i)} w={s.w} h={s.h} iw={s.iw} ih={s.ih} {rot} />
            <span class="num">{i + 1}</span>
          </button>
        {/each}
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
