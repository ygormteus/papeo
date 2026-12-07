<script lang="ts">
  // Janela de um documento de texto (spec 50). Desenha o documento como uma
  // folha contínua na largura da página do arquivo, com cabeçalho e rodapé
  // da primeira seção esmaecidos, notas no fim e comentários na margem (R3).
  // Edição (etapa 4, R4–R10): `contenteditable` controlado. Cada
  // `beforeinput` vira uma operação no modelo (`writer/edit.ts`), só os
  // blocos mudados são redesenhados e a edição vai ao backend a cada pausa
  // (`writer_apply`). Acentos por composição: o navegador desenha durante a
  // composição e o modelo recebe o texto no fim. Anexo aberto para ver fica
  // só para leitura até "Editar" (R19).
  import { onMount, tick } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import CloudSaveBar from "./files/CloudSaveBar.svelte";
  import { Download, ExternalLink, FileDown, Minus, Pencil, Plus, Printer, Save, Trash2, X } from "@lucide/svelte";
  import Modal from "./Modal.svelte";
  import { WRITER_ASK_CLOSE, isMac, writerApi } from "./api";
  import { t, tk } from "./i18n.svelte";
  import { sheetError } from "./sheet/errors";
  import { countWords, fromDoc, paragraphs, paraText, toEdit, type Block, type Para } from "./writer/model";
  import { renderBlock, renderBlocks, type RenderCtx } from "./writer/render";
  import { imageType, pt } from "./writer/style";
  import type { DocOut, ParaFmt, RunFmt, WriterMeta } from "./writer/types";
  import * as E from "./writer/edit";
  import { paraEl, select, toPos } from "./writer/dom";
  import Toolbar, { type ToolState } from "./writer/Toolbar.svelte";
  import FindBar from "./writer/FindBar.svelte";

  let meta = $state<WriterMeta>({
    title: "",
    path: null,
    modified: false,
    readOnly: false,
    attachment: false,
    trackRevisions: false,
    lang: "pt-BR",
  });
  let doc = $state.raw<DocOut | null>(null);
  /** O modelo em edição: mudado no lugar pelas operações; `ver` avisa a tela. */
  let body: Block[] = [];
  let ver = $state(0);
  let failure = $state("");
  let notice = $state("");
  /** Caminho do PDF recém-exportado (oferece abrir no leitor, R18). */
  let exported = $state<string | null>(null);
  let exporting = $state(false);
  let theme = $state("light");
  let zoom = $state(1);
  let askClose = $state(false);
  let busy = $state(false);
  /** O aviso de "controlar alterações" ligado já foi fechado (R13). */
  let trackSeen = $state(false);
  let fonts = $state<string[]>([]);

  let headerEl: HTMLDivElement | undefined = $state();
  let bodyEl: HTMLDivElement | undefined = $state();
  let footerEl: HTMLDivElement | undefined = $state();
  let notesEl: HTMLOListElement | undefined = $state();

  const KINDS: Record<string, string> = {
    contentControl: tk("controle de conteúdo"),
    textBox: tk("caixa de texto"),
    shape: tk("forma"),
    chart: tk("gráfico"),
    smartArt: tk("SmartArt"),
    equation: tk("equação"),
    object: tk("objeto incorporado"),
    linkedImage: tk("imagem vinculada"),
    embedded: tk("conteúdo incorporado"),
    subDocument: tk("subdocumento"),
  };
  const kindLabel = (kind: string) => {
    if (kind.startsWith("field:")) return t("campo {nome}", { nome: kind.slice(6).trim().split(/\s+/)[0] ?? "" });
    const known = KINDS[kind];
    return known ? t(known) : t("conteúdo não editável");
  };

  /** Nomes dos estilos embutidos do Word no idioma do Papeo. */
  const STYLE_NAMES: Record<string, string> = {
    normal: tk("Normal"),
    title: tk("Título"),
    subtitle: tk("Subtítulo"),
    "heading 1": tk("Título 1"),
    "heading 2": tk("Título 2"),
    "heading 3": tk("Título 3"),
    "heading 4": tk("Título 4"),
    quote: tk("Citação"),
    "intense quote": tk("Citação intensa"),
    "list paragraph": tk("Parágrafo da lista"),
    "no spacing": tk("Sem espaçamento"),
  };
  const BUILTIN_NAMES: Record<string, string> = {
    Normal: "normal",
    Title: "title",
    Subtitle: "subtitle",
    Heading1: "heading 1",
    Heading2: "heading 2",
    Heading3: "heading 3",
    Quote: "quote",
  };
  const styleName = (name: string) => {
    const k = STYLE_NAMES[name.toLowerCase()];
    return k ? t(k) : name;
  };

  const section = $derived(doc?.sections[0] ?? { width: 11906, height: 16838, margins: [1417, 1417, 1417, 1417] as [number, number, number, number] });
  /** Largura do texto (twips): tabelas e imagens novas cabem nela. */
  const textWidth = $derived(Math.max(section.width - section.margins[1] - section.margins[3], 1440));
  const comments = $derived(doc?.comments ?? []);

  /** Estilos de parágrafo oferecidos (R6): os do arquivo visíveis e os
   *  embutidos que o Papeo sabe criar. */
  const styleList = $derived.by(() => {
    if (!doc) return [];
    const out: { id: string; name: string }[] = [];
    const seen = new Set<string>();
    for (const s of doc.styles) {
      if (s.kind !== "p" || (s.hidden && !s.quick)) continue;
      if (!s.quick && !(s.id in doc.looks && s.id in BUILTIN_NAMES)) continue;
      out.push({ id: s.id, name: styleName(s.name) });
      seen.add(s.id);
    }
    for (const [id, name] of Object.entries(BUILTIN_NAMES)) {
      if (!seen.has(id) && id in doc.looks && !doc.styles.some((s) => s.kind === "p" && s.name.toLowerCase() === name)) {
        out.push({ id, name: styleName(name) });
      }
    }
    return out;
  });

  /** Formatação de um parágrafo sem formatação direta com o estilo. */
  function look(style: string | undefined): { fmt: ParaFmt; run: RunFmt } {
    const l = (style !== undefined ? doc?.looks[style] : undefined) ?? doc?.looks[""];
    return l ? { fmt: l.fmt, run: doc!.fmts[l.run] ?? {} } : { fmt: E.defaultFmt(), run: {} };
  }

  function hasRevision(b: Block): boolean {
    if (b.t === "p") return b.lock === "revision";
    if (b.t === "table") return b.lock === "revision" || b.rows.some((r) => r.cells.some((c) => c.blocks.some(hasRevision)));
    return b.blocks.some(hasRevision);
  }
  const revisions = $derived.by(() => {
    void ver;
    return body.some(hasRevision);
  });

  // ---- tema e título ----

  const systemDark = window.matchMedia("(prefers-color-scheme: dark)");
  $effect(() => {
    document.documentElement.dataset.theme = theme;
  });
  $effect(() => {
    document.title = meta.title + (meta.modified ? " •" : "");
  });

  // ---- desenho ----

  function ctx(d: DocOut): RenderCtx {
    // Número de cada nota pela ordem das chamadas no texto.
    const numbers = new Map<string, number>();
    for (const p of paragraphs(body))
      for (const it of p.items) if (it.t === "keep" && it.item.t === "note") numbers.set(`${it.item.foot}:${it.item.id}`, it.item.number);
    return {
      kindLabel,
      text: {
        pageBreak: t("Quebra de página"),
        sectionBreak: t("Quebra de seção"),
        columnBreak: t("Quebra de coluna"),
        locked: {
          revision: t("Parágrafo com alterações controladas: aceite ou rejeite no Word para editar."),
          field: t("Parágrafo com campo que o Papeo não edita."),
        },
      },
      linkTitle: (i) => {
        const l = d.links[i];
        const target = l?.url ?? (l?.anchor ? `#${l.anchor}` : "");
        return target ? `${target}\n${t("{tecla}+clique para abrir", { tecla: isMac ? "⌘" : "Ctrl" })}` : "";
      },
      noteNumber: (foot, id) => numbers.get(`${foot}:${id}`) ?? 0,
    };
  }

  /** Elemento desenhado de cada bloco do corpo; `stale` são os que mudaram. */
  let drawn = new Map<Block, HTMLElement>();
  const stale = new Set<Block>();
  let drawCtx: RenderCtx | null = null;

  /** Acerta a tela com o corpo: desenha só os blocos novos ou mudados e
   *  põe cada um no lugar (R26). */
  function sync() {
    if (!doc || !bodyEl) return;
    drawCtx ??= ctx(doc);
    const kids = bodyEl.children;
    const next = new Map<Block, HTMLElement>();
    body.forEach((b, i) => {
      let el = drawn.get(b);
      if (!el || stale.has(b)) {
        el = renderBlock(b, drawCtx!);
        void loadImages(el);
      }
      if (el.dataset.b !== String(i)) el.dataset.b = String(i);
      next.set(b, el);
      if (kids[i] !== el) bodyEl!.insertBefore(el, kids[i] ?? null);
    });
    while (kids.length > body.length) kids[kids.length - 1].remove();
    drawn = next;
    stale.clear();
  }

  /** Redesenha tudo (idioma, desfazer, abertura). */
  function drawAll() {
    if (!doc || !bodyEl) return;
    drawCtx = ctx(doc);
    drawn = new Map();
    stale.clear();
    bodyEl.replaceChildren();
    sync();
    const c = drawCtx;
    headerEl?.replaceChildren(...renderBlocks(fromDoc(doc, doc.header), c));
    footerEl?.replaceChildren(...renderBlocks(fromDoc(doc, doc.footer), c));
    if (notesEl) {
      const items = doc.notes.map((n) => {
        const li = document.createElement("li");
        li.value = c.noteNumber?.(n.foot, n.id) || 0;
        li.append(...renderBlocks(fromDoc(doc!, n.blocks), c));
        return li;
      });
      notesEl.replaceChildren(...items);
    }
    if (headerEl) void loadImages(headerEl);
    if (footerEl) void loadImages(footerEl);
  }

  const urls = new Map<string, Promise<string>>();
  async function loadImages(root: HTMLElement) {
    const imgs = root.querySelectorAll<HTMLImageElement>("img.w-img[data-part]");
    for (const img of imgs) {
      const part = img.dataset.part!;
      let url = urls.get(part);
      if (!url) {
        url = writerApi.image(part).then((bytes) => URL.createObjectURL(new Blob([bytes], { type: imageType(part) })));
        urls.set(part, url);
      }
      url.then((u) => (img.src = u)).catch(() => img.classList.add("broken"));
    }
  }

  $effect(() => {
    // Desenha de novo quando o documento, o idioma (os `t()` do desenho) ou
    // o contêiner mudam.
    void doc;
    void bodyEl;
    drawAll();
  });

  async function load() {
    try {
      const [m, d] = await Promise.all([writerApi.meta(), writerApi.doc()]);
      meta = m;
      body = fromDoc(d);
      doc = d;
      ver++;
    } catch (e) {
      failure = sheetError(e);
    }
  }

  // ---- seleção ----

  /** Seleção atual no modelo (âncora e foco), ou `null` fora do texto. */
  let sel = $state.raw<{ a: E.Pos; b: E.Pos } | null>(null);
  const para = (path: E.Path) => {
    try {
      return E.paraAt(body, path);
    } catch {
      return null;
    }
  };

  function readSel(): { a: E.Pos; b: E.Pos } | null {
    const s = window.getSelection();
    if (!s || !s.rangeCount || !bodyEl || !s.anchorNode || !bodyEl.contains(s.anchorNode)) return null;
    const a = toPos(bodyEl, body, s.anchorNode, s.anchorOffset, para);
    const b = s.focusNode ? toPos(bodyEl, body, s.focusNode, s.focusOffset, para) : a;
    return a && b ? { a, b } : null;
  }

  const ordered = (r: { a: E.Pos; b: E.Pos }) => (E.comparePos(r.a, r.b) <= 0 ? [r.a, r.b] : [r.b, r.a]) as [E.Pos, E.Pos];
  const collapsed = (r: { a: E.Pos; b: E.Pos }) => E.comparePos(r.a, r.b) === 0;

  /** Formatação para a próxima letra digitada (Ctrl+B sem seleção…). */
  let pending: RunFmt | null = null;

  function onselectionchange() {
    if (composing) return;
    const r = readSel();
    if (r && sel && E.comparePos(r.a, sel.a) === 0 && E.comparePos(r.b, sel.b) === 0) return;
    sel = r;
    pending = null;
    selectedImage = imageAtSel(r);
  }

  const tools = $derived.by<ToolState>(() => {
    void ver;
    // Sem cursor no texto, a barra mostra o estilo Normal (não caixas vazias).
    const normal = styleList.find((s) => s.id === "Normal")?.id ?? "";
    const empty: ToolState = { run: {}, shown: look(normal || undefined).run, style: normal, align: 0, line: "", bullet: false, numbered: false, inTable: false, locked: true };
    if (!sel) return empty;
    const [a] = ordered(sel);
    const p = para(a.path);
    if (!p) return empty;
    const run = pending ?? E.fmtAt(p, collapsed(sel) ? a.off : a.off + 1);
    const shown = { ...look(p.style).run, ...Object.fromEntries(Object.entries(run ?? {}).filter(([, v]) => v !== undefined && v !== null)) };
    const line = p.fmt.line && p.fmt.line[1] === 0 ? String(+(p.fmt.line[0] / 240).toFixed(2)) : p.fmt.line ? "" : "1";
    return {
      run,
      shown,
      style: p.style ?? normal,
      align: p.fmt.align,
      line,
      bullet: !!p.list?.bullet,
      numbered: !!p.list && !p.list.bullet,
      inTable: a.path.length > 1,
      locked: !!p.lock,
    };
  });

  const words = $derived.by(() => {
    void ver;
    let n = 0;
    for (const p of paragraphs(body)) n += countWords(paraText(p));
    return n;
  });
  const selWords = $derived.by(() => {
    void ver;
    if (!sel || collapsed(sel)) return 0;
    const [a, b] = ordered(sel);
    try {
      return countWords(E.sliceText(E.sliceOf(body, a, b)));
    } catch {
      return 0;
    }
  });

  // ---- operações, desfazer (R10) e envio ao backend ----

  type Snap = { body: Block[]; sel: { a: E.Pos; b: E.Pos } | null };
  let undoStack: Snap[] = [];
  let redoStack: Snap[] = [];
  let canUndo = $state(false);
  let canRedo = $state(false);
  let lastKind = "";
  let lastAt = 0;
  const UNDO_MAX = 200;

  const snapshot = (): Snap => ({ body: structuredClone(body), sel });

  /** Roda uma operação: guarda o desfazer (digitação seguida vira um passo
   *  só), marca os blocos tocados para redesenhar, põe o cursor e agenda o
   *  envio. Recusa (`EditError`) não muda nada e vira aviso. */
  function edit(kind: string, fn: (r: { a: E.Pos; b: E.Pos }) => E.Pos | { a: E.Pos; b: E.Pos } | void, r = sel): boolean {
    if (meta.readOnly || !r) return false;
    const now = Date.now();
    // Digitação seguida entra no passo anterior: sem cópia do corpo.
    const group = kind === "type" && lastKind === "type" && now - lastAt < 1500;
    const snap = group ? null : snapshot();
    // Blocos de cima tocados: os do trecho (antes da operação).
    const [a, b] = ordered(r);
    const before = body.slice(a.path[0], b.path[0] + 1);
    let out: ReturnType<typeof fn>;
    try {
      out = fn(r);
    } catch (e) {
      if (e instanceof E.EditError) {
        say(editError(e.code));
        return false;
      }
      throw e;
    }
    if (snap) {
      undoStack.push(snap);
      if (undoStack.length > UNDO_MAX) undoStack.shift();
    }
    lastKind = kind;
    lastAt = now;
    redoStack = [];
    canUndo = true;
    canRedo = false;
    for (const x of before) stale.add(x);
    const next = out && "path" in out ? { a: out, b: out } : (out ?? r);
    const top = body[next.a.path[0]];
    if (top) stale.add(top);
    if (kind === "list") {
      for (const x of body) if (x.t !== "p" || x.list) stale.add(x);
    } else if (kind !== "format" && (kind !== "type" || !collapsed(r))) {
      for (const x of E.renumberChanged(body)) stale.add(x);
    }
    afterChange(next);
    return true;
  }

  function afterChange(next: { a: E.Pos; b: E.Pos } | null) {
    sync();
    ver++;
    if (next && bodyEl) {
      select(bodyEl, para, next.a, next.b);
      sel = next;
    }
    if (!meta.modified) {
      meta = { ...meta, modified: true };
      // Primeira mudança desde abrir ou salvar: vai já ao backend, que passa
      // a contar o documento como modificado (sair pela bandeja logo depois
      // pergunta em vez de fechar a janela com a edição só na tela).
      unsent = true;
      void flush();
      return;
    }
    scheduleApply();
  }

  let applyTimer: ReturnType<typeof setTimeout> | undefined;
  /** Último envio: `false` se o backend recusou (a edição na tela não foi
   *  aceita; salvar recusa e fechar pergunta até um envio dar certo). */
  let applying: Promise<boolean> = Promise.resolve(true);
  /** Há edição que o backend ainda não recebeu. */
  let unsent = false;
  function scheduleApply() {
    unsent = true;
    clearTimeout(applyTimer);
    applyTimer = setTimeout(() => void flush(), 300);
  }

  /** Manda a edição atual ao backend (pausa, salvar, fechar). Recusada:
   *  avisa e devolve `false` (nada é gravado). */
  async function flush(): Promise<boolean> {
    clearTimeout(applyTimer);
    // Em fila: quem chega enquanto outro envio sai espera o último, para
    // salvar nunca correr antes da edição mais nova.
    for (;;) {
      const cur = applying;
      const ok = await cur;
      if (cur !== applying) continue;
      if (!unsent) return ok;
      unsent = false;
      applying = writerApi.apply(toEdit(body)).then(
        () => true,
        (e) => {
          say(sheetError(e));
          return false;
        },
      );
    }
  }

  function restore(s: Snap) {
    body = s.body;
    drawAll();
    ver++;
    if (s.sel && bodyEl) {
      select(bodyEl, para, s.sel.a, s.sel.b);
      sel = s.sel;
    }
    scheduleApply();
  }

  function undo(redo = false) {
    const from = redo ? redoStack : undoStack;
    const to = redo ? undoStack : redoStack;
    const s = from.pop();
    if (!s) return;
    to.push(snapshot());
    lastKind = "";
    restore(s);
    canUndo = undoStack.length > 0;
    canRedo = redoStack.length > 0;
  }

  function editError(code: string): string {
    switch (code) {
      case "locked":
        return t("Este trecho está travado: aceite ou rejeite as alterações no Word, ou apague o bloco inteiro.");
      case "crossTable":
        return t("Selecione o texto dentro da tabela ou a tabela inteira.");
      case "merged":
        return t("Não dá para fazer isso numa linha ou coluna com células mescladas. Desfaça a mescla no Word antes.");
      default:
        return t("Não foi possível fazer essa alteração aqui.");
    }
  }

  // ---- entrada de texto (R4) ----

  let composing = false;
  let compositionSel: { a: E.Pos; b: E.Pos } | null = null;

  /** Trecho que o navegador ia mudar (`getTargetRanges`), no modelo. */
  function targetOf(e: InputEvent): { a: E.Pos; b: E.Pos } | null {
    const r = e.getTargetRanges?.()[0];
    if (!r || !bodyEl) return null;
    const a = toPos(bodyEl, body, r.startContainer, r.startOffset, para);
    const b = toPos(bodyEl, body, r.endContainer, r.endOffset, para);
    return a && b ? { a, b } : null;
  }

  /** Apaga a seleção (se houver) e devolve onde fica o cursor. */
  function clear(r: { a: E.Pos; b: E.Pos }): E.Pos {
    const [a, b] = ordered(r);
    return collapsed(r) ? a : E.deleteRange(body, a, b);
  }

  /** Estilo do parágrafo novo no fim de um título (R4). */
  function nextLook(p: Para) {
    if (!doc) return null;
    const st = doc.styles.find((s) => s.id === p.style);
    const next = st?.next ?? (p.style && /^(Heading\d|Title|Subtitle)$/.test(p.style) ? "Normal" : undefined);
    if (!next || next === p.style) return null;
    const l = look(next);
    return { style: next, fmt: { ...l.fmt }, mark: l.run };
  }

  function typeText(text: string, r = sel) {
    edit("type", (r) => {
      const at = clear(r);
      return E.insertText(body, at, text, pending ?? undefined);
    }, r);
  }

  function onbeforeinput(e: InputEvent) {
    if (e.isComposing || e.inputType === "insertCompositionText") return;
    e.preventDefault();
    const r = readSel() ?? sel;
    switch (e.inputType) {
      case "insertText":
        if (e.data) typeText(e.data, r);
        break;
      case "insertReplacementText": {
        // Correção do corretor ortográfico: troca o trecho marcado.
        const text = e.data ?? e.dataTransfer?.getData("text/plain") ?? "";
        typeText(text, targetOf(e) ?? r);
        break;
      }
      case "insertParagraph":
        edit("enter", (r) => E.splitPara(body, clear(r), nextLook), r);
        break;
      case "insertLineBreak":
        edit("break", (r) => E.insertItem(body, clear(r), { t: "br", kind: "line" }), r);
        break;
      case "deleteContentBackward":
      case "deleteContentForward":
      case "deleteWordBackward":
      case "deleteWordForward":
      case "deleteSoftLineBackward":
      case "deleteSoftLineForward":
      case "deleteHardLineBackward":
      case "deleteHardLineForward":
      case "deleteByCut":
      case "deleteContent": {
        if (!r) break;
        const back = e.inputType.includes("Backward");
        if (!collapsed(r)) {
          edit("delete", (r) => clear(r), r);
          break;
        }
        const target = targetOf(e);
        if (target && !collapsed(target)) {
          edit("delete", (t) => clear(t), target);
        } else if (back) {
          edit("delete", (r) => E.joinBackward(body, r.a) ?? r.a, r);
        } else {
          edit("delete", (r) => E.joinForward(body, r.a) ?? r.a, r);
        }
        break;
      }
      case "formatBold":
        format({ bold: !tools.run.bold });
        break;
      case "formatItalic":
        format({ italic: !tools.run.italic });
        break;
      case "formatUnderline":
        format({ underline: tools.run.underline ? null : "single" });
        break;
      case "historyUndo":
        undo();
        break;
      case "historyRedo":
        undo(true);
        break;
    }
  }

  function oncompositionstart() {
    composing = true;
    compositionSel = readSel() ?? sel;
  }

  function oncompositionend(e: CompositionEvent) {
    composing = false;
    const r = compositionSel;
    compositionSel = null;
    if (!r) return;
    // O navegador mexeu no DOM durante a composição: o bloco é redesenhado.
    const [a] = ordered(r);
    const top = body[a.path[0]];
    if (top) stale.add(top);
    if (e.data) typeText(e.data, r);
    else {
      sync();
      if (bodyEl) select(bodyEl, para, r.a, r.b);
    }
  }

  // ---- formatação (R5, R6) ----

  function format(change: Partial<Record<keyof RunFmt, unknown>>) {
    if (!sel) return;
    if (collapsed(sel)) {
      // Sem seleção: vale para o que for digitado em seguida.
      pending = E.withChange(tools.run, change);
      ver++;
      return;
    }
    edit("format", (r) => {
      const [a, b] = ordered(r);
      E.formatRange(body, a, b, change);
      return r;
    });
  }

  function clearFormatting() {
    if (!sel) return;
    if (collapsed(sel)) {
      pending = null;
      ver++;
      return;
    }
    edit("format", (r) => {
      const [a, b] = ordered(r);
      E.clearFormat(body, a, b, (p) => look(p.style).run);
      return r;
    });
  }

  const paraOp = (kind: string, fn: (a: E.Pos, b: E.Pos) => void) =>
    edit(kind, (r) => {
      const [a, b] = ordered(r);
      fn(a, b);
      return r;
    });

  function setStyle(id: string) {
    paraOp("style", (a, b) => E.setStyle(body, a, b, id || undefined, look));
  }

  function setAlign(align: number) {
    paraOp("para", (a, b) => E.formatParas(body, a, b, () => ({ align })));
  }

  function indent(delta: 1 | -1) {
    if (!sel) return;
    const [a, b] = ordered(sel);
    const p = para(a.path);
    if (p?.list) {
      edit("list", (r) => {
        E.shiftLevel(body, a, b, delta);
        return r;
      });
      return;
    }
    paraOp("para", (a, b) => E.formatParas(body, a, b, (f) => ({ indLeft: Math.max(0, f.indLeft + 720 * delta) })));
  }

  function setLine(v: string) {
    const n = Number(v);
    if (!n) return;
    paraOp("para", (a, b) => E.formatParas(body, a, b, () => ({ line: [Math.round(n * 240), 0] })));
  }

  let listKeys = 1;
  function toggleList(bullet: boolean) {
    edit("list", (r) => {
      const [a, b] = ordered(r);
      E.toggleList(body, a, b, bullet, () => listKeys++);
      return r;
    });
  }

  function pageBreak() {
    edit("break", (r) => E.insertItem(body, clear(r), { t: "br", kind: "page" }));
  }

  // ---- tabelas (R7, R8) ----

  let tableAsk = $state<{ rows: number; cols: number } | null>(null);

  function insertTable(rows: number, cols: number) {
    tableAsk = null;
    edit("table", (r) => {
      const at = clear(r);
      const p = para(at.path);
      return E.insertTable(body, at.path, rows, cols, textWidth, look(p?.style));
    });
  }

  function tableOp(op: string) {
    if (!sel) return;
    const path = ordered(sel)[0].path;
    const l = look(undefined);
    edit("table", (r) => {
      switch (op) {
        case "rowAbove":
          E.insertRow(body, path, false, l);
          break;
        case "rowBelow":
          E.insertRow(body, path, true, l);
          break;
        case "colLeft":
          E.insertCol(body, path, false, l);
          break;
        case "colRight":
          E.insertCol(body, path, true, l);
          break;
        case "deleteRow": {
          const at = E.tableOf(body, path);
          if (E.deleteRow(body, path) === "table" || !at) return { path: path.slice(0, -3), off: 0 };
          return { path: [...at.tablePath, Math.max(0, at.r - 1), 0, 0], off: 0 };
        }
        case "deleteCol": {
          const at = E.tableOf(body, path);
          if (E.deleteCol(body, path) === "table" || !at) return { path: path.slice(0, -3), off: 0 };
          return { path: [...at.tablePath, at.r, 0, 0], off: 0 };
        }
        case "deleteTable":
          return E.deleteTable(body, path);
      }
      return r;
    });
  }

  // ---- imagens (R9) ----

  /** Imagem selecionada (para mudar o tamanho ou excluir). */
  let selectedImage = $state<{ pos: E.Pos; w: number; h: number } | null>(null);

  function imageAtSel(r: { a: E.Pos; b: E.Pos } | null) {
    if (!r) return null;
    const [a, b] = ordered(r);
    if (E.comparePos(a, b) === 0 || a.path.join() !== b.path.join() || b.off !== a.off + 1) return null;
    const p = para(a.path);
    const it = p && E.itemAt(p, a.off);
    return it?.t === "img" ? { pos: a, w: it.w, h: it.h } : null;
  }

  async function insertImage() {
    if (!sel || meta.readOnly) return;
    const r = sel;
    try {
      const img = await writerApi.pickImage();
      if (!img) return;
      // Pixels a 96 ppp → EMU, no máximo a largura do texto.
      const max = textWidth * 635;
      let w = img.width * 9525;
      let h = img.height * 9525;
      if (w > max) {
        h = Math.round((h * max) / w);
        w = max;
      }
      edit("image", (r) => E.insertItem(body, clear(r), { t: "img", part: img.part, w, h, alt: "" }), r);
    } catch (e) {
      say(sheetError(e));
    }
  }

  function resizeSelected(pct: number) {
    const s = selectedImage;
    if (!s) return;
    const w = Math.round((textWidth * 635 * pct) / 100);
    edit("image", (r) => {
      E.resizeImage(body, s.pos, w);
      return r;
    }, { a: s.pos, b: { path: s.pos.path, off: s.pos.off + 1 } });
    selectedImage = imageAtSel(sel);
  }

  function onmousedown(e: MouseEvent) {
    const img = (e.target as Element).closest?.("img.w-img");
    if (!img || !bodyEl) return;
    // Clique na imagem: seleciona ela inteira (o navegador não seleciona).
    const range = document.createRange();
    range.selectNode(img);
    const s = window.getSelection();
    s?.removeAllRanges();
    s?.addRange(range);
    e.preventDefault();
  }

  // ---- área de transferência (R4) ----

  const CLIP = "application/x-papeo-writer";
  /** Identifica esta abertura do documento (o rótulo da janela se repete
   *  entre execuções do app): links e imagens só colam no mesmo. */
  const clipDoc = crypto.randomUUID();

  function oncopy(e: ClipboardEvent, cut = false) {
    if (!sel || collapsed(sel) || !e.clipboardData) return;
    const [a, b] = ordered(sel);
    let slice: E.Slice;
    try {
      slice = E.sliceOf(body, a, b);
    } catch {
      return;
    }
    e.preventDefault();
    e.clipboardData.setData("text/plain", E.sliceText(slice));
    e.clipboardData.setData(CLIP, JSON.stringify({ doc: clipDoc, slice }));
    if (cut) edit("delete", (r) => clear(r));
  }

  function onpaste(e: ClipboardEvent) {
    e.preventDefault();
    if (!sel || !e.clipboardData) return;
    const own = e.clipboardData.getData(CLIP);
    let slice: E.Slice | null = null;
    if (own) {
      try {
        const data = JSON.parse(own) as { doc?: unknown; slice?: unknown };
        // Só o que o editor sabe criar; links e imagens só no mesmo documento.
        slice = E.cleanSlice(data.slice, data.doc === clipDoc);
      } catch {
        slice = null;
      }
    }
    if (!slice) {
      const text = e.clipboardData.getData("text/plain");
      if (!text) return;
      const r = sel;
      const [a] = ordered(r);
      const p = para(a.path);
      slice = E.sliceFromText(text, p ? E.fmtAt(p, a.off) : {});
    }
    const s = slice;
    edit("paste", (r) => E.insertSlice(body, clear(r), s));
  }

  // ---- localizar e substituir (R10) ----

  let finding = $state(false);
  let replacing = $state(false);
  let query = $state("");
  let replacement = $state("");
  let matchCase = $state(false);
  let wholeWord = $state(false);
  let hit = $state(-1);
  const hits = $derived.by(() => {
    void ver;
    return finding ? E.findAll(body, query, { matchCase, wholeWord }) : [];
  });

  function showHit(i: number) {
    if (!hits.length || !bodyEl) return;
    hit = ((i % hits.length) + hits.length) % hits.length;
    const h = hits[hit];
    const a = { path: h.path, off: h.start };
    const b = { path: h.path, off: h.end };
    select(bodyEl, para, a, b);
    sel = { a, b };
    paraEl(bodyEl, h.path)?.scrollIntoView({ block: "center" });
  }

  function replaceOne() {
    const h = hits[hit] ?? hits[0];
    if (!h) return;
    const i = Math.max(hit, 0);
    edit("replace", () => E.replaceHit(body, h, replacement), { a: { path: h.path, off: h.start }, b: { path: h.path, off: h.end } });
    void tick().then(() => showHit(i));
  }

  function replaceAll() {
    const all = [...hits];
    if (!all.length) return;
    const first = all[0];
    let done = 0;
    edit(
      "replace",
      () => {
        // Do fim para o começo: as posições anteriores continuam valendo.
        for (const h of all.reverse()) {
          try {
            E.replaceHit(body, h, replacement);
            done++;
          } catch {
            // Travados ficam como estão.
          }
        }
        for (const b of body) stale.add(b);
        return { path: first.path, off: first.start };
      },
      { a: { path: first.path, off: first.start }, b: { path: first.path, off: first.start } },
    );
    say(t("{n} substituições", { n: done }));
  }

  function openFind(withReplace: boolean) {
    finding = true;
    replacing = withReplace || replacing;
    if (sel && !collapsed(sel)) {
      const [a, b] = ordered(sel);
      try {
        const text = E.sliceText(E.sliceOf(body, a, b));
        if (text && !text.includes("\n")) query = text;
      } catch {
        // seleção fora do texto
      }
    }
    void tick().then(() => findBar?.focus());
  }
  let findBar: ReturnType<typeof FindBar> | undefined = $state();

  // ---- links (R21) ----

  function onclick(e: MouseEvent) {
    const a = (e.target as Element).closest?.("a.w-link") as HTMLAnchorElement | null;
    if (!a) return;
    e.preventDefault();
    if (!(isMac ? e.metaKey : e.ctrlKey)) return;
    const l = doc?.links[Number(a.dataset.link)];
    if (l?.url) writerApi.openLink(Number(a.dataset.link)).catch(fail);
    else if (l?.anchor) goToBookmark(l.anchor);
  }

  /** Link para um marcador do próprio documento: rola até ele e põe o
   *  cursor no ponto (R21). Marcador fora do corpo: avisa. */
  function goToBookmark(name: string) {
    const target = [...(bodyEl?.querySelectorAll<HTMLElement>(".w-mark[data-bookmark]") ?? [])].find((m) => m.dataset.bookmark === name);
    if (!target) {
      say(t("O marcador {nome} não está no texto do documento.", { nome: name }));
      return;
    }
    target.scrollIntoView({ block: "center" });
    bodyEl?.focus({ preventScroll: true });
    const r = document.createRange();
    r.setStartAfter(target);
    r.collapse(true);
    const s = window.getSelection();
    s?.removeAllRanges();
    s?.addRange(r);
  }

  // ---- modo leitura do anexo (R19) ----

  async function startEditing() {
    try {
      await writerApi.edit();
      meta = await writerApi.meta();
    } catch (e) {
      fail(e);
    }
  }

  async function saveDownload() {
    try {
      const path = await writerApi.saveDownload();
      say(t("Salvo em {caminho}", { caminho: path }));
    } catch (e) {
      fail(e);
    }
  }

  // ---- salvar e fechar (R15–R17) ----

  function fail(e: unknown) {
    say(sheetError(e));
  }

  let noticeTimer: ReturnType<typeof setTimeout> | undefined;
  function say(text: string) {
    notice = text;
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => (notice = ""), 6000);
  }

  /** Disco mudou desde a abertura (R17): sobrescrever ou salvar como. */
  let diskAsk = $state<((choice: "overwrite" | "saveAs" | null) => void) | null>(null);

  /** Grava; `null` se a pessoa desistiu. */
  async function store(as: boolean): Promise<string | null> {
    busy = true;
    try {
      if (!(await flush())) return null;
      if (as) return await writerApi.saveAs();
      try {
        return await writerApi.save();
      } catch (e) {
        if (e !== "changedOnDisk") throw e;
        const choice = await new Promise<"overwrite" | "saveAs" | null>((done) => (diskAsk = done));
        diskAsk = null;
        if (choice === "overwrite") return await writerApi.save(true);
        if (choice === "saveAs") return await writerApi.saveAs();
        return null;
      }
    } finally {
      busy = false;
      const m = await writerApi.meta().catch(() => meta);
      // Digitado durante a gravação e ainda não enviado: continua modificado.
      meta = unsent && !m.modified ? { ...m, modified: true } : m;
    }
  }

  async function save(as: boolean) {
    if (busy || meta.readOnly) return;
    try {
      const path = await store(as);
      if (path) say(t("Salvo em {caminho}", { caminho: path }));
    } catch (e) {
      fail(e);
    }
  }

  /** "Exportar PDF…" e "Imprimir" (R18): o documento como está na tela. */
  async function exportPdf() {
    if (exporting) return;
    exporting = true;
    try {
      await flush();
      const path = await writerApi.exportPdf();
      if (path) exported = path;
    } catch (e) {
      fail(e);
    } finally {
      exporting = false;
    }
  }

  async function print() {
    if (exporting) return;
    exporting = true;
    try {
      await flush();
      await writerApi.print();
    } catch (e) {
      fail(e);
    } finally {
      exporting = false;
    }
  }

  async function requestClose() {
    const sent = await flush();
    const fresh = await writerApi.meta().catch(() => meta);
    if (fresh.modified || !sent) askClose = true;
    else await writerApi.close(false).catch(fail);
  }

  function cancelAsk() {
    askClose = false;
    void writerApi.cancelClose();
  }

  async function saveAndClose() {
    askClose = false;
    try {
      const path = await store(false);
      if (path !== null) await writerApi.close(false);
      else void writerApi.cancelClose();
    } catch (e) {
      void writerApi.cancelClose();
      fail(e);
    }
  }

  async function discardAndClose() {
    askClose = false;
    await writerApi.close(true).catch(fail);
  }

  // ---- zoom e teclado (R10, R28) ----

  const setZoom = (z: number) => {
    fit = false;
    zoom = Math.min(2, Math.max(0.5, Math.round(z * 10) / 10));
  };

  // Janela mais estreita que a folha: o zoom acompanha a largura (sem rolagem
  // lateral) até a pessoa escolher um zoom; Ctrl+0 volta a esse modo.
  let fit = $state(true);
  let scrollEl = $state<HTMLElement>();
  let viewWidth = $state(0);
  $effect(() => {
    if (!scrollEl) return;
    const ro = new ResizeObserver(() => (viewWidth = scrollEl!.clientWidth));
    ro.observe(scrollEl);
    return () => ro.disconnect();
  });
  $effect(() => {
    if (!fit || !viewWidth) return;
    // Folha em px (twips / 15), margens da mesa e a coluna de comentários.
    const need = section.width / 15 + 32 + (comments.length ? 236 : 0);
    zoom = Math.max(0.5, Math.min(1, Math.floor((viewWidth / need) * 20) / 20));
  });

  /** Tab: nível da lista, próxima célula ou tabulação. */
  function onTab(back: boolean) {
    if (!sel) return;
    const [a, b] = ordered(sel);
    const p = para(a.path);
    if (p?.list && (a.off === 0 || !collapsed(sel))) {
      edit("list", (r) => {
        E.shiftLevel(body, a, b, back ? -1 : 1);
        return r;
      });
      return;
    }
    const tbl = E.tableOf(body, a.path);
    if (tbl) {
      // Célula seguinte (ou anterior), no começo do primeiro parágrafo.
      const cells: E.Path[] = [];
      tbl.table.rows.forEach((row, ri) => row.cells.forEach((c, ci) => c.vMerge !== 2 && cells.push([...tbl.tablePath, ri, ci, 0])));
      const here = cells.findIndex((c) => c[c.length - 3] === tbl.r && c[c.length - 2] === tbl.c);
      const to = cells[here + (back ? -1 : 1)];
      if (to && bodyEl) {
        const pos = { path: to, off: 0 };
        select(bodyEl, para, pos);
        sel = { a: pos, b: pos };
      }
      return;
    }
    if (!back) edit("type", (r) => E.insertItem(body, clear(r), { t: "tab", f: pending ?? E.fmtAt(p!, a.off) }));
  }

  function oneditorkeydown(e: KeyboardEvent) {
    if (e.key === "Tab" && !e.ctrlKey && !e.metaKey && !e.altKey) {
      e.preventDefault();
      onTab(e.shiftKey);
      return;
    }
    const mod = isMac ? e.metaKey : e.ctrlKey;
    if (!mod || e.altKey) return;
    const key = e.key.toLowerCase();
    if (key === "b" || key === "i" || key === "u") {
      e.preventDefault();
      if (key === "b") format({ bold: !tools.run.bold });
      else if (key === "i") format({ italic: !tools.run.italic });
      else format({ underline: tools.run.underline ? null : "single" });
    } else if (key === "z") {
      e.preventDefault();
      undo(e.shiftKey);
    } else if (key === "y") {
      e.preventDefault();
      undo(true);
    } else if (key === "enter") {
      e.preventDefault();
      pageBreak();
    }
  }

  function onwindowkeydown(e: KeyboardEvent) {
    if (e.defaultPrevented) return;
    const mod = isMac ? e.metaKey : e.ctrlKey;
    if (!mod || e.altKey) return;
    const key = e.key.toLowerCase();
    if (key === "s") {
      e.preventDefault();
      if (!askClose && !diskAsk) void save(e.shiftKey);
    } else if (key === "p") {
      e.preventDefault();
      void print();
    } else if (key === "w") {
      e.preventDefault();
      void requestClose();
    } else if (key === "f") {
      e.preventDefault();
      openFind(false);
    } else if (key === "h") {
      e.preventDefault();
      openFind(true);
    } else if (key === "=" || key === "+") {
      e.preventDefault();
      setZoom(zoom + 0.1);
    } else if (key === "-") {
      e.preventDefault();
      setZoom(zoom - 0.1);
    } else if (key === "0") {
      e.preventDefault();
      fit = true;
      zoom = 1;
    }
  }

  onMount(() => {
    const onScheme = (e: MediaQueryListEvent) => (theme = e.matches ? "dark" : "light");
    theme = systemDark.matches ? "dark" : "light";
    systemDark.addEventListener("change", onScheme);
    document.addEventListener("selectionchange", onselectionchange);
    // Desmontar antes de o `listen` responder também solta o ouvinte.
    const unlisten = listen(WRITER_ASK_CLOSE, () => void requestClose());
    void load();
    writerApi
      .fonts()
      .then((f) => (fonts = f))
      .catch(() => {});
    return () => {
      systemDark.removeEventListener("change", onScheme);
      document.removeEventListener("selectionchange", onselectionchange);
      void unlisten.then((off) => off());
      for (const u of urls.values()) void u.then((x) => URL.revokeObjectURL(x)).catch(() => {});
    };
  });
