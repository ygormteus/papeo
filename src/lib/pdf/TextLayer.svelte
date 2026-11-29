<script lang="ts">
  import { t } from "../i18n.svelte";
  import type { PdfLink } from "../api";
  import type { PageData } from "./data";

  // Camada de texto transparente (spec 36 R5) e áreas de link (R7) de uma
  // página, no sistema de coordenadas da página sem girar (a camada gira
  // junto com a imagem). Cada palavra é um <span> absoluto na posição do
  // retângulo, com `scaleX` para casar a largura; o DOM segue a ordem lógica
  // e cada palavra leva o separador (" " ou "\n", `white-space: pre`), então
  // a cópia nativa sai com espaços e quebras (elementos posicionados não
  // geram quebra de bloco na serialização da seleção).
  let { data, zoom, pw, onlink }: {
    data: PageData | null;
    zoom: number;
    /** Largura da página em pontos (âncora das linhas da direita para a esquerda). */
    pw: number;
    onlink: (link: PdfLink, index: number) => void;
  } = $props();

  const wordStyle = (r: [number, number, number, number], k: number, rtl: boolean) => {
    const h = (r[3] - r[1]) * zoom;
    const side = rtl ? `right:${(pw - r[2]) * zoom}px;transform-origin:100% 0` : `left:${r[0] * zoom}px;transform-origin:0 0`;
    return `${side};top:${r[1] * zoom}px;font-size:${h}px;transform:scaleX(${k})`;
  };
  const linkTitle = (l: PdfLink) => (l.uri ? l.uri : t("Ir para a página {n}", { n: (l.page ?? 0) + 1 }));
</script>

{#if data}
  <div class="text">
    {#each data.rows as row, i (i)}
      <span dir={row.rtl ? "rtl" : undefined} style={wordStyle(row.r, row.k, row.rtl)}>{row.txt}</span>
    {/each}
  </div>
  {#each data.links as l, i (i)}
    {#if l.uri || (l.page !== undefined && l.page !== null)}
      <button
        type="button"
        class="lk"
        title={linkTitle(l)}
        aria-label={linkTitle(l)}
        style:left="{l.r[0] * zoom}px"
        style:top="{l.r[1] * zoom}px"
        style:width="{(l.r[2] - l.r[0]) * zoom}px"
        style:height="{(l.r[3] - l.r[1]) * zoom}px"
        onclick={() => onlink(l, i)}
      ></button>
    {/if}
  {/each}
{/if}

<style>
  .text {
    position: absolute;
    inset: 0;
    overflow: hidden;
    color: transparent;
    line-height: 1;
  }
  .text span {
    position: absolute;
    white-space: pre;
    font-family: sans-serif;
    color: transparent;
    cursor: text;
    user-select: text;
    -webkit-user-select: text;
  }
  .text span::selection {
    background: rgb(59 130 246 / 0.4);
    color: transparent;
  }
  .lk {
    position: absolute;
    z-index: 2;
    margin: 0;
    padding: 0;
    border: 0;
    background: transparent;
    cursor: pointer;
  }
  .lk:hover {
    background: rgb(59 130 246 / 0.14);
  }
</style>
