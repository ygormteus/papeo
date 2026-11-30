<script lang="ts">
  import { t } from "../i18n.svelte";
  import type { PdfLink, PdfRect } from "../api";
  import type { PageData } from "./data";
  import { loadImage } from "./loader";
  import TextLayer from "./TextLayer.svelte";
  import type { Snippet } from "svelte";

  // Uma página no leitor: contêiner de tamanho exato, papel branco. A imagem
  // nova carrega à parte; até lá a anterior fica esticada (sem piscar branco).
  // Imagem, realces da busca, texto e links ficam num mesmo palco (tamanho da
  // página antes de girar) que gira junto.
  let { url, w, h, iw, ih, rot, label, index, zoom, load, marks, onlink, overlay }: {
    url: string;
    w: number;
    h: number;
    /** Tamanho da imagem antes de girar (pontos × zoom). */
    iw: number;
    ih: number;
    rot: number;
    label: string;
    /** Página (base 0) e zoom, para a camada de texto e os realces. */
    index: number;
    zoom: number;
    /** Texto e links da página (em cache no leitor). */
    load: (page: number) => Promise<PageData>;
    /** Realces da busca nesta página: o atual com `cur`. */
    marks: { r: PdfRect; cur: boolean }[];
    onlink: (page: number, link: PdfLink, index: number) => void;
    /** Camada por cima do texto, no mesmo palco (edição, spec 37). */
    overlay?: Snippet;
  } = $props();

  let shown = $state("");
  let failed = $state(false);
  let data = $state.raw<PageData | null>(null);

  $effect(() => {
    const next = url;
    if (next === shown) return;
    return loadImage(
      next,
      () => {
        shown = next;
        failed = false;
      },
      () => (failed = true),
    );
  });

  // Texto e links só depois que a rolagem para um instante, como a imagem.
  const TEXT_SETTLE_MS = 150;
  // Fila do trabalhador cheia (`busy`) ou falha passageira: tenta de novo
  // enquanto a página estiver montada.
  const TEXT_RETRIES = [500, 1500, 4000];
  $effect(() => {
    const page = index;
    // Lido aqui: outra versão do documento traz outro `load` e relê.
    const fetch = load;
    let dead = false;
    let tries = 0;
    let timer: ReturnType<typeof setTimeout>;
    const run = () => {
      fetch(page)
        .then((d) => {
          if (!dead) data = d;
        })
        .catch(() => {
          if (!dead && tries < TEXT_RETRIES.length) timer = setTimeout(run, TEXT_RETRIES[tries++]);
        });
    };
    timer = setTimeout(run, TEXT_SETTLE_MS);
    return () => {
      dead = true;
      clearTimeout(timer);
    };
  });
</script>

<div class="paper" data-page={index} style:width="{w}px" style:height="{h}px" role="group" aria-label={label}>
  <div class="stage" style:width="{iw}px" style:height="{ih}px" style:transform="translate(-50%, -50%) rotate({rot}deg)">
    {#if shown && !failed}
      <img src={shown} alt="" draggable="false" />
    {/if}
    {#each marks as m, i (i)}
      <div
        class="mk"
        class:cur={m.cur}
        style:left="{m.r[0] * zoom}px"
        style:top="{m.r[1] * zoom}px"
        style:width="{(m.r[2] - m.r[0]) * zoom}px"
        style:height="{(m.r[3] - m.r[1]) * zoom}px"
      ></div>
    {/each}
    <TextLayer {data} {zoom} pw={iw / zoom} onlink={(l, n) => onlink(index, l, n)} />
    {@render overlay?.()}
  </div>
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
  .stage {
    position: absolute;
    left: 50%;
    top: 50%;
  }
  img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    max-width: none;
    user-select: none;
    pointer-events: none;
  }
  .mk {
    position: absolute;
    background: rgb(250 204 21 / 0.45);
    mix-blend-mode: multiply;
    pointer-events: none;
    border-radius: 2px;
  }
  .mk.cur {
    background: rgb(249 115 22 / 0.65);
    outline: 1.5px solid rgb(234 88 12);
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
