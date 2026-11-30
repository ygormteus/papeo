<script lang="ts">
  import { Trash2 } from "@lucide/svelte";
  import Modal from "../Modal.svelte";
  import { t, tk } from "../i18n.svelte";
  import { pdfApi, type PdfMark, type PdfPoint, type PdfSignature } from "../api";
  import scriptFont from "../../../crates/papeo-pdf/fonts/DancingScript-Regular.ttf?url";
  import { INK_ASPECT, MAX_INK_TOTAL, MAX_STROKES, cleanTyped, inkPolylines, normalizeInk, pngBase64 } from "./sign";

  // Assinatura visual (spec 37 R17–R19): desenhar, digitar o nome na fonte
  // manuscrita do Papeo ou importar uma imagem; até 5 guardadas neste
  // computador, cifradas. O diálogo avisa que não é assinatura digital.
  let { onclose, onuse }: {
    onclose: () => void;
    /** Assinatura escolhida e a proporção dela (largura/altura). */
    onuse: (mark: PdfMark, aspect: number) => void;
  } = $props();

  const MAX = 5;
  /** Maior lado da imagem guardada (pixels) e teto do base64. */
  const IMAGE_SIDE = 1200;
  const MAX_IMAGE = 2_000_000;
  const FONT = "Papeo Script";
  const ERRORS: Record<string, string> = {
    full: tk("Já há 5 assinaturas guardadas. Exclua uma para guardar outra."),
    badSignature: tk("Essa assinatura não pôde ser usada."),
    signatureTooLarge: tk("A imagem é grande demais."),
    signaturesUnreadable: tk("As assinaturas guardadas não puderam ser lidas."),
  };

  let tab = $state<"draw" | "type" | "image">("draw");
  let saved = $state<PdfSignature[]>([]);
  let keep = $state(true);
  let error = $state("");
  let busy = $state(false);
  let typed = $state("");
  let image = $state<{ png: string; aspect: number } | null>(null);
  let strokes = $state<PdfPoint[][]>([]);
  let points = 0;
  /** A lista guardada não abre (cofre ou arquivo): oferece apagar. */
  let unreadable = $state(false);
  let canvas: HTMLCanvasElement | undefined = $state();
  let drawing = false;

  // Fonte manuscrita do Papeo (a mesma embutida no PDF), carregada uma vez.
  let fontReady = $state(false);
  $effect(() => {
    if (![...document.fonts].some((f) => f.family === FONT)) {
      document.fonts.add(new FontFace(FONT, `url(${scriptFont})`));
    }
    void document.fonts.load(`32px "${FONT}"`).then(() => (fontReady = true), () => (fontReady = true));
  });

  $effect(() => {
    pdfApi.signatures().then(
      (list) => {
        saved = list;
        keep = list.length < MAX;
      },
      (e) => {
        if (String(e) !== "signaturesUnreadable") return;
        unreadable = true;
        keep = false;
      },
    );
  });

  async function clearAll() {
    try {
      saved = await pdfApi.deleteSignature(null);
      unreadable = false;
      keep = true;
      error = "";
    } catch {
      error = t("Não deu para excluir a assinatura.");
    }
  }

  // Quadro de desenho: redesenha os traços (também ao mudar o tamanho).
  function paint() {
    const c = canvas;
    const ctx = c?.getContext("2d");
    if (!c || !ctx) return;
    const ratio = window.devicePixelRatio || 1;
    const w = c.clientWidth;
    const h = c.clientHeight;
    if (c.width !== Math.round(w * ratio)) c.width = Math.round(w * ratio);
    if (c.height !== Math.round(h * ratio)) c.height = Math.round(h * ratio);
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    ctx.clearRect(0, 0, w, h);
    ctx.strokeStyle = "#111827";
    ctx.lineWidth = 2.2;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    for (const s of strokes) {
      ctx.beginPath();
      s.forEach((p, i) => (i ? ctx.lineTo(p.x, p.y) : ctx.moveTo(p.x, p.y)));
      if (s.length === 1) ctx.lineTo(s[0].x + 0.1, s[0].y);
      ctx.stroke();
    }
  }
  $effect(() => {
    if (tab === "draw" && canvas) paint();
  });

  function point(e: PointerEvent): PdfPoint {
    const r = canvas!.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  }
  function down(e: PointerEvent) {
    if (e.button !== 0 || strokes.length >= MAX_STROKES || points >= MAX_INK_TOTAL) return;
    drawing = true;
    points++;
    canvas?.setPointerCapture(e.pointerId);
    strokes = [...strokes, [point(e)]];
    paint();
  }
  function move(e: PointerEvent) {
    if (!drawing) return;
    const s = strokes[strokes.length - 1];
    const p = point(e);
    const last = s[s.length - 1];
    if (points < MAX_INK_TOTAL && Math.hypot(p.x - last.x, p.y - last.y) >= 1.5) {
      points++;
      s.push(p);
      paint();
    }
  }
  function up() {
    drawing = false;
  }

  /** Imagem importada → PNG reduzido (PNG ou JPEG passam pelo canvas). */
  async function pick(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = "";
    error = "";
    image = null;
    if (!file) return;
    if (!/^image\/(png|jpeg)$/.test(file.type)) {
      error = t("Escolha uma imagem PNG ou JPEG.");
      return;
    }
    const url = URL.createObjectURL(file);
    try {
      const img = new Image();
      img.src = url;
      await img.decode();
      let scale = Math.min(1, IMAGE_SIDE / Math.max(img.naturalWidth, img.naturalHeight));
      for (let i = 0; i < 6; i++) {
        const w = Math.max(1, Math.round(img.naturalWidth * scale));
        const h = Math.max(1, Math.round(img.naturalHeight * scale));
        const c = document.createElement("canvas");
        c.width = w;
        c.height = h;
        c.getContext("2d")?.drawImage(img, 0, 0, w, h);
        const png = pngBase64(c.toDataURL("image/png"));
        if (png && png.length <= MAX_IMAGE) {
          image = { png, aspect: w / h };
          return;
        }
        scale *= 0.7;
      }
      error = t("A imagem é grande demais.");
    } catch {
      error = t("Essa imagem não pôde ser aberta.");
    } finally {
      URL.revokeObjectURL(url);
    }
  }

  /** Proporção do nome na fonte manuscrita (a altura da linha da fonte). */
  function typedAspect(text: string): number {
    const ctx = document.createElement("canvas").getContext("2d");
    if (!ctx) return 4;
    ctx.font = `100px "${FONT}"`;
    return Math.max(1, ctx.measureText(text).width / 125);
  }

  /** Proporção de uma assinatura guardada. */
  async function aspectOf(mark: PdfMark): Promise<number> {
    if (mark.type === "ink") return INK_ASPECT;
    if (mark.type === "typed") {
      await document.fonts.load(`100px "${FONT}"`).catch(() => {});
      return typedAspect(mark.text);
    }
    const img = new Image();
    img.src = `data:image/png;base64,${mark.png}`;
    await img.decode().catch(() => {});
    return img.naturalWidth && img.naturalHeight ? img.naturalWidth / img.naturalHeight : 1;
  }

  const name = $derived(cleanTyped(typed));
  /** Assinatura nova pronta para usar. */
  const fresh = $derived.by((): { mark: PdfMark; aspect: number } | null => {
    if (tab === "draw") {
      const ink = normalizeInk(strokes);
      return ink ? { mark: { type: "ink", strokes: ink, width: 2 }, aspect: INK_ASPECT } : null;
    }
    if (tab === "type") return name && fontReady ? { mark: { type: "typed", text: name }, aspect: typedAspect(name) } : null;
    return image ? { mark: { type: "image", png: image.png }, aspect: image.aspect } : null;
  });

  async function useFresh() {
    const f = fresh;
    if (!f || busy) return;
    error = "";
    if (keep && !unreadable && saved.length < MAX) {
      busy = true;
      try {
        saved = await pdfApi.saveSignature(f.mark);
      } catch (e) {
        busy = false;
        error = t(ERRORS[String(e)] ?? tk("Não deu para guardar a assinatura."));
        return;
      }
      busy = false;
    }
    onuse(f.mark, f.aspect);
  }

  async function useSaved(s: PdfSignature) {
    onuse(s.mark, await aspectOf(s.mark));
  }

  async function remove(s: PdfSignature) {
    try {
      saved = await pdfApi.deleteSignature(s.id);
    } catch {
      error = t("Não deu para excluir a assinatura.");
    }
  }

  const TABS = [
    { id: "draw", label: tk("Desenhar") },
    { id: "type", label: tk("Digitar") },
    { id: "image", label: tk("Imagem") },
  ] as const;
