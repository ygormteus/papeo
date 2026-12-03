<script lang="ts">
  import { onMount, tick } from "svelte";
  import { t } from "../i18n.svelte";
  import {
    HEADER_H,
    HEADER_W,
    MAX_COL,
    MAX_ROW,
    cellLabel,
    type Rect,
    type SheetData,
  } from "./data";
  import { Geometry, drawGrid, type Palette } from "./draw";
  import { spillWhy } from "./errors";
  import { selRect, type Edit, type Sel } from "./sel";

  let {
    data,
    version,
    theme,
    sheet,
    sel = $bindable(),
    edit = $bindable(),
    onviewport,
    onstartedit,
    onfinish,
    oncommit,
    oncancel,
    onclear,
    oncontext,
    onresizeaxis,
    onselect,
  }: {
    data: SheetData;
    /** Muda a cada dado novo: pede um novo desenho. */
    version: number;
    theme: string;
    sheet: number;
    sel: Sel;
    edit: Edit | null;
    onviewport: (visible: Rect) => void;
    onstartedit: (opts: { text?: string; mode: "enter" | "edit" }) => void;
    /** Grava a edição em curso antes de mexer na seleção; `false` se não deu. */
    onfinish: () => Promise<boolean>;
    oncommit: (move: "down" | "up" | "right" | "left") => void;
    oncancel: () => void;
    onclear: () => void;
    oncontext: (e: { kind: "cell" | "col" | "row"; x: number; y: number }) => void;
    onresizeaxis: (kind: "col" | "row", index: number, px: number | null) => void;
    onselect: () => void;
  } = $props();

  let wrap: HTMLDivElement;
  let scroller: HTMLDivElement;
  let canvas: HTMLCanvasElement;
  let editor = $state<HTMLTextAreaElement>();

  let cw = $state(800);
  let ch = $state(500);
  let sx = $state(0);
  let sy = $state(0);
  let vrows = $state(1000);
  let vcols = $state(50);
  let guide = $state<{ x?: number; y?: number } | null>(null);
  let pal: Palette | null = null;
  let frame = 0;
  let announce = $state("");

  const geometry = () => new Geometry(data, cw, ch, sx, sy);

  // Tamanho virtual: o último dado + folga, no mínimo 1000 × 50; cresce ao
  // chegar perto do fim (R18: nada além do visível vira elemento do DOM).
  $effect(() => {
    version;
    vrows = Math.max(vrows, 1000, data.lastRow + 1 + 200);
    vcols = Math.max(vcols, 50, data.lastCol + 1 + 10);
  });

  const spacerW = $derived.by(() => {
    version;
    return data.cols.start(vcols) + HEADER_W;
  });
  const spacerH = $derived.by(() => {
    version;
    return data.rows.start(vrows) + HEADER_H;
  });

  function readPalette(): Palette {
    const cs = getComputedStyle(document.documentElement);
    const v = (name: string, fallback: string) => cs.getPropertyValue(name).trim() || fallback;
    return {
      paper: v("--bg", "#ffffff"),
      headerBg: v("--bg-subtle", "#f4f4f5"),
      headerSel: v("--bg-hover", "#efeff1"),
      headerText: v("--text-muted", "#71717a"),
      headerSelText: v("--text", "#18181b"),
      line: v("--border", "#e6e6e8"),
      lineStrong: v("--border-strong", "#d4d4d8"),
      accent: v("--accent", "#3b82f6"),
      warn: v("--warn", "#d97706"),
      danger: v("--danger", "#dc2626"),
      font: v("--font", "sans-serif"),
    };
  }

  function draw() {
    frame = 0;
    if (!canvas || cw <= 0 || ch <= 0) return;
    pal ??= readPalette();
    const dpr = window.devicePixelRatio || 1;
    const pw = Math.round(cw * dpr);
    const ph = Math.round(ch * dpr);
    if (canvas.width !== pw || canvas.height !== ph) {
      canvas.width = pw;
      canvas.height = ph;
    }
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const r = selRect(sel);
    drawGrid(ctx, { g: geometry(), pal, dpr, sel: r, active: { r: sel.ar, c: sel.ac }, guide });
  }

  function schedule() {
    if (!frame) frame = requestAnimationFrame(draw);
  }

  $effect(() => {
    version;
    sx;
    sy;
    cw;
    ch;
    guide;
    sel.ar;
    sel.ac;
    sel.fr;
    sel.fc;
    schedule();
  });

  $effect(() => {
    theme;
    pal = null;
    schedule();
  });

  // Região visível (para pedir os dados) sempre que a rolagem ou o tamanho mudam.
  $effect(() => {
    sx;
    sy;
    cw;
    ch;
    version;
    const g = geometry();
    const body = g.panes[g.panes.length - 1];
    onviewport({ r1: body.r0, r2: body.r1, c1: body.c0, c2: body.c1 });
  });

  // Cresce a área virtual perto do fim.
  $effect(() => {
    if (sy + ch > spacerH - ch * 2 && vrows < MAX_ROW) vrows = Math.min(MAX_ROW + 1, vrows + 1000);
    if (sx + cw > spacerW - cw * 2 && vcols < MAX_COL) vcols = Math.min(MAX_COL + 1, vcols + 20);
  });

  // Troca de aba: volta ao início.
  $effect(() => {
    sheet;
    if (scroller) {
      scroller.scrollTo(0, 0);
      vrows = 1000;
      vcols = 50;
    }
  });

  // Anúncio da célula ativa (leitor de tela).
  $effect(() => {
    version;
    const text = data.cell(sel.ar, sel.ac)?.text ?? "";
    announce = `${cellLabel(sel.ar, sel.ac)}${text ? `: ${text}` : `: ${t("vazia")}`}`;
  });

  onMount(() => {
    const ro = new ResizeObserver(() => {
      cw = scroller.clientWidth;
      ch = scroller.clientHeight;
    });
    ro.observe(scroller);
    cw = scroller.clientWidth;
    ch = scroller.clientHeight;
    const dpr = matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
    const onDpr = () => schedule();
    dpr.addEventListener("change", onDpr);
    scroller.focus({ preventScroll: true });
    return () => {
      ro.disconnect();
      dpr.removeEventListener("change", onDpr);
      cancelAnimationFrame(frame);
      stopAuto();
    };
  });

  function onscroll() {
    sx = scroller.scrollLeft;
    sy = scroller.scrollTop;
  }

  // ---- posição ----

  const local = (e: { clientX: number; clientY: number }) => {
    const b = wrap.getBoundingClientRect();
    return { x: e.clientX - b.left, y: e.clientY - b.top };
  };

  type Hit =
    | { kind: "corner" }
    | { kind: "col"; c: number; edge: boolean }
    | { kind: "row"; r: number; edge: boolean }
    | { kind: "cell"; r: number; c: number };

  function hitTest(x: number, y: number): Hit {
    const g = geometry();
    if (x < HEADER_W && y < HEADER_H) return { kind: "corner" };
    if (y < HEADER_H) {
      const c = g.colAt(x);
      const r = g.rect(0, c);
      // Borda direita da coluna (ou a esquerda da seguinte).
      if (Math.abs(x - (r.x + r.w)) <= 4) return { kind: "col", c, edge: true };
      if (c > 0 && Math.abs(x - r.x) <= 4 && x >= HEADER_W) return { kind: "col", c: c - 1, edge: true };
      return { kind: "col", c, edge: false };
    }
    if (x < HEADER_W) {
      const r = g.rowAt(y);
      const rc = g.rect(r, 0);
      if (Math.abs(y - (rc.y + rc.h)) <= 3) return { kind: "row", r, edge: true };
      if (r > 0 && Math.abs(y - rc.y) <= 3 && y >= HEADER_H) return { kind: "row", r: r - 1, edge: true };
      return { kind: "row", r, edge: false };
    }
    return { kind: "cell", r: g.rowAt(y), c: g.colAt(x) };
  }

  // ---- seleção ----

  const clamp = (n: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, n));

  /** Canto superior esquerdo da mescla (a célula "de verdade"). */
  function anchorOf(r: number, c: number): [number, number] {
    const m = data.mergeAt(r, c);
    return m ? [m[0], m[1]] : [r, c];
  }

  function setActive(r: number, c: number, extend = false) {
    r = clamp(r, 0, MAX_ROW);
    c = clamp(c, 0, MAX_COL);
    if (extend) {
      sel = { ...sel, fr: r, fc: c };
    } else {
      const [ar, ac] = anchorOf(r, c);
      sel = { ar, ac, fr: ar, fc: ac };
    }
    onselect();
  }

  function selectRows(a: number, b: number, anchor = a) {
    sel = { ar: anchor, ac: 0, fr: b, fc: MAX_COL };
    onselect();
  }

  function selectCols(a: number, b: number, anchor = a) {
    sel = { ar: 0, ac: anchor, fr: MAX_ROW, fc: b };
    onselect();
  }

  export async function reveal(r: number, c: number) {
    while (r + 50 >= vrows && vrows <= MAX_ROW) vrows += 1000;
    while (c + 5 >= vcols && vcols <= MAX_COL) vcols += 20;
    await tick();
    const g = geometry();
    const bodyW = cw - HEADER_W - g.fw;
    const bodyH = ch - HEADER_H - g.fh;
    if (c >= g.fc) {
      const left = data.cols.start(c) - g.fw;
      const right = data.cols.end(c) - g.fw;
      if (left < sx) scroller.scrollLeft = Math.max(0, left);
      else if (right > sx + bodyW) scroller.scrollLeft = right - bodyW;
    }
    if (r >= g.fr) {
      const top = data.rows.start(r) - g.fh;
      const bottom = data.rows.end(r) - g.fh;
      if (top < sy) scroller.scrollTop = Math.max(0, top);
      else if (bottom > sy + bodyH) scroller.scrollTop = bottom - bodyH;
    }
  }

  export function focus() {
    scroller?.focus({ preventScroll: true });
  }

  /** Move uma célula na direção, saltando as mesclas. */
  function step(r: number, c: number, dr: number, dc: number): [number, number] {
    const m = data.mergeAt(r, c);
    if (m) {
      if (dr > 0) r = m[2];
      if (dr < 0) r = m[0];
      if (dc > 0) c = m[3];
      if (dc < 0) c = m[1];
    }
    return [clamp(r + dr, 0, MAX_ROW), clamp(c + dc, 0, MAX_COL)];
  }

  /** Ctrl+seta: vai ao fim do bloco (só enxerga o que já foi carregado). */
  function jump(r: number, c: number, dr: number, dc: number): [number, number] {
    const filled = (rr: number, cc: number) => data.hasText(rr, cc);
    const limit = dr > 0 ? data.lastRow : dc > 0 ? data.lastCol : 0;
    const pos = dr !== 0 ? r : c;
    const inRange = (n: number) => (dr + dc > 0 ? n <= limit : n >= limit);
    let rr = r;
    let cc = c;
    const nx = () => [rr + dr, cc + dc] as const;
    const [fr0, fc0] = nx();
    if (filled(r, c) && filled(fr0, fc0)) {
      for (;;) {
        const [a, b] = nx();
        if (!inRange(dr !== 0 ? a : b) || !filled(a, b)) break;
        rr = a;
        cc = b;
      }
      return [rr, cc];
    }
    for (;;) {
      const [a, b] = nx();
      const n = dr !== 0 ? a : b;
      if (n < 0 || n > (dr !== 0 ? MAX_ROW : MAX_COL)) break;
      rr = a;
      cc = b;
      if (filled(a, b)) return [rr, cc];
      if (!inRange(n)) break;
    }
    if (dr + dc > 0 && pos >= limit) return dr !== 0 ? [MAX_ROW, c] : [r, MAX_COL];
    return dr + dc > 0 ? (dr !== 0 ? [Math.max(limit, r), c] : [r, Math.max(limit, c)]) : dr !== 0 ? [0, c] : [r, 0];
  }

  function pageRows() {
    return Math.max(1, Math.floor((ch - HEADER_H) / Math.max(1, data.rows.size)) - 1);
  }

  async function move(dr: number, dc: number, extend: boolean, ctrl = false) {
    const fromR = extend ? sel.fr : sel.ar;
    const fromC = extend ? sel.fc : sel.ac;
    const [r, c] = ctrl ? jump(fromR, fromC, dr, dc) : step(fromR, fromC, dr, dc);
    setActive(r, c, extend);
    await reveal(r, c);
  }

  async function onkeydown(e: KeyboardEvent) {
    if (edit || e.isComposing) return;
    const mod = e.ctrlKey || e.metaKey;
    const shift = e.shiftKey;
    switch (e.key) {
      case "ArrowDown":
        e.preventDefault();
        return move(1, 0, shift, mod);
      case "ArrowUp":
        e.preventDefault();
        return move(-1, 0, shift, mod);
      case "ArrowRight":
        e.preventDefault();
        return move(0, 1, shift, mod);
      case "ArrowLeft":
        e.preventDefault();
        return move(0, -1, shift, mod);
      case "Tab":
        e.preventDefault();
        return move(0, shift ? -1 : 1, false);
      case "Enter":
        e.preventDefault();
        return move(shift ? -1 : 1, 0, false);
      case "Home": {
        e.preventDefault();
        const r = mod ? 0 : sel.fr;
        setActive(r, 0, shift);
        return reveal(r, 0);
      }
      case "End":
        if (mod) {
          e.preventDefault();
          setActive(data.lastRow, data.lastCol, shift);
          return reveal(data.lastRow, data.lastCol);
        }
        return;
      case "PageDown":
        e.preventDefault();
        return move(pageRows(), 0, shift);
      case "PageUp":
        e.preventDefault();
        return move(-pageRows(), 0, shift);
      case "Delete":
      case "Backspace":
        e.preventDefault();
        onclear();
        return;
      case "F2":
        e.preventDefault();
        onstartedit({ mode: "edit" });
        return;
      case "Escape":
        return;
    }
    if (mod && e.key.toLowerCase() === "a") {
      e.preventDefault();
      sel = { ar: 0, ac: 0, fr: MAX_ROW, fc: MAX_COL };
      onselect();
      return;
    }
    if (!mod && !e.altKey && e.key.length === 1) {
      e.preventDefault();
      onstartedit({ text: e.key, mode: "enter" });
    }
  }

  // ---- mouse ----

  type Drag =
    | { kind: "cells" }
    | { kind: "rows"; anchor: number }
    | { kind: "cols"; anchor: number }
    | { kind: "resize"; axis: "col" | "row"; index: number; start: number; size: number; px: number };
  let drag: Drag | null = null;
  let lastPointer = { x: 0, y: 0 };
  let auto = 0;

  function stopAuto() {
    if (auto) clearInterval(auto);
    auto = 0;
  }

  function dragTo(x: number, y: number) {
    if (!drag) return;
    const g = geometry();
    if (drag.kind === "resize") {
      const dx = drag.axis === "col" ? x - drag.start : y - drag.start;
      drag.px = Math.max(8, Math.round(drag.size + dx));
      const pos = drag.axis === "col" ? g.xOf(drag.index) + drag.px : g.yOf(drag.index) + drag.px;
      guide = drag.axis === "col" ? { x: pos } : { y: pos };
      return;
    }
    if (drag.kind === "cells") {
      const r = g.rowAt(Math.max(HEADER_H, y));
      const c = g.colAt(Math.max(HEADER_W, x));
      setActive(r, c, true);
    } else if (drag.kind === "rows") {
      selectRows(drag.anchor, g.rowAt(Math.max(HEADER_H, y)), drag.anchor);
    } else {
      selectCols(drag.anchor, g.colAt(Math.max(HEADER_W, x)), drag.anchor);
    }
  }

  function autoscroll() {
    if (!drag || drag.kind === "resize") return;
    const { x, y } = lastPointer;
    const dx = x > cw ? x - cw : x < HEADER_W + geometry().fw ? x - HEADER_W - geometry().fw : 0;
    const dy = y > ch ? y - ch : y < HEADER_H + geometry().fh ? y - HEADER_H - geometry().fh : 0;
    if (drag.kind === "rows") scroller.scrollTop += clamp(dy, -60, 60);
    else if (drag.kind === "cols") scroller.scrollLeft += clamp(dx, -60, 60);
    else {
      scroller.scrollLeft += clamp(dx, -60, 60);
      scroller.scrollTop += clamp(dy, -60, 60);
    }
    dragTo(x, y);
  }

  async function onpointerdown(e: PointerEvent) {
    if (e.button !== 0) return;
    const { x, y } = local(e);
    if (x >= cw || y >= ch) return; // barras de rolagem
    scroller.focus({ preventScroll: true });
    const h = hitTest(x, y);
    e.preventDefault();
    scroller.setPointerCapture(e.pointerId);
    lastPointer = { x, y };
    if (edit && !(await onfinish())) return;
    const shift = e.shiftKey;
    const g = geometry();
    if (h.kind === "corner") {
      sel = { ar: 0, ac: 0, fr: MAX_ROW, fc: MAX_COL };
      onselect();
      return;
    }
    if (h.kind === "col") {
      if (h.edge) {
        drag = { kind: "resize", axis: "col", index: h.c, start: x, size: data.cols.sizeOf(h.c), px: data.cols.sizeOf(h.c) };
        return;
      }
      const anchor = shift ? sel.ac : h.c;
      selectCols(anchor, h.c, anchor);
      drag = { kind: "cols", anchor };
    } else if (h.kind === "row") {
      if (h.edge) {
        drag = { kind: "resize", axis: "row", index: h.r, start: y, size: data.rows.sizeOf(h.r), px: data.rows.sizeOf(h.r) };
        return;
      }
      const anchor = shift ? sel.ar : h.r;
      selectRows(anchor, h.r, anchor);
      drag = { kind: "rows", anchor };
    } else {
      setActive(h.r, h.c, shift);
      drag = { kind: "cells" };
    }
    void g;
    stopAuto();
    auto = window.setInterval(autoscroll, 60);
  }

  function onpointermove(e: PointerEvent) {
    const { x, y } = local(e);
    lastPointer = { x, y };
    if (drag) {
      dragTo(x, y);
      return;
    }
    if (x >= cw || y >= ch) return;
    const h = hitTest(x, y);
    wrap.style.cursor = h.kind === "col" && h.edge ? "col-resize" : h.kind === "row" && h.edge ? "row-resize" : "";
    // Dica das marcas de célula.
    let tip = "";
    if (h.kind === "cell") {
      const [ar, ac] = anchorOf(h.r, h.c);
      const cell = data.cell(ar, ac);
      if (cell?.uncalc) tip = t("Não calculada pelo Papeo: mostra o último valor do Excel");
      else if (cell?.circular) tip = t("Referência circular");
      else if (cell?.spill) tip = spillWhy(cell.spill);
      else {
        const o = data.spillOrigin(ar, ac);
        if (o) tip = t("Parte da matriz dinâmica de {celula} (somente leitura)", { celula: cellLabel(o[0], o[1]) });
      }
    }
    if (scroller.title !== tip) scroller.title = tip;
  }

  function onpointerup(e: PointerEvent) {
    stopAuto();
    const d = drag;
    drag = null;
    if (scroller.hasPointerCapture(e.pointerId)) scroller.releasePointerCapture(e.pointerId);
    if (d?.kind === "resize") {
      guide = null;
      if (Math.abs(d.px - d.size) >= 2) onresizeaxis(d.axis, d.index, d.px);
    }
  }

  async function ondblclick(e: MouseEvent) {
    const { x, y } = local(e);
    if (x >= cw || y >= ch) return;
    const h = hitTest(x, y);
    if (h.kind === "col" && h.edge) onresizeaxis("col", h.c, null);
    else if (h.kind === "row" && h.edge) onresizeaxis("row", h.r, null);
    else if (h.kind === "cell") onstartedit({ mode: "edit" });
  }

  function oncontextmenu(e: MouseEvent) {
    e.preventDefault();
    const { x, y } = local(e);
    if (x >= cw || y >= ch) return;
    const h = hitTest(x, y);
    const r = selRect(sel);
    if (h.kind === "cell") {
      if (h.r < r.r1 || h.r > r.r2 || h.c < r.c1 || h.c > r.c2) setActive(h.r, h.c);
      oncontext({ kind: "cell", x: e.clientX, y: e.clientY });
    } else if (h.kind === "col") {
      if (h.c < r.c1 || h.c > r.c2 || !(r.r1 === 0 && r.r2 === MAX_ROW)) selectCols(h.c, h.c);
      oncontext({ kind: "col", x: e.clientX, y: e.clientY });
    } else if (h.kind === "row") {
      if (h.r < r.r1 || h.r > r.r2 || !(r.c1 === 0 && r.c2 === MAX_COL)) selectRows(h.r, h.r);
      oncontext({ kind: "row", x: e.clientX, y: e.clientY });
    }
  }

  // ---- editor da célula ----

  const measureCtx = document.createElement("canvas").getContext("2d");
  const editorBox = $derived.by(() => {
    if (!edit || edit.source !== "cell") return null;
    version;
    const g = new Geometry(data, cw, ch, sx, sy);
    const base = g.cellRect(edit.r, edit.c);
    const style = data.styleOf(edit.r, edit.c);
    const px = Math.max(8, ((style.size ?? 11) * 4) / 3);
    const family = pal?.font ?? "sans-serif";
    let width = base.w;
    const lines = edit.text.split("\n");
    if (measureCtx) {
      measureCtx.font = `${style.b ? "bold " : ""}${style.i ? "italic " : ""}${px}px ${family}`;
      const longest = Math.max(...lines.map((l) => measureCtx.measureText(l).width));
      width = Math.max(base.w, longest + 22);
    }
    const maxW = Math.max(base.w, cw - base.x - 4);
    width = Math.min(width, maxW);
    const height = Math.max(base.h, lines.length * Math.round(px * 1.25) + 8);
    return { x: base.x, y: base.y, w: width, h: height, px, bold: !!style.b, italic: !!style.i };
  });

  $effect(() => {
    if (editor && edit?.source === "cell") {
      editor.focus({ preventScroll: true });
      if (edit.mode === "enter") editor.setSelectionRange(editor.value.length, editor.value.length);
      else editor.setSelectionRange(editor.value.length, editor.value.length);
    }
  });

  function insertNewline() {
    if (!editor || !edit) return;
    const { selectionStart: a, selectionEnd: b } = editor;
    edit.text = `${edit.text.slice(0, a)}\n${edit.text.slice(b)}`;
    void tick().then(() => editor?.setSelectionRange(a + 1, a + 1));
  }

  function editorKey(e: KeyboardEvent) {
    if (!edit || e.isComposing) return;
    e.stopPropagation();
    const arrows: Record<string, "down" | "up" | "right" | "left"> = {
      ArrowDown: "down",
      ArrowUp: "up",
      ArrowRight: "right",
      ArrowLeft: "left",
    };
    if (e.key === "Enter") {
      e.preventDefault();
      if (e.altKey) insertNewline();
      else oncommit(e.shiftKey ? "up" : "down");
    } else if (e.key === "Tab") {
      e.preventDefault();
      oncommit(e.shiftKey ? "left" : "right");
    } else if (e.key === "Escape") {
      e.preventDefault();
      oncancel();
    } else if (edit.mode === "enter" && e.key in arrows && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey) {
      // Modo "digitando": a seta grava e anda, como no Excel.
      e.preventDefault();
      oncommit(arrows[e.key]);
    }
  }
