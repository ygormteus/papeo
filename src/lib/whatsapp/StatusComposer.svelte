<script lang="ts">
  // Publicar status (spec 52, R61): texto sobre cor, foto ou vídeo, com a
  // privacidade e quantas pessoas recebem antes de publicar.
  import { Image as ImageIcon, LoaderCircle, Type, Video as VideoIcon } from "@lucide/svelte";
  import Modal from "../Modal.svelte";
  import { t } from "../i18n.svelte";
  import { size } from "../mail/format";
  import { api, errorMessage, WA_STATUS_COLORS, type WaStatusAudience, type WaStatusItem, type WaStatusPost } from "../api";
  import { photoJpegs, STATUS_VIDEO_BYTES, STATUS_VIDEO_SECONDS, videoInfo } from "./statusMedia";

  let {
    id,
    onposted,
    onclose,
  }: {
    id: string;
    onposted: (item: WaStatusItem) => void;
    onclose: () => void;
  } = $props();

  const MAX_TEXT = 700;

  let mode = $state<"text" | "image" | "video">("text");
  let text = $state("");
  let background = $state(WA_STATUS_COLORS[0]);
  let caption = $state("");
  let file = $state<File | null>(null);
  let previewUrl = $state("");
  let seconds = $state(0);
  let videoThumb = $state<Uint8Array | null>(null);
  let reading = $state(false);
  let busy = $state(false);
  let error = $state("");
  let fileInput = $state<HTMLInputElement>();

  let audience = $state<WaStatusAudience | null>(null);
  let audienceError = $state("");
  let audienceBusy = $state(true);
  let audienceSeq = 0;

  async function loadAudience() {
    const seq = ++audienceSeq;
    audienceBusy = true;
    audienceError = "";
    try {
      const a = await api.waStatusAudience(id);
      if (seq === audienceSeq) audience = a;
    } catch (err) {
      if (seq === audienceSeq) audienceError = errorMessage(err);
    } finally {
      if (seq === audienceSeq) audienceBusy = false;
    }
  }

  $effect(() => {
    void loadAudience();
    return () => {
      audienceSeq++;
    };
  });

  // O que o celular escolheu: "Meus contatos", "exceto…" ou "só com…".
  function modeLabel(m: WaStatusAudience["mode"]) {
    if (m === "contacts") return t("Meus contatos");
    if (m === "except") return t("Meus contatos, exceto…");
    if (m === "only") return t("Compartilhar só com…");
    return "";
  }

  const audienceLine = $derived.by(() => {
    const a = audience;
    if (!a || a.problem) return "";
    const modo = modeLabel(a.mode);
    const n = a.count;
    if (n == null) return modo;
    return n === 1 ? t("Vai para 1 pessoa ({modo})", { modo }) : t("Vai para {n} pessoas ({modo})", { n, modo });
  });
  const blocked = $derived(!audience || !!audience.problem);

  function clearFile() {
    if (previewUrl) URL.revokeObjectURL(previewUrl);
    previewUrl = "";
    file = null;
    seconds = 0;
    videoThumb = null;
  }

  $effect(() => () => {
    if (previewUrl) URL.revokeObjectURL(previewUrl);
  });

  function setMode(next: typeof mode) {
    // Durante a leitura do vídeo não troca (o vídeo lido cairia no modo foto).
    if (next === mode || busy || reading) return;
    mode = next;
    error = "";
    clearFile();
  }

  async function picked(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const chosen = input.files?.[0];
    input.value = "";
    if (!chosen) return;
    error = "";
    clearFile();
    if (mode === "image") {
      if (!chosen.type.startsWith("image/")) {
        error = t("Escolha uma imagem.");
        return;
      }
      file = chosen;
      previewUrl = URL.createObjectURL(chosen);
      return;
    }
    if (chosen.type !== "video/mp4") {
      error = t("O vídeo precisa ser MP4.");
      return;
    }
    if (chosen.size > STATUS_VIDEO_BYTES) {
      error = t("Vídeo grande demais (o limite é {tamanho}).", { tamanho: size(STATUS_VIDEO_BYTES) });
      return;
    }
    reading = true;
    try {
      const info = await videoInfo(chosen);
      const secs = Math.max(1, Math.round(info.duration));
      if (secs > STATUS_VIDEO_SECONDS) {
        error = t("O vídeo passa de {n} s.", { n: STATUS_VIDEO_SECONDS });
        return;
      }
      file = chosen;
      seconds = secs;
      videoThumb = info.thumb;
      previewUrl = URL.createObjectURL(chosen);
    } catch (err) {
      error = errorMessage(err);
    } finally {
      reading = false;
    }
  }

  const ready = $derived(
    mode === "text" ? text.trim().length > 0 : mode === "image" ? !!file : !!file && !!videoThumb && seconds > 0,
  );

  async function publish() {
    if (busy || reading || !ready || blocked) return;
    busy = true;
    error = "";
    try {
      const cap = caption.trim() || null;
      let item: WaStatusItem;
      if (mode === "text") {
        const post: WaStatusPost = { kind: "text", text: text.trim(), background };
        item = await api.waStatusPost(id, post);
      } else if (mode === "image" && file) {
        const { photo, thumb } = await photoJpegs(file);
        item = await api.waStatusPost(id, { kind: "image", caption: cap }, photo, thumb);
      } else if (mode === "video" && file && videoThumb) {
        const bytes = new Uint8Array(await file.arrayBuffer());
        item = await api.waStatusPost(id, { kind: "video", caption: cap, seconds }, bytes, videoThumb);
      } else {
        return;
      }
      onposted(item);
    } catch (err) {
      error = errorMessage(err);
    } finally {
      busy = false;
    }
  }

  function submit(e: SubmitEvent) {
    e.preventDefault();
    void publish();
  }
