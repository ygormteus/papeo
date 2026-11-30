<script lang="ts">
  import { untrack } from "svelte";
  import { t, tk } from "../i18n.svelte";
  import type { PdfPageAnnotation } from "../api";
  import { toHex } from "./annot";
  import type { PdfEditor } from "./editor.svelte";

  // Lista das anotações do documento por página (spec 37 R13): tipo, texto e
  // autor; clicar leva à anotação e a seleciona. As páginas são lidas uma a
  // uma enquanto a aba está aberta (de novo a cada versão do documento).
  let { editor, rev, pageCount, ongo }: {
    editor: PdfEditor;
    /** Versão do documento: muda, a leitura recomeça. */
    rev: number;
    pageCount: number;
    ongo: (page: number, index: number) => void;
  } = $props();

  const KIND: Record<string, string> = {
    Highlight: tk("Destaque"),
    Underline: tk("Sublinhado"),
    StrikeOut: tk("Riscado"),
    Squiggly: tk("Ondulado"),
    Text: tk("Nota"),
    FreeText: tk("Caixa de texto"),
    Ink: tk("Desenho"),
    Square: tk("Retângulo"),
    Circle: tk("Elipse"),
    Line: tk("Linha"),
    Polygon: tk("Polígono"),
    PolyLine: tk("Linha"),
    Stamp: tk("Carimbo"),
    FileAttachment: tk("Arquivo anexado"),
    Caret: tk("Inserção"),
    Sound: tk("Som"),
  };
  const kindLabel = (a: PdfPageAnnotation) => (KIND[a.subtype] ? t(KIND[a.subtype]) : t("Anotação"));

  let loaded = $state(0);
  $effect(() => {
    const n = pageCount;
    void rev;
    let dead = false;
    loaded = 0;
    // Fora do rastreio: cada página lida troca o mapa, e isso não deve
    // recomeçar a leitura.
    untrack(() => {
      void (async () => {
        for (let i = 0; i < n && !dead; i++) {
          await editor.load(i).catch(() => {});
          if (!dead) loaded = i + 1;
        }
      })();
    });
    return () => {
      dead = true;
    };
  });

  const groups = $derived.by(() => {
    const out: { page: number; items: PdfPageAnnotation[] }[] = [];
    for (let i = 0; i < pageCount; i++) {
      const list = editor.annots.get(i);
      if (list?.length) out.push({ page: i, items: list });
    }
    return out;
  });
</script>

<div class="annots" aria-label={t("Anotações do documento")} role="region">
  {#each groups as g (g.page)}
    <h3 class="page">{t("Página {n}", { n: g.page + 1 })}</h3>
    <ul>
    {#each g.items as a (a.index)}
      <li>
      <button
        type="button"
        class="it"
        class:cur={editor.selected?.page === g.page && editor.selected.index === a.index}
        onclick={() => ongo(g.page, a.index)}
      >
        <span class="dot" style:background={a.color ? toHex(a.color) : "transparent"}></span>
        <span class="txt">
          <span class="kind">{kindLabel(a)}</span>
          {#if a.text}<span class="body">{a.text}</span>{/if}
          {#if a.author}<span class="by">{a.author}</span>{/if}
        </span>
      </button>
      </li>
    {/each}
    </ul>
  {/each}
  {#if loaded < pageCount}
    <p class="muted" role="status">{t("Lendo as anotações… {n} de {total}", { n: loaded, total: pageCount })}</p>
  {:else if !groups.length}
    <p class="muted">{t("Este documento não tem anotações.")}</p>
  {/if}
</div>

<style>
  .annots {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 6px 4px;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .page {
    margin: 0;
    padding: 8px 6px 4px;
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 600;
  }
  .it {
    display: flex;
    gap: 6px;
    width: 100%;
    padding: 5px 6px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text);
    font: inherit;
    text-align: start;
    cursor: pointer;
  }
  .it:hover {
    background: var(--bg-hover);
  }
  .it.cur {
    box-shadow: inset 0 0 0 1.5px var(--accent);
  }
  .it:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .dot {
    flex: none;
    width: 10px;
    height: 10px;
    margin-top: 3px;
    border-radius: 50%;
    box-shadow: inset 0 0 0 1px rgb(0 0 0 / 0.25);
  }
  .txt {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .kind {
    font-weight: 500;
  }
  .body {
    color: var(--text-muted);
    overflow: hidden;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow-wrap: anywhere;
  }
  .by {
    color: var(--text-faint);
    font-size: 12px;
  }
  .muted {
    padding: 8px 6px;
    color: var(--text-muted);
  }
</style>
