<script lang="ts">
  // Visualizador de fotos do WhatsApp (spec 54, R10 a R13): a foto por cima
  // da conversa, dentro do leitor (o contêiner do leitor é posicionado; as
  // outras áreas do app são webviews nativas e cobririam um modal fixo).
  import { onMount, tick, untrack } from "svelte";
  import { ChevronLeft, ChevronRight, Download, ExternalLink, LoaderCircle, X } from "@lucide/svelte";
  import { t, locale } from "../i18n.svelte";
  import { errorMessage, type WaMsg } from "../api";
  import { stringBytes, trimCache } from "../mediaCache";

  let {
    photos,
    start,
    who,
    load,
    onsave,
    onopen,
    onclose,
  }: {
    /** As fotos carregáveis da conversa, da mais antiga à mais nova; a
     *  lista pode mudar (foto apagada sai), e a mostrada some: fecha. */
    photos: WaMsg[];
    /** Índice da foto clicada. */
    start: number;
    /** Nome de quem mandou ("Você" nas minhas). */
    who: (m: WaMsg) => string;
    /** Foto em tamanho cheio como data URL; pode rejeitar. */
    load: (m: WaMsg) => Promise<string>;
    onsave: (m: WaMsg) => void;
    onopen: (m: WaMsg) => void;
    /** Fechou (o leitor devolve o foco à foto clicada). */
    onclose: () => void;
  } = $props();

  // A foto mostrada é seguida pelo id: se outra sai da lista, ela continua.
  // svelte-ignore state_referenced_locally
  let current = $state(photos[Math.min(Math.max(start, 0), Math.max(photos.length - 1, 0))]?.id ?? "");
  const index = $derived(photos.findIndex((p) => p.id === current));
  const m = $derived<WaMsg | undefined>(photos[index]);
  // A mostrada saiu da lista (apagada para todos ou aqui): fecha.
  $effect(() => {
    if (index < 0) untrack(onclose);
  });

  /** Fotos já carregadas, por id. */
  const cache = new Map<string, string>();
  function remember(id: string, url: string) {
    cache.delete(id);
    cache.set(id, url);
    trimCache(cache, 3, 24 * 1024 * 1024, stringBytes);
  }
  let src = $state<string | null>(null);
  let failure = $state<string | null>(null);
  let root = $state<HTMLDivElement | null>(null);
  let closeBtn = $state<HTMLButtonElement | null>(null);

  const thumb = $derived(m?.thumb ? `data:image/jpeg;base64,${m.thumb}` : null);
  const when = $derived(
    m
      ? new Date(m.ts * 1000).toLocaleString(locale(), {
          day: "numeric",
          month: "short",
          year: "numeric",
          hour: "2-digit",
          minute: "2-digit",
        })
      : "",
  );
  const position = $derived(t("{n} de {total}", { n: index + 1, total: photos.length }));

  // Carrega a foto atual; resultado de uma foto que já ficou para trás é ignorado.
  $effect(() => {
    const cur = m;
    if (!cur) return;
    failure = null;
    const hit = cache.get(cur.id);
    if (hit) {
      src = hit;
      preloadNeighbours();
      return;
    }
    src = null;
    let stale = false;
    load(cur).then(
      (url) => {
        remember(cur.id, url);
        if (stale) return;
        src = url;
        preloadNeighbours();
      },
      (e) => {
        if (!stale) failure = errorMessage(e);
      },
    );
    return () => {
      stale = true;
    };
  });

  /** As vizinhas, depois da atual; os erros delas ficam para quando abrirem. */
  function preloadNeighbours() {
    for (const n of [photos[index + 1], photos[index - 1]]) {
      if (!n || cache.has(n.id)) continue;
      load(n).then(
        (url) => remember(n.id, url),
        () => {},
      );
    }
  }

  function go(by: number) {
    const next = photos[index + by];
    if (!next) return;
    current = next.id;
    // Na ponta, o botão focado desabilita e o foco iria para fora do
    // visualizador (Esc e as setas parariam): volta à raiz.
    void tick().then(() => {
      const at = document.activeElement;
      if (root && (!at || at === document.body || (at instanceof HTMLButtonElement && at.disabled))) root.focus();
    });
  }

  function close() {
    onclose();
  }

  onMount(() => {
    closeBtn?.focus();
  });

  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      e.preventDefault();
      e.stopPropagation();
      go(e.key === "ArrowLeft" ? -1 : 1);
    } else if (e.key === "Tab" && root) {
      // O foco não sai do visualizador.
      const items = [...root.querySelectorAll<HTMLElement>("button:not(:disabled)")];
      if (!items.length) return;
      const first = items[0];
      const last = items[items.length - 1];
      const at = document.activeElement;
      // Na raiz (depois de um clique no fundo ou na ponta), Shift+Tab
      // também volta ao último botão.
      if (e.shiftKey && (at === first || at === root || !root.contains(at))) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && (at === last || !root.contains(at))) {
        e.preventDefault();
        first.focus();
      }
      e.stopPropagation();
    }
  }

  /** Clique no fundo (fora da foto, da legenda e dos botões) fecha. */
  function onBackdrop(e: MouseEvent) {
    const el = e.target as HTMLElement;
    if (el === root || el.classList.contains("stage") || el.classList.contains("frame")) close();
  }
