<script lang="ts">
  import { loadImage } from "./loader";

  // Miniatura de uma página: só pede a imagem (escala 0.25) depois de um
  // instante parada à vista, com as mesmas retentativas das páginas.
  let { url, w, h }: { url: string; w: number; h: number } = $props();

  let shown = $state("");

  // Desistiu (fila cheia com muitas miniaturas): tenta de novo, mais
  // devagar, enquanto a miniatura estiver montada.
  let round = $state(0);
  $effect(() => {
    const next = url;
    if (next === shown) return;
    let again: ReturnType<typeof setTimeout> | undefined;
    const stop = loadImage(
      next,
      () => (shown = next),
      () => (again = setTimeout(() => round++, 5000)),
      round ? 0 : 150,
    );
    return () => {
      clearTimeout(again);
      stop();
    };
  });
</script>

<span class="thumb" style:width="{w}px" style:height="{h}px">
  {#if shown}<img src={shown} alt="" draggable="false" />{/if}
</span>

<style>
  .thumb {
    display: block;
    position: relative;
    background: #fff;
    box-shadow: 0 1px 2px rgb(0 0 0 / 0.25), 0 0 0 1px rgb(0 0 0 / 0.06);
    overflow: hidden;
  }
  img {
    display: block;
    width: 100%;
    height: 100%;
    user-select: none;
    pointer-events: none;
  }
</style>
