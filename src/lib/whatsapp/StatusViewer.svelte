<script lang="ts">
  // Visualizador de status (spec 52, R60): texto, foto ou vídeo em ordem,
  // avançando sozinho (6 s; vídeo até o fim), com anterior, próximo, pausa e
  // fechar pelo mouse e pelo teclado (← → Espaço Esc).
  import { ChevronLeft, ChevronRight, LoaderCircle, Pause, Play, X } from "@lucide/svelte";
  import Modal from "../Modal.svelte";
  import { t } from "../i18n.svelte";
  import { when } from "../mail/format";
  import { api, errorMessage, type WaStatusItem } from "../api";
  import { initials } from "./extras";
  import { untrack } from "svelte";

  let {
    id,
    title,
    author,
    items,
    start = 0,
    onclose,
  }: {
    id: string;
    title: string;
    /** Contato dono dos status; nulo nos meus (não avisa que vi). */
    author: string | null;
    items: WaStatusItem[];
    start?: number;
    onclose: () => void;
  } = $props();

  /** Tempo de cada status que não é vídeo. */
  const SHOW_MS = 6000;
  const TICK_MS = 100;

  let index = $state(untrack(() => Math.min(Math.max(0, start), Math.max(0, items.length - 1))));
  let paused = $state(false);
  let elapsed = $state(0);
  let media = $state("");
  let mediaState = $state<"none" | "loading" | "ready" | "error">("none");
  let mediaError = $state("");
  let video = $state<HTMLVideoElement>();
  let videoRatio = $state(0);

  const item = $derived(items[index]);
  const hasMedia = $derived(item?.kind === "image" || item?.kind === "video");
  const isVideo = $derived(item?.kind === "video" && mediaState === "ready");
  /** Conta o tempo quando não é um vídeo tocando e a mídia (se houver) já chegou ou falhou. */
  const counting = $derived(!!item && !paused && !isVideo && mediaState !== "loading");

  const seenAsked = new Set<string>();

  function next() {
    if (index < items.length - 1) index++;
    else onclose();
  }
  function prev() {
    if (index > 0) index--;
    else restart();
  }
  function restart() {
    elapsed = 0;
    if (video) video.currentTime = 0;
  }
  function togglePause() {
    paused = !paused;
  }

  // Mostrar um status: zera o tempo, busca a mídia e avisa que vi (uma vez).
  $effect(() => {
    const current = items[index];
    if (!current) return;
    let gone = false;
    untrack(() => {
      elapsed = 0;
      videoRatio = 0;
      media = "";
      mediaError = "";
      if (author && !current.seen && !seenAsked.has(current.id)) {
        seenAsked.add(current.id);
        api.waStatusSeen(id, author, current.id).catch(() => seenAsked.delete(current.id));
      }
      if (current.kind === "image" || current.kind === "video") {
        mediaState = "loading";
        api
          .waStatusMedia(id, current.id)
          .then((url) => {
            if (gone) return;
            media = url;
            mediaState = "ready";
          })
          .catch((err) => {
            if (gone) return;
            mediaError = errorMessage(err);
            mediaState = "error";
          });
      } else {
        mediaState = "none";
      }
    });
    return () => {
      gone = true;
    };
  });

  // Relógio dos status sem vídeo.
  $effect(() => {
    if (!counting) return;
    const timer = setInterval(() => {
      elapsed += TICK_MS;
      if (elapsed >= SHOW_MS) next();
    }, TICK_MS);
    return () => clearInterval(timer);
  });

  // Pausa também o vídeo.
  $effect(() => {
    if (!video) return;
    if (paused) video.pause();
    else void video.play().catch(() => {});
  });

  function failVideo() {
    // Vídeo que não toca aqui: mostra o aviso e segue pelo relógio.
    mediaError = t("Este vídeo não toca aqui.");
    mediaState = "error";
  }

  function progress(i: number) {
    if (i < index) return 1;
    if (i > index) return 0;
    return isVideo ? videoRatio : Math.min(1, elapsed / SHOW_MS);
  }

  function keydown(e: KeyboardEvent) {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === "ArrowRight") {
      e.preventDefault();
      next();
    } else if (e.key === "ArrowLeft") {
      e.preventDefault();
      prev();
    } else if (e.key === " ") {
      // Também quando o foco está num botão: Espaço pausa, não aciona o botão.
      e.preventDefault();
      togglePause();
    }
  }

  const label = $derived(
    item ? (item.kind === "text" ? t("Status de texto") : item.kind === "video" ? t("Status em vídeo") : t("Status em foto")) : "",
  );
</script>

<svelte:window onkeydown={keydown} />