</script>

{#if m}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <div
    bind:this={root}
    class="viewer"
    role="dialog"
    aria-modal="true"
    aria-label={t("Foto de {nome}", { nome: who(m) })}
    tabindex="-1"
    onkeydown={onKey}
    onclick={onBackdrop}
  >
    <header class="bar">
      <div class="meta">
        <strong>{who(m)}</strong>
        <span>{when}</span>
      </div>
      {#if photos.length > 1}<span class="pos" aria-live="polite">{position}</span>{/if}
      <button class="icon" title={t("Salvar em Downloads")} aria-label={t("Salvar em Downloads")} onclick={() => onsave(m)}>
        <Download size={18} />
      </button>
      <button class="icon" title={t("Abrir no app do sistema")} aria-label={t("Abrir no app do sistema")} onclick={() => onopen(m)}>
        <ExternalLink size={18} />
      </button>
      <button bind:this={closeBtn} class="icon" title={t("Fechar")} aria-label={t("Fechar")} onclick={close}>
        <X size={18} />
      </button>
    </header>

    <div class="stage">
      {#if photos.length > 1}
        <button class="nav prev" title={t("Foto anterior")} aria-label={t("Foto anterior")} disabled={index <= 0} onclick={() => go(-1)}>
          <ChevronLeft size={24} />
        </button>
      {/if}
      <div class="frame">
        {#if src}
          <img class="photo" src={src} alt={m.text || t("Foto de {nome}", { nome: who(m) })} />
        {:else}
          <div class="pending">
            {#if thumb}
              <img class="photo blur" src={thumb} alt="" />
            {/if}
            {#if failure}
              <p class="error" role="alert">{failure}</p>
            {:else}
              <span class="spinner" role="status" aria-label={t("Carregando a foto…")}>
                <LoaderCircle size={32} class="spin" />
              </span>
            {/if}
          </div>
        {/if}
        {#if m.text}
          <p class="caption">{m.text}</p>
        {/if}
      </div>
      {#if photos.length > 1}
        <button class="nav next" title={t("Próxima foto")} aria-label={t("Próxima foto")} disabled={index >= photos.length - 1} onclick={() => go(1)}>
          <ChevronRight size={24} />
        </button>
      {/if}
    </div>
  </div>
{/if}

<style>
  .viewer {
    position: absolute;
    inset: 0;
    z-index: 60;
    display: flex;
    flex-direction: column;
    /* Escuro em todos os temas, com controles claros. */
    background: rgb(0 0 0 / 0.95);
    color: #fff;
    outline: none;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 14px;
    flex: none;
  }
  .meta {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1 1 0;
  }
  .meta strong,
  .meta span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta strong {
    font-size: 14px;
  }
  .meta span {
    font-size: 12px;
    color: rgb(255 255 255 / 0.75);
  }
  .pos {
    font-size: 12px;
    color: rgb(255 255 255 / 0.75);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    margin-right: 6px;
  }
  .icon,
  .nav {
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border: 0;
    border-radius: 50%;
    background: rgb(255 255 255 / 0.12);
    color: #fff;
    cursor: pointer;
    flex: none;
  }
  .icon:hover:not(:disabled),
  .nav:hover:not(:disabled) {
    background: rgb(255 255 255 / 0.24);
  }
  .nav:disabled {
    opacity: 0.3;
    cursor: default;
  }
  .stage {
    flex: 1 1 0;
    min-height: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 12px 12px;
  }
  .frame {
    flex: 1 1 0;
    min-width: 0;
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
  }
  .pending {
    position: relative;
    flex: 1 1 0;
    min-height: 0;
    width: 100%;
    display: grid;
    place-items: center;
  }
  .photo {
    max-width: 100%;
    max-height: 100%;
    min-height: 0;
    object-fit: contain;
  }
  .frame > .photo {
    flex: 1 1 0;
  }
  .pending .photo {
    grid-area: 1 / 1;
  }
  .blur {
    filter: blur(14px);
    width: 100%;
    height: 100%;
  }
  .spinner,
  .error {
    grid-area: 1 / 1;
    z-index: 1;
  }
  .spinner {
    display: grid;
  }
  .error {
    margin: 0;
    max-width: 80%;
    padding: 8px 12px;
    border-radius: 8px;
    background: rgb(0 0 0 / 0.7);
    font-size: 13px;
    text-align: center;
    overflow-wrap: anywhere;
  }
  .caption {
    margin: 0;
    max-width: min(720px, 100%);
    max-height: 25%;
    overflow-y: auto;
    flex: none;
    font-size: 14px;
    line-height: 1.4;
    text-align: center;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .viewer :global(.spin) {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .viewer :global(.spin) {
      animation: none;
    }
  }
</style>