</script>

<svelte:window onkeydown={onwindowkeydown} />

<div class="writer">
  <CloudSaveBar />
  <header class="bar">
    <span class="title" title={meta.path ?? meta.title}>{meta.title}</span>
    <span class="grow"></span>
    <button class="btn small" onclick={() => void exportPdf()} disabled={exporting}><FileDown size={15} />{t("Exportar PDF…")}</button>
    <button class="btn small" onclick={() => void print()} disabled={exporting} title={`${isMac ? "⌘" : "Ctrl"}+P`}><Printer size={15} />{t("Imprimir")}</button>
    {#if meta.readOnly}
      <button class="btn small" onclick={() => void startEditing()}><Pencil size={15} />{t("Editar")}</button>
      {#if meta.attachment}
        <button class="btn small" onclick={() => void saveDownload()}><Download size={15} />{t("Salvar nos downloads")}</button>
        <button class="btn small" onclick={() => writerApi.openApp().catch(fail)}><ExternalLink size={15} />{t("Abrir no app")}</button>
      {/if}
    {:else}
      <button class="btn small" onclick={() => void save(false)} disabled={busy} title={`${isMac ? "⌘" : "Ctrl"}+S`}><Save size={15} />{t("Salvar")}</button>
      <button class="btn small" onclick={() => void save(true)} disabled={busy}>{t("Salvar como…")}</button>
    {/if}
  </header>

  {#if !meta.readOnly && doc}
    <Toolbar
      state={tools}
      styles={styleList}
      {fonts}
      {canUndo}
      {canRedo}
      {busy}
      readOnly={meta.readOnly}
      onundo={() => undo()}
      onredo={() => undo(true)}
      onsave={() => void save(false)}
      onrun={format}
      onclear={clearFormatting}
      onstyle={setStyle}
      onalign={setAlign}
      onindent={indent}
      online={setLine}
      onlist={toggleList}
      onpagebreak={pageBreak}
      ontable={() => (tableAsk = { rows: 2, cols: 3 })}
      onimage={() => void insertImage()}
      onfind={() => openFind(false)}
      ontableop={tableOp}
    />
  {/if}
  {#if finding}
    <FindBar
      bind:this={findBar}
      bind:query
      bind:replacement
      bind:matchCase
      bind:wholeWord
      {replacing}
      count={hits.length}
      current={hit}
      readOnly={meta.readOnly}
      onnext={() => showHit(hit + 1)}
      onprev={() => showHit(hit - 1)}
      onreplace={replaceOne}
      onreplaceall={replaceAll}
      onclose={() => {
        finding = false;
        hit = -1;
        bodyEl?.focus();
      }}
    />
  {/if}
  {#if selectedImage && !meta.readOnly}
    {@const pct = Math.round((selectedImage.w / (textWidth * 635)) * 100)}
    <div class="banner info image-bar" role="toolbar" aria-label={t("Imagem")}>
      <span>{t("Largura da imagem")}</span>
      <input type="range" min="5" max="100" value={Math.min(pct, 100)} onchange={(e) => resizeSelected(+e.currentTarget.value)} aria-label={t("Largura da imagem")} />
      <span class="pct">{pct}%</span>
      <button class="btn small" onclick={() => edit("delete", (r) => clear(r))}><Trash2 size={14} />{t("Excluir imagem")}</button>
    </div>
  {/if}

  {#if meta.readOnly}
    <div class="banner info" role="status">{t("Somente leitura. Escolha Editar para alterar o documento.")}</div>
  {/if}
  {#if revisions}
    <div class="banner" role="status">{t("Este documento tem alterações controladas. Os parágrafos com alterações ficam travados: aceite ou rejeite as alterações no Word para editá-los.")}</div>
  {/if}
  {#if meta.trackRevisions && !trackSeen && !meta.readOnly}
    <div class="banner" role="status">
      <span>{t("O controle de alterações está ligado neste documento, mas as edições feitas no Papeo não serão marcadas como alterações.")}</span>
      <button class="icon-btn ghost" onclick={() => (trackSeen = true)} aria-label={t("Fechar aviso")}><X size={14} /></button>
    </div>
  {/if}
  {#if exported}
    <div class="banner" role="status">
      <span>{t("PDF salvo em {caminho}", { caminho: exported })}</span>
      <button class="btn small" onclick={() => writerApi.openExport().then(() => (exported = null), fail)}>{t("Abrir no leitor")}</button>
      <button class="icon-btn ghost" onclick={() => (exported = null)} aria-label={t("Fechar aviso")}><X size={14} /></button>
    </div>
  {/if}
  {#if notice}
    <div class="banner" role="alert">
      <span>{notice}</span>
      <button class="icon-btn ghost" onclick={() => (notice = "")} aria-label={t("Fechar aviso")}><X size={14} /></button>
    </div>
  {/if}

  <main class="scroll" bind:this={scrollEl} onclick={onclick} role="presentation">
    {#if failure}
      <p class="failure" role="alert">{failure}</p>
    {:else}
      <div class="desk" style:zoom>
        <article
          class="page"
          lang={meta.lang}
          style:width={pt(section.width)}
          style:min-height={pt(section.height)}
          style:padding={`${pt(Math.max(section.margins[0], 0))} ${pt(section.margins[1])} ${pt(Math.max(section.margins[2], 0))} ${pt(section.margins[3])}`}
          style:tab-size={pt(doc?.defaultTab ?? 720)}
        >
          <div class="w-header" bind:this={headerEl} aria-hidden="true"></div>
          <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
          <div
            class="w-body"
            bind:this={bodyEl}
            contenteditable={meta.readOnly ? "false" : "true"}
            spellcheck="true"
            role="textbox"
            aria-multiline="true"
            aria-label={meta.title}
            tabindex="0"
            onbeforeinput={onbeforeinput}
            oncompositionstart={oncompositionstart}
            oncompositionend={oncompositionend}
            onkeydown={oneditorkeydown}
            oncopy={(e) => oncopy(e)}
            oncut={(e) => oncopy(e, true)}
            onpaste={onpaste}
            onmousedown={onmousedown}
            ondrop={(e) => e.preventDefault()}
          ></div>
          {#if doc?.notes.length}
            <ol class="w-notes" bind:this={notesEl} aria-label={t("Notas")}></ol>
          {/if}
          <div class="w-footer" bind:this={footerEl} aria-hidden="true"></div>
        </article>
        {#if comments.length}
          <aside class="comments" aria-label={t("Comentários")}>
            {#each comments as c (c.id)}
              <div class="comment">
                <strong>{c.author || t("Sem autor")}</strong>
                {#if c.date}<time>{new Date(c.date).toLocaleDateString(meta.lang)}</time>{/if}
                <p>{c.blocks.map((b) => (b.t === "p" ? b.items.map((i) => (i.t === "text" ? i.text : "")).join("") : "")).join("\n")}</p>
              </div>
            {/each}
          </aside>
        {/if}
      </div>
    {/if}
  </main>

  <footer class="status">
    <span role="status">
      {selWords ? t("{n} de {total} palavras", { n: selWords.toLocaleString(meta.lang), total: words.toLocaleString(meta.lang) }) : t("{n} palavras", { n: words.toLocaleString(meta.lang) })}
    </span>
    {#if !meta.readOnly}
      <span class="state" class:dirty={meta.modified}>{meta.modified ? t("Alterações não salvas") : t("Salvo")}</span>
    {/if}
    <span class="grow"></span>
    <button class="icon-btn ghost" onclick={() => setZoom(zoom - 0.1)} aria-label={t("Diminuir zoom")} disabled={zoom <= 0.5}><Minus size={14} /></button>
    <input class="zoom" type="range" min="50" max="200" step="10" value={Math.round(zoom * 100)} oninput={(e) => setZoom(+e.currentTarget.value / 100)} aria-label={t("Zoom")} />
    <button class="icon-btn ghost" onclick={() => setZoom(zoom + 0.1)} aria-label={t("Aumentar zoom")} disabled={zoom >= 2}><Plus size={14} /></button>
    <span class="pct">{Math.round(zoom * 100)}%</span>
  </footer>
</div>

{#if tableAsk}
  {@const ask = tableAsk}
  <Modal onclose={() => (tableAsk = null)} label={t("Inserir tabela")} width={340}>
    <h2 class="dlg-title">{t("Inserir tabela")}</h2>
    <form
      class="table-ask"
      onsubmit={(e) => {
        e.preventDefault();
        insertTable(ask.rows, ask.cols);
      }}
    >
      <label>{t("Linhas")} <input type="number" min="1" max="100" bind:value={ask.rows} /></label>
      <label>{t("Colunas")} <input type="number" min="1" max="63" bind:value={ask.cols} /></label>
      <div class="dlg-actions">
        <span class="grow"></span>
        <button type="button" class="btn" onclick={() => (tableAsk = null)}>{t("Cancelar")}</button>
        <button type="submit" class="btn btn-primary">{t("Inserir")}</button>
      </div>
    </form>
  </Modal>
{/if}

{#if askClose}
  <Modal onclose={cancelAsk} label={t("Salvar alterações em {titulo}?", { titulo: meta.title })} width={440}>
    <h2 class="dlg-title">{t("Salvar alterações em {titulo}?", { titulo: meta.title })}</h2>
    <p class="dlg-text">{t("Se você não salvar, as alterações serão perdidas.")}</p>
    <div class="dlg-actions">
      <button class="btn btn-danger" onclick={() => void discardAndClose()}>{t("Não salvar")}</button>
      <span class="grow"></span>
      <button class="btn" onclick={cancelAsk}>{t("Cancelar")}</button>
      <!-- svelte-ignore a11y_autofocus -->
      <button class="btn btn-primary" onclick={() => void saveAndClose()} autofocus>{t("Salvar")}</button>
    </div>
  </Modal>
{/if}

{#if diskAsk}
  {@const done = diskAsk}
  <Modal onclose={() => done(null)} label={t("O arquivo mudou no disco")} width={460}>
    <h2 class="dlg-title">{t("O arquivo mudou no disco")}</h2>
    <p class="dlg-text">{t("Outro programa alterou {titulo} depois que ele foi aberto aqui. Salvar por cima apaga essas mudanças.", { titulo: meta.title })}</p>
    <div class="dlg-actions">
      <button class="btn btn-danger" onclick={() => done("overwrite")}>{t("Sobrescrever")}</button>
      <span class="grow"></span>
      <button class="btn" onclick={() => done(null)}>{t("Cancelar")}</button>
      <!-- svelte-ignore a11y_autofocus -->
      <button class="btn btn-primary" onclick={() => done("saveAs")} autofocus>{t("Salvar como…")}</button>
    </div>
  </Modal>
{/if}

<style>
  .writer {
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--bg);
    color: var(--text);
  }

  .bar,
  .status {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 12px;
    background: var(--bg-sidebar);
    flex: none;
  }

  .bar {
    border-bottom: 1px solid var(--border);
  }

  .status {
    border-top: 1px solid var(--border);
    font-size: 12.5px;
    color: var(--text-muted);
    padding-block: 3px;
  }

  .title {
    font-weight: 600;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .bar .btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .grow {
    flex: 1;
  }

  .banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--warn-border);
    background: var(--warn-bg);
    color: var(--warn-text);
    font-size: 13px;
  }

  .banner.info {
    border-bottom-color: var(--border);
    background: var(--bg-subtle);
    color: var(--text);
  }

  .banner .icon-btn {
    width: 24px;
    height: 24px;
    flex: none;
  }

  .scroll {
    flex: 1;
    overflow: auto;
    background: var(--bg-subtle);
  }

  .failure {
    margin: 40px auto;
    max-width: 520px;
    text-align: center;
    color: var(--text-muted);
  }

  .desk {
    display: flex;
    justify-content: center;
    align-items: flex-start;
    gap: 16px;
    padding: 24px 16px 48px;
    width: max-content;
    min-width: 100%;
    box-sizing: border-box;
  }

  /* A folha é sempre papel branco, também no tema escuro (como no Word). */
  .page {
    flex: none;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    background: #fff;
    color: #000;
    color-scheme: light;
    box-shadow: 0 1px 3px rgb(0 0 0 / 0.18);
    font-family: "Calibri", "Carlito", "Segoe UI", sans-serif;
    font-size: 11pt;
    line-height: 1.15;
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
    overflow-wrap: break-word;
  }

  .w-body {
    flex: 1;
    outline: none;
    caret-color: #000;
  }

  .image-bar {
    gap: 10px;
    justify-content: flex-start;
  }

  .image-bar input {
    width: 160px;
  }

  .image-bar .btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    margin-left: auto;
  }

  .table-ask {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .table-ask label {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .table-ask input {
    width: 90px;
  }

  .w-header,
  .w-footer {
    opacity: 0.45;
  }

  .w-header:not(:empty) {
    margin-bottom: 18pt;
  }

  .w-footer:not(:empty) {
    margin-top: 18pt;
  }

  .w-notes {
    margin: 18pt 0 0;
    padding: 6pt 0 0 18pt;
    border-top: 0.5pt solid #999;
    font-size: 9pt;
  }

  .page :global(.w-p) {
    margin: 0;
    white-space: pre-wrap;
    min-height: 1lh;
  }

  .page :global(.w-list) {
    display: inline-block;
    text-indent: 0;
    padding-right: 0.4em;
    box-sizing: border-box;
    white-space: pre;
  }

  .page :global(.w-link) {
    color: inherit;
    cursor: pointer;
  }

  .page :global(.w-img) {
    max-width: 100%;
    object-fit: contain;
    vertical-align: bottom;
  }

  .page :global(.w-img::selection) {
    background: rgb(59 130 246 / 0.35);
  }

  .page :global(.w-img.broken) {
    outline: 1px dashed #999;
  }

  .page :global(.w-kept) {
    background: rgb(0 0 0 / 0.06);
    border-radius: 2px;
  }

  .page :global(.w-kept.empty) {
    color: #666;
    font-style: italic;
  }

  .page :global(.w-kept-block) {
    position: relative;
    margin: 4pt 0;
    padding: 6pt 8pt;
    border: 1px dashed #aaa;
    border-radius: 4px;
  }

  .page :global(.w-kept-tag) {
    display: block;
    font: 600 8pt var(--font);
    color: #666;
    margin-bottom: 2pt;
  }

  .page :global(.w-locked) {
    background-image: linear-gradient(90deg, rgb(217 119 6 / 0.5) 2px, transparent 2px);
    background-repeat: no-repeat;
  }

  .page :global(.w-page-break),
  .page :global(.w-section),
  .page :global(.w-col-break) {
    display: block;
    margin: 6pt 0;
    border-top: 1px dashed #999;
    font: 8pt var(--font);
    color: #888;
    text-align: center;
    text-indent: 0;
    line-height: 1.6;
  }

  .page :global(.w-comment-ref) {
    display: inline-block;
    width: 0;
    height: 1em;
    border-left: 2px solid #e0a800;
    vertical-align: text-bottom;
  }

  .page :global(.w-note sup) {
    font-size: 0.65em;
  }

  .page :global(.w-table) {
    border-collapse: collapse;
    table-layout: fixed;
    margin: 0;
  }

  .page :global(.w-cell) {
    padding: 0 5.4pt;
    overflow-wrap: anywhere;
  }

  .page :global(ins),
  .page :global(del) {
    text-decoration-thickness: 1px;
  }

  .comments {
    flex: none;
    width: 220px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    font-size: 12.5px;
  }

  .comment {
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-left: 3px solid #e0a800;
    border-radius: var(--radius-sm);
    background: var(--bg);
  }

  .comment time {
    margin-left: 6px;
    color: var(--text-muted);
  }

  .comment p {
    margin: 4px 0 0;
    white-space: pre-wrap;
  }

  .state.dirty {
    color: var(--warn-text);
  }

  .state.dirty::before {
    content: "● ";
  }

  .zoom {
    width: 110px;
  }

  .pct {
    width: 40px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  .status .icon-btn {
    width: 24px;
    height: 24px;
  }

  .dlg-title {
    margin: 0 0 8px;
    font-size: 18px;
    font-weight: 600;
  }

  .dlg-text {
    margin: 0 0 20px;
    color: var(--text-muted);
  }

  .dlg-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }
</style>