<Modal {onclose} label={t("Status de {nome}", { nome: title })} width={420} flush>
  <div class="viewer" style:background={item?.background || "#111"}>
    <div class="bars" aria-hidden="true">
      {#each items as it, i (it.id)}
        <span class="bar"><span class="fill" style:width="{progress(i) * 100}%"></span></span>
      {/each}
    </div>
    <header class="head">
      <span class="avatar" aria-hidden="true">{initials(title)}</span>
      <div class="who">
        <strong>{title}</strong>
        <span>{item ? when(item.ts) : ""} · {index + 1}/{items.length}</span>
      </div>
      <button class="ctl" onclick={togglePause} aria-label={paused ? t("Continuar") : t("Pausar")} title={paused ? t("Continuar") : t("Pausar")}>
        {#if paused}<Play size={18} />{:else}<Pause size={18} />{/if}
      </button>
      <button class="ctl" onclick={onclose} aria-label={t("Fechar")} title={t("Fechar")}><X size={18} /></button>
    </header>

    <div class="stage" role="group" aria-label={label}>
      {#if !item}
        <p class="note">{t("Nenhum status.")}</p>
      {:else if item.kind === "text"}
        <p class="big">{item.text}</p>
      {:else if hasMedia}
        {#if mediaState === "loading"}
          <LoaderCircle size={26} class="spin" />
        {:else if mediaState === "ready" && item.kind === "image"}
          <img src={media} alt={item.text ?? ""} />
        {:else if mediaState === "ready" && item.kind === "video"}
          <!-- Sem controles nativos: pausa, anterior e próximo são os do visualizador. -->
          <video
            bind:this={video}
            src={media}
            autoplay
            playsinline
            onended={next}
            onerror={failVideo}
            ontimeupdate={(e) => {
              const v = e.currentTarget;
              videoRatio = v.duration ? v.currentTime / v.duration : 0;
            }}
          >
            <track kind="captions" />
          </video>
        {:else}
          <p class="note" role="alert">{mediaError || t("Não deu para abrir este status.")}</p>
        {/if}
      {:else}
        <p class="note">{t("Mensagem não suportada")}</p>
      {/if}
    </div>

    {#if item?.text && item.kind !== "text"}
      <p class="caption">{item.text}</p>
    {/if}

    <button class="zone left" onclick={prev} aria-label={t("Status anterior")} title={t("Status anterior")} tabindex="-1">
      <ChevronLeft size={22} />
    </button>
    <button class="zone right" onclick={next} aria-label={t("Próximo status")} title={t("Próximo status")} tabindex="-1">
      <ChevronRight size={22} />
    </button>
  </div>
</Modal>

<style>
  .viewer {
    position: relative;
    height: min(78vh, 640px);
    min-height: 320px;
    display: flex;
    flex-direction: column;
    color: #fff;
    overflow: hidden;
  }
  .bars {
    position: relative;
    z-index: 3;
    display: flex;
    gap: 3px;
    padding: 8px 10px 0;
  }
  .bar {
    flex: 1;
    height: 3px;
    border-radius: 2px;
    overflow: hidden;
    background: rgb(255 255 255 / 0.32);
  }
  .fill {
    display: block;
    height: 100%;
    background: #fff;
  }
  .head {
    position: relative;
    z-index: 3;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
  }
  .avatar {
    flex: none;
    width: 32px;
    height: 32px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: rgb(255 255 255 / 0.22);
    font-size: 12px;
    font-weight: 600;
  }
  .who {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    font-size: 13px;
    text-shadow: 0 1px 2px rgb(0 0 0 / 0.5);
  }
  .who strong {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .who span {
    font-size: 11.5px;
    opacity: 0.85;
  }
  .ctl {
    display: inline-grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border: 0;
    border-radius: 50%;
    background: rgb(0 0 0 / 0.28);
    color: #fff;
  }
  .ctl:hover {
    background: rgb(0 0 0 / 0.5);
  }
  .stage {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    padding: 90px 28px 70px;
    z-index: 1;
  }
  .big {
    margin: 0;
    max-height: 100%;
    overflow: hidden;
    font-size: clamp(20px, 5vw, 28px);
    font-weight: 600;
    line-height: 1.3;
    text-align: center;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .stage img,
  .stage video {
    max-width: 100%;
    max-height: 100%;
    object-fit: contain;
  }
  .note {
    margin: 0;
    text-align: center;
    font-size: 14px;
    opacity: 0.9;
  }
  .caption {
    position: absolute;
    inset: auto 0 0 0;
    z-index: 3;
    margin: 0;
    max-height: 30%;
    overflow-y: auto;
    padding: 28px 16px 16px;
    background: linear-gradient(transparent, rgb(0 0 0 / 0.6));
    font-size: 14px;
    text-align: center;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    pointer-events: none;
  }
  .zone {
    position: absolute;
    top: 96px;
    bottom: 80px;
    z-index: 2;
    width: 30%;
    display: flex;
    align-items: center;
    padding: 0 8px;
    border: 0;
    background: transparent;
    color: #fff;
    opacity: 0;
    transition: opacity 0.12s;
  }
  .zone.left {
    left: 0;
    justify-content: flex-start;
  }
  .zone.right {
    right: 0;
    justify-content: flex-end;
  }
  .zone:hover {
    opacity: 0.9;
  }
  .viewer :global(.spin) {
    animation: sv-spin 1s linear infinite;
  }
  @keyframes sv-spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
