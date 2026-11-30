<script lang="ts">
  import { onMount } from "svelte";

  // Visão de impressão (spec 36 R6): todas as páginas em imagem, uma por
  // folha, invisível na tela e a única coisa impressa. As imagens são
  // pedidas poucas de cada vez (a fila do trabalhador recusa com 503 acima
  // de 12 pedidos), com novas tentativas; as imagens vêm sem cache, então
  // são as próprias <img> daqui que carregam (pré-carregar à parte pediria
  // tudo de novo).
  let { urls, onprogress, onready, onfail }: {
    urls: string[];
    onprogress: (done: number) => void;
    onready: () => void;
    onfail: () => void;
  } = $props();

  const AT_ONCE = 3;
  const RETRIES = [300, 800, 1500, 3000, 5000, 8000];

  /** `src` de cada página: vazio até a vez dela. */
  let srcs = $state<string[]>([]);
  let done = 0;
  let next = 0;
  let dead = false;
  const tries = new Map<number, number>();
  const timers = new Set<ReturnType<typeof setTimeout>>();

  function start(i: number, attempt = 0) {
    if (dead) return;
    // Nova tentativa: muda a URL (a consulta não muda a página pedida).
    srcs[i] = attempt ? `${urls[i]}${urls[i].includes("?") ? "&" : "?"}r=${attempt}` : urls[i];
  }

  function pump() {
    while (!dead && next < urls.length && next - done < AT_ONCE) start(next++);
  }

  function loaded(i: number) {
    if (dead) return;
    done++;
    onprogress(done);
    if (done === urls.length) onready();
    else pump();
    void i;
  }

  function failed(i: number) {
    if (dead) return;
    const n = tries.get(i) ?? 0;
    if (n >= RETRIES.length) {
      dead = true;
      onfail();
      return;
    }
    tries.set(i, n + 1);
    const timer = setTimeout(() => {
      timers.delete(timer);
      start(i, n + 1);
    }, RETRIES[n]);
    timers.add(timer);
  }

  onMount(() => {
    srcs = urls.map(() => "");
    pump();
    return () => {
      dead = true;
      for (const t of timers) clearTimeout(t);
    };
  });
</script>

<div class="print-view" aria-hidden="true">
  {#each srcs as src, i (i)}
    {#if src}
      <img {src} alt="" onload={() => loaded(i)} onerror={() => failed(i)} />
    {/if}
  {/each}
</div>

<style>
  .print-view {
    /* Fora da tela, mas carregando (display: none adiaria a decodificação). */
    position: fixed;
    left: -100000px;
    top: 0;
    width: 1px;
    height: 1px;
    overflow: hidden;
  }
  @media print {
    .print-view {
      position: static;
      width: auto;
      height: auto;
      overflow: visible;
    }
    /* Uma página por folha, inteira: cabe na largura e na altura. */
    img {
      display: block;
      width: auto;
      height: auto;
      max-width: 100%;
      max-height: 100vh;
      margin: 0 auto;
      break-after: page;
      page-break-after: always;
    }
    img:last-child {
      break-after: auto;
      page-break-after: auto;
    }
  }
</style>