</script>

<div class="grid" bind:this={wrap}>
  <canvas bind:this={canvas} style:width="{cw}px" style:height="{ch}px" aria-hidden="true"></canvas>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div
    class="scroller"
    bind:this={scroller}
    role="grid"
    tabindex="0"
    aria-label={t("Planilha")}
    aria-rowcount={data.lastRow + 1}
    aria-colcount={data.lastCol + 1}
    aria-multiselectable="true"
    {onscroll}
    {onkeydown}
    {onpointerdown}
    {onpointermove}
    {onpointerup}
    onpointercancel={onpointerup}
    {ondblclick}
    {oncontextmenu}
  >
    <div class="spacer" style:width="{spacerW}px" style:height="{spacerH}px"></div>
  </div>
  {#if edit && edit.source === "cell" && editorBox}
    <textarea
      bind:this={editor}
      class="editor"
      class:error={!!edit.error}
      bind:value={edit.text}
      onkeydown={editorKey}
      spellcheck="false"
      autocomplete="off"
      autocapitalize="off"
      aria-label={t("Editar célula {ref}", { ref: cellLabel(edit.r, edit.c) })}
      style:left="{editorBox.x}px"
      style:top="{editorBox.y}px"
      style:width="{editorBox.w}px"
      style:height="{editorBox.h}px"
      style:font-size="{editorBox.px}px"
      style:font-weight={editorBox.bold ? 700 : 400}
      style:font-style={editorBox.italic ? "italic" : "normal"}
    ></textarea>
  {/if}
  <div class="sr-only" aria-live="polite" aria-atomic="true">{announce}</div>
</div>

<style>
  .grid {
    position: relative;
    flex: 1;
    min-height: 0;
    min-width: 0;
    overflow: hidden;
    background: var(--bg-subtle);
  }

  canvas {
    position: absolute;
    top: 0;
    left: 0;
    display: block;
  }

  .scroller {
    position: absolute;
    inset: 0;
    overflow: auto;
    outline: none;
    overscroll-behavior: contain;
  }

  .scroller:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  .spacer {
    pointer-events: none;
  }

  .editor {
    position: absolute;
    z-index: 3;
    margin: 0;
    padding: 2px 4px;
    border: 2px solid var(--accent);
    border-radius: 0;
    background: var(--bg);
    color: var(--text);
    font-family: var(--font);
    line-height: 1.25;
    resize: none;
    outline: none;
    overflow: hidden;
    white-space: pre;
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
  }

  .editor.error {
    border-color: var(--danger);
  }
</style>
