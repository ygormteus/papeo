<script lang="ts">
  import { tick, untrack } from "svelte";
  import { t, tk } from "../i18n.svelte";
  import type { PdfAnnotKind, PdfPageAnnotation, PdfPoint, PdfRect, PdfTextRun } from "../api";
  import {
    HIT_SLOP,
    MIN_BOX,
    NOTE_SIZE,
    between,
    clampPoint,
    contains,
    coreBounds,
    kindBounds,
    rectBox,
    resizable,
    resize,
    toHex,
    translate,
    unboxPoint,
  } from "./annot";
  import { isMarkup, type PdfEditor } from "./editor.svelte";
  import { dragStamp, placeStamp } from "./sign";
  import { blocker, cleanLine, runAt } from "./retext";

  // Camada de edição de uma página (spec 37 R9–R11), no palco da página sem
  // girar (pontos × zoom), como a camada de texto. Desenha a prévia do que a
  // pessoa arrasta, a caixa da anotação selecionada com alças e o campo de
  // texto da nota e da caixa de texto. A anotação gravada aparece na imagem
  // da página, que o trabalhador redesenha a cada alteração.
  let { index, page, zoom, rot, editor, list }: {
    index: number;
    /** Tamanho da página em pontos (já com /Rotate). */
    page: { w: number; h: number };
    zoom: number;
    rot: number;
    editor: PdfEditor;
    list: PdfPageAnnotation[];
  } = $props();

  type Drag =
    | { mode: "draw"; start: PdfPoint; cur: PdfPoint }
    | { mode: "ink"; points: PdfPoint[] }
    | { mode: "stamp"; start: PdfPoint; cur: PdfPoint }
    | { mode: "move"; start: PdfPoint; cur: PdfPoint; target: PdfPageAnnotation & { kind: PdfAnnotKind } }
    | { mode: "resize"; corner: number; cur: PdfPoint; target: PdfPageAnnotation & { kind: PdfAnnotKind } };

  let drag = $state<Drag | null>(null);
  /** Texto em edição: nota ou caixa nova (`target` vazio) ou existente. */
  let draft = $state<{ kind: PdfAnnotKind; target: PdfPageAnnotation | null; text: string } | null>(null);
  /** Texto novo como conteúdo da página (R20), com canto em `at`. */
  let writing = $state<{ at: PdfPoint; text: string } | null>(null);
  let root: HTMLDivElement | undefined = $state();
  let field: HTMLTextAreaElement | undefined = $state();
  let writeField: HTMLTextAreaElement | undefined = $state();
  /** Troca de texto em andamento (R21, R22): o trecho, o texto digitado e,
   *  se a troca na mesma fonte não dá, o motivo (oferece cobrir). */
  let retexting = $state<{ run: PdfTextRun; text: string; problem: string | null } | null>(null);
  let retextField: HTMLInputElement | undefined = $state();
  // Só a lista da versão mostrada: logo depois de uma troca, a anterior
  // teria o texto e os caracteres velhos.
  const runs = $derived.by(() => {
    const got = editor.runs.get(index);
    return got && got.rev === editor.rev ? got.list : [];
  });
  let replacing = false;
  const REASONS: Record<string, string> = {
    fontNotEmbedded: tk("A fonte deste texto não está embutida no PDF."),
    type3: tk("Este texto usa uma fonte desenhada (Type3), que não dá para reescrever."),
    encoding: tk("A codificação da fonte deste texto não é suportada."),
    noUnicode: tk("Não deu para ler os caracteres deste texto."),
    invisible: tk("Este texto é invisível (camada de reconhecimento de texto)."),
    textLocked: tk("Este texto não pôde ser isolado no conteúdo da página."),
  };

  const selected = $derived(editor.selected?.page === index ? editor.find(editor.selected) : null);
  const active = $derived(editor.on && !isMarkup(editor.tool));
  const color = $derived(toHex(editor.color));
  const z = (v: number) => v * zoom;

  /** Ponto do ponteiro em pontos da página. */
  function at(e: PointerEvent | MouseEvent): PdfPoint {
    const paper = root?.closest(".paper");
    if (!paper) return { x: 0, y: 0 };
    const r = paper.getBoundingClientRect();
    return clampPoint(unboxPoint(page, zoom, rot, e.clientX - r.left, e.clientY - r.top), page);
  }

  function hit(p: PdfPoint): PdfPageAnnotation | null {
    for (let i = list.length - 1; i >= 0; i--) if (contains(list[i].rect, p.x, p.y, HIT_SLOP / zoom + 1)) return list[i];
    return null;
  }

  const MAX_INK_POINTS = 10_000;
  const editable = (a: PdfPageAnnotation | null): a is PdfPageAnnotation & { kind: PdfAnnotKind } => !!a?.kind;

  function onpointerdown(e: PointerEvent) {
    if (e.button !== 0 || !active || draft || writing || retexting || editor.busy) return;
    // O `preventDefault` abaixo impede o foco de sair da barra: o foco volta
    // ao documento, onde Delete, setas e Enter agem na seleção.
    root?.closest<HTMLElement>(".scroller")?.focus({ preventScroll: true });
    const p = at(e);
    const tool = editor.tool;
    const corner = (e.target as HTMLElement).dataset?.corner;
    if (tool === "select") {
      if (corner !== undefined && editable(selected)) {
        drag = { mode: "resize", corner: Number(corner), cur: p, target: selected };
      } else {
        const a = hit(p);
        editor.selected = a ? { page: index, index: a.index } : null;
        if (editable(a)) drag = { mode: "move", start: p, cur: p, target: a };
      }
    } else if (tool === "note") {
      const atp = clampPoint({ x: p.x, y: p.y }, { w: page.w - NOTE_SIZE, h: page.h - NOTE_SIZE });
      draft = { kind: { type: "note", at: atp, text: "" }, target: null, text: "" };
      e.preventDefault();
      return;
    } else if (tool === "text") {
      writing = { at: p, text: "" };
      e.preventDefault();
      return;
    } else if (tool === "retext") {
      const run = runAt(runs, p, 2 / zoom);
      if (run) retexting = { run, text: run.text, problem: null };
      e.preventDefault();
      return;
    } else if (tool === "stamp") {
      if (!editor.stamp) return;
      drag = { mode: "stamp", start: p, cur: p };
    } else if (tool === "ink") {
      drag = { mode: "ink", points: [p] };
    } else {
      drag = { mode: "draw", start: p, cur: p };
    }
    try {
      root?.setPointerCapture(e.pointerId);
    } catch {
      // Ponteiro que já soltou: segue sem captura.
    }
    e.preventDefault();
  }

  function onpointermove(e: PointerEvent) {
    if (!drag) return;
    const p = at(e);
    if (drag.mode === "ink") {
      const last = drag.points[drag.points.length - 1];
      // Teto do traço (o papeo-pdf aceita até 20 000 pontos por anotação lida).
      if (drag.points.length < MAX_INK_POINTS && Math.hypot(p.x - last.x, p.y - last.y) >= 1 / zoom + 0.25) drag.points.push(p);
    } else drag.cur = p;
  }

  /** Caixa nova do redimensionamento, com o canto arrastado em `p`. */
  function resized(d: Extract<Drag, { mode: "resize" }>): PdfRect {
    const b = coreBounds(d.target.kind);
    const p = d.cur;
    const r: PdfRect = [...b] as PdfRect;
    if (d.corner === 0 || d.corner === 3) r[0] = Math.min(p.x, b[2] - MIN_BOX);
    else r[2] = Math.max(p.x, b[0] + MIN_BOX);
    if (d.corner === 0 || d.corner === 1) r[1] = Math.min(p.y, b[3] - MIN_BOX);
    else r[3] = Math.max(p.y, b[1] + MIN_BOX);
    return r;
  }

  async function onpointerup() {
    const d = drag;
    drag = null;
    if (!d) return;
    const tool = editor.tool;
    if (d.mode === "ink") {
      await editor.add(index, { type: "ink", strokes: [d.points], width: editor.width });
    } else if (d.mode === "stamp") {
      const s = editor.stamp;
      if (!s) return;
      await editor.placeStamp(index, dragStamp(d.start, d.cur, s.aspect, page) ?? placeStamp(d.start, s.aspect, page));
    } else if (d.mode === "draw") {
      const r = between(d.start, d.cur);
      const big = r[2] - r[0] >= MIN_BOX || r[3] - r[1] >= MIN_BOX;
      if (tool === "erase") {
        if (big) await editor.erase(index, rectBox(r));
        return;
      }
      if (tool === "textBox") {
        const rect = big
          ? rectBox(r)
          : { x: Math.min(d.start.x, page.w - 180), y: Math.min(d.start.y, page.h - 40), w: 180, h: 40 };
        draft = { kind: { type: "textBox", rect, text: "", size: editor.size, border: null }, target: null, text: "" };
      } else if (!big) return;
      else if (tool === "rectangle" || tool === "ellipse") {
        await editor.add(index, { type: "shape", kind: tool, rect: rectBox(r), width: editor.width, fill: null });
      } else if (tool === "line" || tool === "arrow") {
        await editor.add(index, { type: "line", from: d.start, to: d.cur, width: editor.width, arrow: tool === "arrow" });
      }
    } else if (d.mode === "move") {
      const dx = d.cur.x - d.start.x;
      const dy = d.cur.y - d.start.y;
      if (Math.hypot(dx, dy) < 0.5) return;
      const a = d.target;
      await editor.replace({ page: index, index: a.index }, translate(a.kind, dx, dy, page), a.color ?? editor.color, a.author);
    } else {
      const a = d.target;
      await editor.replace({ page: index, index: a.index }, resize(a.kind, resized(d)), a.color ?? editor.color, a.author);
    }
  }

  /** Duplo clique numa nota ou caixa de texto: edita o texto. */
  function ondblclick(e: MouseEvent) {
    if (!active || editor.tool !== "select") return;
    const a = hit(at(e));
    if (!editable(a) || (a.kind.type !== "note" && a.kind.type !== "textBox")) return;
    editor.selected = { page: index, index: a.index };
    draft = { kind: a.kind, target: a, text: a.kind.text };
  }

  // Enter no teclado com uma nota ou caixa selecionada: edita o texto.
  $effect(() => {
    const req = editor.textRequest;
    if (!req || req.page !== index) return;
    editor.textRequest = null;
    const a = editor.find(req);
    if (!editable(a) || (a.kind.type !== "note" && a.kind.type !== "textBox")) return;
    draft = { kind: a.kind, target: a, text: a.kind.text };
  });

  $effect(() => {
    if (draft && field) field.focus();
  });
  $effect(() => {
    if (writing && writeField) writeField.focus();
  });
  // "Editar texto": trechos da página (relidos a cada versão).
  $effect(() => {
    if (editor.on && editor.tool === "retext") {
      void editor.rev;
      untrack(() => editor.loadRuns(index).catch(() => {}));
    }
  });
  // Outra ferramenta: a troca aberta fecha (senão a página fica presa).
  $effect(() => {
    if (editor.tool !== "retext" || !editor.on) retexting = null;
  });
  $effect(() => {
    if (retexting && retextField && !retexting.problem) {
      retextField.focus();
      retextField.select();
    }
  });

  /** Enter: troca na mesma fonte ou, se não dá, mostra o motivo. */
  async function commitRetext() {
    const r = retexting;
    if (!r || r.problem || replacing) return;
    const text = cleanLine(r.text);
    if (text === r.run.text) {
      retexting = null;
      return;
    }
    const b = blocker(r.run, text);
    if (b) {
      r.problem = "reason" in b ? t(REASONS[b.reason] ?? REASONS.textLocked) : t("A fonte deste texto não tem o caractere \"{c}\".", { c: b.char });
      return;
    }
    replacing = true;
    const ok = await editor.replaceText(index, r.run.index, text);
    replacing = false;
    // Falha já avisada pelo editor (motivo do erro); o campo fica aberto.
    if (ok) retexting = null;
  }

  async function coverWrite() {
    const r = retexting;
    if (!r) return;
    retexting = null;
    await editor.coverAndWrite(index, r.run, cleanLine(r.text));
  }

  function onretextkey(e: KeyboardEvent) {
    e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      retexting = null;
    } else if (e.key === "Enter") {
      e.preventDefault();
      void commitRetext();
    }
  }

  let writeCancelled = false;
  let committing = false;
  async function commitWriting() {
    const w = writing;
    if (!w || committing) return;
    if (writeCancelled) {
      writeCancelled = false;
      writing = null;
      return;
    }
    const text = w.text.replace(/\r\n?/g, "\n").replace(/\s+$/, "");
    if (!text.trim()) {
      writing = null;
      return;
    }
    // Recusado (caractere sem fonte, app bloqueado): o campo fica aberto
    // com o texto, para corrigir ou cancelar.
    committing = true;
    const ok = await editor.addText(index, w.at, text);
    committing = false;
    if (ok) writing = null;
    else void tick().then(() => writeField?.focus());
  }

  function onwritekey(e: KeyboardEvent) {
    e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      writeCancelled = true;
      writeField?.blur();
    } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      writeField?.blur();
    }
  }

  /** Prévia do carimbo durante o arrasto (ou no ponto do clique). */
  const stampGhost = $derived.by((): PdfRect | null => {
    const d = drag;
    const s = editor.stamp;
    if (!d || d.mode !== "stamp" || !s) return null;
    const b = dragStamp(d.start, d.cur, s.aspect, page) ?? placeStamp(d.start, s.aspect, page);
    return [b.x, b.y, b.x + b.w, b.y + b.h];
  });

  let cancelled = false;
  async function commit() {
    const d = draft;
    if (!d) return;
    draft = null;
    if (cancelled) {
      cancelled = false;
      return;
    }
    const text = d.text.replace(/\r\n?/g, "\n");
    if (!text.trim()) {
      if (d.target) await editor.remove({ page: index, index: d.target.index });
      return;
    }
    if (d.kind.type !== "note" && d.kind.type !== "textBox") return;
    const kind = { ...d.kind, text };
    if (d.target) {
      if (text === d.target.text) return;
      await editor.replace({ page: index, index: d.target.index }, kind, d.target.color ?? editor.color, d.target.author);
    } else await editor.add(index, kind);
  }

  function onfieldkey(e: KeyboardEvent) {
    e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      cancelled = true;
      field?.blur();
    } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      field?.blur();
    }
  }

  const ghost = $derived.by((): PdfRect | null => {
    const d = drag;
    if (!d) return null;
    if (d.mode === "move") {
      // O mesmo limite que o resultado terá (`translate`).
      const before = kindBounds(d.target.kind);
      const after = kindBounds(translate(d.target.kind, d.cur.x - d.start.x, d.cur.y - d.start.y, page));
      const r = d.target.rect;
      const dx = after[0] - before[0];
      const dy = after[1] - before[1];
      return [r[0] + dx, r[1] + dy, r[2] + dx, r[3] + dy];
    }
    if (d.mode === "resize") return resized(d);
    return null;
  });
  const draftBox = $derived.by((): PdfRect | null => {
    if (!draft) return null;
    const k = draft.kind;
    if (k.type === "textBox") return [k.rect.x, k.rect.y, k.rect.x + k.rect.w, k.rect.y + k.rect.h];
    if (k.type === "note") return [k.at.x, k.at.y, k.at.x + 200, k.at.y + 90];
    return null;
  });
  const CORNERS = [0, 1, 2, 3];
  const cornerAt = (r: PdfRect, c: number) => ({ x: c === 0 || c === 3 ? r[0] : r[2], y: c < 2 ? r[1] : r[3] });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="layer"
  class:active
  class:drawing={active && editor.tool !== "select"}
  bind:this={root}
  {onpointerdown}
  {onpointermove}
  onpointerup={() => void onpointerup()}
  onpointercancel={() => (drag = null)}
  {ondblclick}
