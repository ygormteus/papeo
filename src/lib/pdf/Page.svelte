<script lang="ts">
  import { t } from "../i18n.svelte";

  // Uma página no leitor: contêiner de tamanho exato, papel branco. A imagem
  // nova carrega à parte; até lá a anterior fica esticada (sem piscar branco).
  let { url, w, h, iw, ih, rot, label }: {
    url: string;
    w: number;
    h: number;
    /** Tamanho da imagem antes de girar (pontos × zoom). */
    iw: number;
    ih: number;
    rot: number;
    label: string;
  } = $props();

  let shown = $state("");
  let failed = $state(false);

  // Pede só depois que a rolagem/zoom param um instante (página que passa
  // num quadro não vira desenho). O backend responde 503 com fila cheia e o
  // `<img>` não distingue o motivo: tenta de novo algumas vezes.
  const SETTLE_MS = 120;
  const RETRIES = [400, 1000, 2500];

  $effect(() => {
    const next = url;
    if (next === shown) return;
    let img: HTMLImageElement | null = null;
    let tries = 0;
    let timer = setTimeout(load, SETTLE_MS);
    function load() {
      img = new Image();
      img.onload = () => {
        shown = next;
        failed = false;
      };
      img.onerror = () => {
        if (tries < RETRIES.length) timer = setTimeout(load, RETRIES[tries++]);
        else failed = true;
      };
      img.src = next;
    }
    return () => {
      clearTimeout(timer);
      if (img) {
        img.onload = null;
        img.onerror = null;
        img.src = "";
      }
    };
  });
</script>

<div class="paper" style:width="{w}px" style:height="{h}px" role="img" aria-label={label}>
  {#if shown && !failed}
    <img
      src={shown}
      alt=""
      draggable="false"
      style:width="{iw}px"
      style:height="{ih}px"
      style:transform="translate(-50%, -50%) rotate({rot}deg)"
    />
  {/if}
  {#if failed}
    <div class="fail">{t("Página não pôde ser desenhada")}</div>
  {/if}
</div>

<style>
  .paper {
    position: relative;
    background: #fff;
    color: #52525b;
    box-shadow: 0 1px 3px rgb(0 0 0 / 0.25), 0 0 0 1px rgb(0 0 0 / 0.06);
    overflow: hidden;
  }
  img {
    position: absolute;
    left: 50%;
    top: 50%;
    max-width: none;
    user-select: none;
    pointer-events: none;
  }
  .fail {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 12px;
    text-align: center;
    font-size: 13px;
  }
</style>
