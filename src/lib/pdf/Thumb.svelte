<script lang="ts">
  import { loadImage } from "./loader";

  // Miniatura de uma página: só pede a imagem (escala 0.25) depois de um
  // instante parada à vista, com as mesmas retentativas das páginas.
  // `w`/`h`: caixa já girada; `iw`/`ih`: a imagem antes do giro `rot`.
  let { url, w, h, iw, ih, rot }: { url: string; w: number; h: number; iw: number; ih: number; rot: number } =
    $props();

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
  {#if shown}
    <img
      src={shown}
      alt=""
      draggable="false"
      style:width="{iw}px"
      style:height="{ih}px"
      style:transform="translate(-50%, -50%) rotate({rot}deg)"
    />
  {/if}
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
    position: absolute;
    left: 50%;
    top: 50%;
    user-select: none;
    pointer-events: none;
  }
</style>