>
  {#if editor.on}
    {#each list as a (a.index)}
      <div
        class="ann"
        class:sel={selected?.index === a.index}
        style:left="{z(a.rect[0])}px"
        style:top="{z(a.rect[1])}px"
        style:width="{z(a.rect[2] - a.rect[0])}px"
        style:height="{z(a.rect[3] - a.rect[1])}px"
      ></div>
    {/each}
    {#if selected && editable(selected) && resizable(selected.kind) && !drag}
      {@const b = coreBounds(selected.kind)}
      {#each CORNERS as c (c)}
        {@const pt = cornerAt(b, c)}
        <div
          class="handle"
          data-corner={c}
          style:left="{z(pt.x)}px"
          style:top="{z(pt.y)}px"
          style:cursor={c === 0 || c === 2 ? "nwse-resize" : "nesw-resize"}
        ></div>
      {/each}
    {/if}
  {/if}

  {#if ghost}
    <div
      class="ghost"
      style:left="{z(ghost[0])}px"
      style:top="{z(ghost[1])}px"
      style:width="{z(ghost[2] - ghost[0])}px"
      style:height="{z(ghost[3] - ghost[1])}px"
    ></div>
  {/if}

  {#if editor.on && editor.tool === "retext" && !retexting}
    {#each runs as r (r.index)}
      <div
        class="run"
        style:left="{z(r.rect[0])}px"
        style:top="{z(r.rect[1])}px"
        style:width="{z(r.rect[2] - r.rect[0])}px"
        style:height="{z(r.rect[3] - r.rect[1])}px"
      ></div>
    {/each}
  {/if}

  {#if retexting}
    {@const r = retexting.run}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="retext"
      style:left="{z(r.rect[0]) - 3}px"
      style:top="{z(r.rect[1]) - 3}px"
      onpointerdown={(e) => e.stopPropagation()}
      onkeydown={(e) => {
        if (e.key !== "Escape") return;
        e.preventDefault();
        e.stopPropagation();
        retexting = null;
      }}
    >
      <input
        bind:this={retextField}
        bind:value={retexting.text}
        aria-label={t("Texto da linha")}
        maxlength="1000"
        style:font-size="{Math.max(11, z(r.size))}px"
        style:min-width="{Math.max(160, z(r.rect[2] - r.rect[0]) + 24)}px"
        readonly={!!retexting.problem}
        onkeydown={onretextkey}
      />
      {#if retexting.problem}
        <div class="problem" role="alert">
          <span>{retexting.problem}</span>
          {#if r.upright}
            <span class="hint">{t("Cobrir apaga só da vista: o texto antigo continua no arquivo.")}</span>
            <div class="row">
              <button type="button" data-action="cover-write" onclick={() => void coverWrite()}>{t("Cobrir e escrever por cima")}</button>
              <button type="button" onclick={() => (retexting = null)}>{t("Cancelar")}</button>
            </div>
          {:else}
            <div class="row"><button type="button" onclick={() => (retexting = null)}>{t("Fechar")}</button></div>
          {/if}
        </div>
      {:else}
        <span class="hint">{t("Enter troca, Esc cancela.")}</span>
      {/if}
    </div>
  {/if}

  {#if stampGhost}
    <div
      class="ghost"
      style:left="{z(stampGhost[0])}px"
      style:top="{z(stampGhost[1])}px"
      style:width="{z(stampGhost[2] - stampGhost[0])}px"
      style:height="{z(stampGhost[3] - stampGhost[1])}px"
    ></div>
  {/if}

  {#if drag && (drag.mode === "draw" || drag.mode === "ink")}
    <svg class="preview" width={z(page.w)} height={z(page.h)} viewBox="0 0 {page.w} {page.h}" aria-hidden="true">
      {#if drag.mode === "ink"}
        <polyline
          points={drag.points.map((p) => `${p.x},${p.y}`).join(" ")}
          fill="none"
          stroke={color}
          stroke-width={editor.width}
          stroke-linecap="round"
          stroke-linejoin="round"
        />
      {:else}
        {@const r = between(drag.start, drag.cur)}
        {#if editor.tool === "erase"}
          <rect x={r[0]} y={r[1]} width={r[2] - r[0]} height={r[3] - r[1]} fill={color} stroke="#3b82f6" stroke-width={1 / zoom} stroke-dasharray="4 3" />
        {:else if editor.tool === "line" || editor.tool === "arrow"}
          <line x1={drag.start.x} y1={drag.start.y} x2={drag.cur.x} y2={drag.cur.y} stroke={color} stroke-width={editor.width} stroke-linecap="round" />
        {:else if editor.tool === "ellipse"}
          <ellipse cx={(r[0] + r[2]) / 2} cy={(r[1] + r[3]) / 2} rx={(r[2] - r[0]) / 2} ry={(r[3] - r[1]) / 2} fill="none" stroke={color} stroke-width={editor.width} />
        {:else}
          <rect
            x={r[0]}
            y={r[1]}
            width={r[2] - r[0]}
            height={r[3] - r[1]}
            fill="none"
            stroke={editor.tool === "textBox" ? "#3b82f6" : color}
            stroke-width={editor.tool === "textBox" ? 1 : editor.width}
            stroke-dasharray={editor.tool === "textBox" ? "4 3" : undefined}
          />
        {/if}
      {/if}
    </svg>
  {/if}

  {#if draft && draftBox}
    <textarea
      class="draft"
      class:box={draft.kind.type === "textBox"}
      bind:this={field}
      bind:value={draft.text}
      aria-label={draft.kind.type === "note" ? t("Texto da nota") : t("Texto da caixa")}
      placeholder={t("Escreva o texto. Ctrl/⌘+Enter conclui, Esc cancela.")}
      style:left="{z(draftBox[0])}px"
      style:top="{z(draftBox[1])}px"
      style:width="{z(draftBox[2] - draftBox[0])}px"
      style:min-height="{z(draftBox[3] - draftBox[1])}px"
      style:font-size="{draft.kind.type === 'textBox' ? z(draft.kind.size) : 13}px"
      style:color={draft.kind.type === "textBox" ? color : undefined}
      onkeydown={onfieldkey}
      onblur={() => void commit()}
      onpointerdown={(e) => e.stopPropagation()}
    ></textarea>
  {/if}

  {#if writing}
    <textarea
      class="draft write"
      bind:this={writeField}
      bind:value={writing.text}
      aria-label={t("Texto na página")}
      placeholder={t("Escreva o texto. Ctrl/⌘+Enter conclui, Esc cancela.")}
      style:left="{z(writing.at.x)}px"
      style:top="{z(writing.at.y)}px"
      style:width="{Math.max(120, z(Math.min(240, page.w - writing.at.x)))}px"
      style:font-size="{z(editor.size)}px"
      style:color={color}
      onkeydown={onwritekey}
      onblur={() => void commitWriting()}
      onpointerdown={(e) => e.stopPropagation()}
    ></textarea>
  {/if}
</div>

<style>
  .layer {
    position: absolute;
    inset: 0;
    z-index: 3;
    pointer-events: none;
  }
  .layer.active {
    pointer-events: auto;
  }
  .layer.drawing {
    cursor: crosshair;
  }
  .ann {
    position: absolute;
    border: 1px dashed transparent;
    border-radius: 2px;
  }
  .layer.active:not(.drawing) .ann:hover {
    border-color: rgb(59 130 246 / 0.6);
    cursor: move;
  }
  .ann.sel {
    border: 1.5px solid #3b82f6;
    background: rgb(59 130 246 / 0.06);
  }
  .handle {
    position: absolute;
    width: 10px;
    height: 10px;
    margin: -5px 0 0 -5px;
    background: #fff;
    border: 1.5px solid #3b82f6;
    border-radius: 2px;
  }
  .ghost {
    position: absolute;
    border: 1.5px dashed #3b82f6;
    background: rgb(59 130 246 / 0.08);
    pointer-events: none;
  }
  .preview {
    position: absolute;
    left: 0;
    top: 0;
    pointer-events: none;
    overflow: visible;
  }
  .draft {
    position: absolute;
    z-index: 4;
    box-sizing: border-box;
    padding: 4px 6px;
    border: 1.5px solid #3b82f6;
    border-radius: 4px;
    background: #fffef5;
    color: #18181b;
    font-family: Helvetica, Arial, sans-serif;
    line-height: 1.2;
    resize: both;
    box-shadow: 0 4px 14px rgb(0 0 0 / 0.18);
    outline: none;
  }
  .draft.box {
    background: rgb(255 255 255 / 0.92);
  }
  .run {
    position: absolute;
    border-radius: 2px;
    outline: 1px dashed rgb(59 130 246 / 0.35);
    cursor: text;
  }
  .run:hover {
    outline: 1.5px solid #3b82f6;
    background: rgb(59 130 246 / 0.08);
  }
  .retext {
    position: absolute;
    z-index: 5;
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 3px;
    border-radius: 6px;
    background: var(--bg, #fff);
    color: var(--text, #18181b);
    box-shadow: 0 4px 14px rgb(0 0 0 / 0.22);
    max-width: 420px;
    font-size: 12.5px;
  }
  .retext input {
    box-sizing: border-box;
    padding: 1px 4px;
    border: 1.5px solid #3b82f6;
    border-radius: 4px;
    background: #fffef5;
    color: #18181b;
    font-family: Helvetica, Arial, sans-serif;
    outline: none;
  }
  .retext .hint {
    color: var(--text-muted, #71717a);
  }
  .retext .problem {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 2px 2px 0;
  }
  .retext .row {
    display: flex;
    gap: 6px;
  }
  .retext button {
    height: 26px;
    padding: 0 10px;
    border: 1px solid var(--border-strong, #d4d4d8);
    border-radius: 6px;
    background: var(--bg, #fff);
    color: var(--text, #18181b);
    font: inherit;
    cursor: pointer;
  }
  .retext button:focus-visible {
    outline: 2px solid var(--accent, #3b82f6);
  }
  .draft.write {
    padding: 0 2px;
    background: rgb(255 255 255 / 0.85);
    line-height: 1.1;
  }
</style>