</script>

<Modal {onclose} label={t("Assinatura")} width={560}>
  <div class="sign">
    <h2>{t("Assinatura")}</h2>
    <p class="note">
      {t("É uma assinatura visual: vira parte da página. Não é assinatura digital (com certificado) e não comprova autoria.")}
    </p>

    {#if unreadable}
      <div class="row">
        <span class="hint">{t("As assinaturas guardadas não puderam ser lidas.")}</span>
        <button type="button" class="text" onclick={() => void clearAll()}>{t("Apagar as guardadas")}</button>
      </div>
    {/if}
    {#if saved.length}
      <div class="saved" role="list" aria-label={t("Assinaturas guardadas")}>
        {#each saved as s (s.id)}
          <div class="item" role="listitem">
            <button type="button" class="pick" title={t("Usar esta assinatura")} aria-label={t("Usar esta assinatura")} onclick={() => void useSaved(s)}>
              {#if s.mark.type === "ink"}
                <svg viewBox="0 0 150 50" aria-hidden="true">
                  {#each inkPolylines(s.mark, 150, 50) as pts, i (i)}
                    <polyline points={pts} fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
                  {/each}
                </svg>
              {:else if s.mark.type === "typed"}
                <span class="script">{s.mark.text}</span>
              {:else}
                <img src="data:image/png;base64,{s.mark.png}" alt="" />
              {/if}
            </button>
            <button type="button" class="del" title={t("Excluir assinatura")} aria-label={t("Excluir assinatura")} onclick={() => void remove(s)}>
              <Trash2 size={14} />
            </button>
          </div>
        {/each}
      </div>
    {/if}

    <div class="tabs" role="tablist" aria-label={t("Nova assinatura")}>
      {#each TABS as tb (tb.id)}
        <button type="button" role="tab" aria-selected={tab === tb.id} class:on={tab === tb.id} onclick={() => ((tab = tb.id), (error = ""))}>
          {t(tb.label)}
        </button>
      {/each}
    </div>

    <div class="pane" role="tabpanel">
      {#if tab === "draw"}
        <canvas
          bind:this={canvas}
          class="pad"
          aria-label={t("Quadro para desenhar a assinatura")}
          onpointerdown={down}
          onpointermove={move}
          onpointerup={up}
          onpointercancel={up}
        ></canvas>
        <div class="row">
          <span class="hint">{t("Desenhe com o mouse, o trackpad ou a caneta.")}</span>
          <button type="button" class="text" disabled={!strokes.length} onclick={() => ((strokes = []), (points = 0), paint())}>{t("Limpar")}</button>
        </div>
      {:else if tab === "type"}
        <label class="field">
          <span>{t("Seu nome")}</span>
          <input bind:value={typed} maxlength="200" autocomplete="name" />
        </label>
        <div class="preview script" aria-hidden="true">{name}</div>
      {:else}
        <label class="field">
          <span>{t("Imagem PNG ou JPEG (fundo transparente fica melhor)")}</span>
          <input type="file" accept="image/png,image/jpeg" onchange={(e) => void pick(e)} />
        </label>
        {#if image}
          <div class="preview"><img src="data:image/png;base64,{image.png}" alt={t("Prévia da imagem")} /></div>
        {/if}
      {/if}
    </div>

    {#if error}<p class="error" role="alert">{error}</p>{/if}

    <div class="foot">
      <label class="keep">
        <input type="checkbox" bind:checked={keep} disabled={unreadable || saved.length >= MAX} />
        <span>{saved.length >= MAX ? t("Guardadas: 5 de 5") : t("Guardar neste computador para usar de novo")}</span>
      </label>
      <span class="grow"></span>
      <button type="button" class="text" onclick={onclose}>{t("Cancelar")}</button>
      <button type="button" class="text primary" data-action="sign-use" disabled={!fresh || busy} onclick={() => void useFresh()}>
        {t("Usar")}
      </button>
    </div>
  </div>
</Modal>

<style>
  .sign {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  h2 {
    margin: 0;
    font-size: 16px;
  }
  .note {
    margin: 0;
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .saved {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .item {
    position: relative;
  }
  .pick {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 150px;
    height: 54px;
    padding: 2px 8px;
    border: 1px solid var(--border-strong);
    border-radius: 8px;
    background: #fff;
    color: #111827;
    cursor: pointer;
    overflow: hidden;
  }
  .pick:hover {
    border-color: var(--accent);
  }
  .pick svg {
    width: 100%;
    height: 100%;
  }
  .pick img {
    max-width: 100%;
    max-height: 100%;
  }
  .pick .script {
    font-size: 24px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .del {
    position: absolute;
    top: -6px;
    right: -6px;
    display: flex;
    width: 22px;
    height: 22px;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--border-strong);
    border-radius: 50%;
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
  }
  .tabs {
    display: flex;
    gap: 4px;
    border-bottom: 1px solid var(--border);
  }
  .tabs button {
    padding: 6px 12px;
    border: 0;
    border-bottom: 2px solid transparent;
    background: transparent;
    color: var(--text-muted);
    font: inherit;
    cursor: pointer;
  }
  .tabs button.on {
    color: var(--text);
    border-bottom-color: var(--accent);
  }
  .pane {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-height: 190px;
  }
  .pad {
    width: 100%;
    aspect-ratio: 3 / 1;
    border: 1px dashed var(--border-strong);
    border-radius: 8px;
    background: #fff;
    touch-action: none;
    cursor: crosshair;
  }
  .row,
  .foot {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .grow {
    flex: 1;
  }
  .hint {
    color: var(--text-muted);
    font-size: 12.5px;
    flex: 1;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .field input:not([type="file"]) {
    height: 32px;
    padding: 0 8px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
  }
  .preview {
    display: flex;
    align-items: center;
    justify-content: center;
    min-height: 110px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: #fff;
    color: #111827;
    overflow: hidden;
  }
  .preview img {
    max-width: 100%;
    max-height: 140px;
  }
  .script {
    font-family: "Papeo Script", cursive;
  }
  .preview.script {
    font-size: 44px;
    white-space: nowrap;
  }
  .error {
    margin: 0;
    color: var(--danger, #dc2626);
  }
  .keep {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
  }
  button.text {
    height: 30px;
    padding: 0 12px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    cursor: pointer;
  }
  button.primary {
    border-color: transparent;
    background: var(--primary);
    color: var(--primary-text);
  }
  button:disabled {
    opacity: 0.45;
    cursor: default;
  }
  button:focus-visible,
  input:focus-visible,
  canvas:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
</style>