</script>

<Modal onclose={() => !busy && onclose()} label={t("Novo status")} width={460}>
  <form class="composer" onsubmit={submit}>
    <h2>{t("Novo status")}</h2>

    <div class="modes" role="group" aria-label={t("Tipo de status")}>
      <button type="button" class="mode" class:on={mode === "text"} aria-pressed={mode === "text"} onclick={() => setMode("text")} disabled={busy || reading}>
        <Type size={15} /> {t("Texto")}
      </button>
      <button type="button" class="mode" class:on={mode === "image"} aria-pressed={mode === "image"} onclick={() => setMode("image")} disabled={busy || reading}>
        <ImageIcon size={15} /> {t("Foto")}
      </button>
      <button type="button" class="mode" class:on={mode === "video"} aria-pressed={mode === "video"} onclick={() => setMode("video")} disabled={busy || reading}>
        <VideoIcon size={15} /> {t("Vídeo")}
      </button>
    </div>

    {#if mode === "text"}
      <div class="canvas" style:background>
        <!-- svelte-ignore a11y_autofocus -->
        <textarea
          bind:value={text}
          maxlength={MAX_TEXT}
          placeholder={t("Escreva o status")}
          aria-label={t("Texto do status")}
          disabled={busy}
          autofocus
        ></textarea>
      </div>
      <div class="meta">
        <div class="swatches" role="group" aria-label={t("Cor de fundo")}>
          {#each WA_STATUS_COLORS as c, i (c)}
            <button
              type="button"
              class="swatch"
              class:on={background === c}
              style:background={c}
              aria-pressed={background === c}
              aria-label={t("Cor {n}", { n: i + 1 })}
              title={t("Cor {n}", { n: i + 1 })}
              onclick={() => (background = c)}
              disabled={busy}
            ></button>
          {/each}
        </div>
        <span class="count">{text.length}/{MAX_TEXT}</span>
      </div>
    {:else}
      <input
        bind:this={fileInput}
        class="file"
        type="file"
        accept={mode === "image" ? "image/*" : "video/mp4"}
        onchange={picked}
        tabindex="-1"
        aria-hidden="true"
      />
      <div class="pick">
        <button type="button" class="btn" onclick={() => fileInput?.click()} disabled={busy || reading}>
          {#if reading}<LoaderCircle size={14} class="spin" />{/if}
          {mode === "image" ? t("Escolher foto") : t("Escolher vídeo (MP4)")}
        </button>
        {#if file}
          <span class="muted">{file.name} · {size(file.size)}{mode === "video" ? ` · ${seconds} s` : ""}</span>
        {:else if mode === "video"}
          <span class="muted">{t("Até {tamanho} e {n} s.", { tamanho: size(STATUS_VIDEO_BYTES), n: STATUS_VIDEO_SECONDS })}</span>
        {/if}
      </div>
      {#if previewUrl}
        <div class="media">
          {#if mode === "image"}
            <img src={previewUrl} alt={t("Prévia da foto")} />
          {:else}
            <video src={previewUrl} controls muted playsinline aria-label={t("Prévia do vídeo")}><track kind="captions" /></video>
          {/if}
        </div>
      {/if}
      <label class="lbl" for="status-caption">{t("Legenda (opcional)")}</label>
      <input id="status-caption" class="inp" type="text" bind:value={caption} maxlength={MAX_TEXT} disabled={busy} autocomplete="off" />
    {/if}

    <div class="audience" role="status" aria-live="polite">
      {#if audienceBusy}
        <LoaderCircle size={13} class="spin" /> {t("Vendo quem recebe…")}
      {:else if audienceError}
        <span class="error">{audienceError}</span>
        <button type="button" class="link" onclick={loadAudience}>{t("Tentar de novo")}</button>
      {:else if audience?.problem}
        <span class="error">{audience.problem}</span>
      {:else}
        {audienceLine}
      {/if}
    </div>

    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="dialog-actions">
      <button type="button" class="btn" onclick={onclose} disabled={busy}>{t("Cancelar")}</button>
      <button type="submit" class="btn btn-primary" disabled={busy || reading || !ready || blocked}>
        {#if busy}<LoaderCircle size={14} class="spin" />{/if}
        {t("Publicar")}
      </button>
    </div>
  </form>
</Modal>

<style>
  .composer h2 {
    margin: 0 0 10px;
    font-size: 17px;
  }
  .modes {
    display: flex;
    gap: 6px;
    margin-bottom: 10px;
  }
  .mode {
    flex: 1;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    height: 34px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
  }
  .mode.on {
    border-color: var(--primary);
    background: var(--bg-hover);
    font-weight: 600;
  }
  .canvas {
    display: grid;
    min-height: 180px;
    border-radius: 12px;
    overflow: hidden;
  }
  .canvas textarea {
    box-sizing: border-box;
    width: 100%;
    min-height: 180px;
    padding: 20px;
    resize: none;
    border: 0;
    outline: none;
    background: transparent;
    color: #fff;
    font: inherit;
    font-size: 20px;
    font-weight: 600;
    text-align: center;
    line-height: 1.3;
  }
  .canvas textarea::placeholder {
    color: rgb(255 255 255 / 0.7);
  }
  .canvas:focus-within {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .meta {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-top: 8px;
  }
  .swatches {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .swatch {
    width: 24px;
    height: 24px;
    padding: 0;
    border: 2px solid transparent;
    border-radius: 50%;
    box-shadow: 0 0 0 1px var(--border);
  }
  .swatch.on {
    border-color: var(--bg);
    box-shadow: 0 0 0 2px var(--primary);
  }
  .count {
    font-size: 12px;
    color: var(--text-muted);
  }
  .file {
    position: absolute;
    width: 1px;
    height: 1px;
    opacity: 0;
    pointer-events: none;
  }
  .pick {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .muted {
    font-size: 12.5px;
    color: var(--text-muted);
    overflow-wrap: anywhere;
  }
  .media {
    margin-top: 10px;
    display: grid;
    place-items: center;
    max-height: 240px;
    overflow: hidden;
    border-radius: 10px;
    background: var(--bg-hover);
  }
  .media img,
  .media video {
    max-width: 100%;
    max-height: 240px;
  }
  .lbl {
    display: block;
    margin: 10px 0 4px;
    font-size: 13px;
    font-weight: 500;
  }
  .inp {
    width: 100%;
    box-sizing: border-box;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    outline: none;
  }
  .inp:focus {
    border-color: var(--primary);
  }
  .audience {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin-top: 12px;
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--bg-subtle, var(--bg-hover));
    font-size: 13px;
  }
  .error {
    margin: 8px 0 0;
    font-size: 13px;
    color: var(--danger);
  }
  .audience .error {
    margin: 0;
  }
  .link {
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    color: var(--accent);
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .dialog-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 14px;
  }
  .composer :global(.spin) {
    animation: sc-spin 1s linear infinite;
  }
  @keyframes sc-spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
