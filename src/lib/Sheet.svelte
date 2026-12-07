<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import CloudSaveBar from "./files/CloudSaveBar.svelte";
  import {
    ArrowDownFromLine,
    ArrowLeft,
    ArrowLeftFromLine,
    ArrowRight,
    ArrowRightFromLine,
    ArrowUpFromLine,
    Eraser,
    Pencil,
    Plus,
    Ruler,
    Snowflake,
    TableCellsMerge,
    TableCellsSplit,
    Trash,
    X,
  } from "@lucide/svelte";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import ContextMenu from "./ContextMenu.svelte";
  import Modal from "./Modal.svelte";
  import { SHEET_ASK_CLOSE, SHEET_ERROR, isMac, sheetApi, type MenuItem, type SheetFormatChange, type SheetMeta, type SheetRange } from "./api";
  import { t, tk } from "./i18n.svelte";
  import FormulaBar from "./sheet/FormulaBar.svelte";
  import Grid from "./sheet/Grid.svelte";
  import PromptDialog from "./sheet/PromptDialog.svelte";
  import Tabs from "./sheet/Tabs.svelte";
  import Toolbar from "./sheet/Toolbar.svelte";
  import {
    MAX_COL,
    MAX_ROW,
    SheetData,
    asRange,
    cellLabel,
    colLabel,
    parseRef,
    pxCols,
    pxRows,
    rangeLabel,
    type Rect,
  } from "./sheet/data";
  import { sheetError, spillWhy } from "./sheet/errors";
  import { selRect, type Edit, type Sel } from "./sheet/sel";

  // Janela de uma planilha (spec 35, etapa 5). O documento mora no backend;
  // aqui ficam só o trecho visível (`SheetData`), a seleção e a edição.

  const data = new SheetData();
  let meta = $state<SheetMeta>({ title: "", path: null, modified: false, sheets: [""], canUndo: false, canRedo: false, lang: "pt" });
  let active = $state(0);
  let version = $state(0);
  /** Muda a cada alteração do documento (o texto do editor precisa reler). */
  let rev = $state(0);
  let sel = $state<Sel>({ ar: 0, ac: 0, fr: 0, fc: 0 });
  let edit = $state<Edit | null>(null);
  let inputText = $state("");
  let notice = $state("");
  let busy = $state(false);
  let theme = $state("light");
  let renaming = $state<number | null>(null);
  let menu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);
  let confirm = $state<{
    title: string;
    message: string;
    label: string;
    warnings: string[];
    run: () => void;
    cancel?: () => void;
  } | null>(null);
  let prompt = $state<{ title: string; label: string; unit: string; value: string; run: (n: number | null) => void } | null>(null);
  let askClose = $state(false);
  let grid = $state<Grid>();

  const style = $derived.by(() => {
    version;
    return data.styleOf(sel.ar, sel.ac);
  });
  const reference = $derived(rangeLabel(selRect(sel)));
  const barText = $derived(edit ? edit.text : inputText);
  /** Célula derramada ativa: a barra mostra a fórmula da origem, só para
   *  ler (spec 45, R11, R13). */
  const spillFrom = $derived.by(() => {
    version;
    return data.spillOrigin(sel.ar, sel.ac);
  });
  /** Motivo do `#DESPEJAR!` da célula ativa (spec 45, R6). */
  const spillNote = $derived.by(() => {
    version;
    const s = data.cell(sel.ar, sel.ac)?.spill;
    return s ? spillWhy(s) : "";
  });

  // ---- tema e título ----

  const systemDark = window.matchMedia("(prefers-color-scheme: dark)");
  $effect(() => {
    document.documentElement.dataset.theme = theme;
  });
  $effect(() => {
    document.title = meta.title + (meta.modified ? " •" : "");
  });

  // ---- dados visíveis ----

  let viewport: Rect = { r1: 0, r2: 40, c1: 0, c2: 15 };
  let dataGen = 0;
  let loading = false;
  let pending = false;

  function wanted(): { need: Rect; fetch: Rect }[] {
    const v = viewport;
    const [fr, fc] = data.freeze ?? [0, 0];
    const rows = { r1: Math.max(0, v.r1 - 20), r2: Math.min(MAX_ROW, v.r2 + 50) };
    const cols = { c1: Math.max(0, v.c1 - 4), c2: Math.min(MAX_COL, v.c2 + 10) };
    const out = [{ need: v, fetch: { ...rows, ...cols } }];
    if (fr > 0) out.push({ need: { r1: 0, r2: fr - 1, c1: v.c1, c2: v.c2 }, fetch: { r1: 0, r2: fr - 1, ...cols } });
    if (fc > 0) out.push({ need: { r1: v.r1, r2: v.r2, c1: 0, c2: fc - 1 }, fetch: { ...rows, c1: 0, c2: fc - 1 } });
    if (fr > 0 && fc > 0) out.push({ need: { r1: 0, r2: fr - 1, c1: 0, c2: fc - 1 }, fetch: { r1: 0, r2: fr - 1, c1: 0, c2: fc - 1 } });
    return out;
  }

  async function ensureLoaded() {
    if (loading) {
      pending = true;
      return;
    }
    loading = true;
    try {
      for (let guard = 0; guard < 6; guard++) {
        pending = false;
        const gen = dataGen;
        const sheet = active;
        const todo = wanted().filter((w) => !data.has(w.need));
        if (!todo.length) break;
        await Promise.all(
          todo.map(async (w) => {
            const range = asRange(w.fetch);
            const view = await sheetApi.view(sheet, range);
            if (gen === dataGen && sheet === active) data.ingest(view, range);
          }),
        );
        data.prune(wanted().map((w) => w.need));
        version++;
      }
    } catch (e) {
      notice = sheetError(e);
    } finally {
      loading = false;
    }
    if (pending) void ensureLoaded();
  }

  function onviewport(v: Rect) {
    viewport = v;
    void ensureLoaded();
  }

  /** Relê o documento depois de uma mudança. */
  async function refresh(layout = false) {
    data.invalidate(layout);
    dataGen++;
    rev++;
    try {
      meta = await sheetApi.meta();
      if (active >= meta.sheets.length) active = Math.max(0, meta.sheets.length - 1);
    } catch (e) {
      notice = sheetError(e);
    }
    await ensureLoaded();
  }

  // Texto da célula ativa na barra de fórmulas.
  let inputSeq = 0;
  $effect(() => {
    const r = sel.ar;
    const c = sel.ac;
    const sheet = active;
    rev;
    if (edit) return;
    const n = ++inputSeq;
    sheetApi
      .input(sheet, r, c)
      .then((text) => {
        if (n === inputSeq) inputText = text;
      })
      .catch(() => {});
  });

  // ---- operações ----

  const fail = (e: unknown) => {
    notice = sheetError(e);
  };

  /** Intervalo de uma operação: linha/coluna inteira vira só o que tem dados. */
  function opRange(kind: "format" | "data"): SheetRange {
    const r = data.grow(selRect(sel));
    const extraR = kind === "format" ? Math.max(data.lastRow, viewport.r2) : data.lastRow;
    const extraC = kind === "format" ? Math.max(data.lastCol, viewport.c2) : data.lastCol;
    if (r.c1 === 0 && r.c2 === MAX_COL) r.c2 = extraC;
    if (r.r1 === 0 && r.r2 === MAX_ROW) r.r2 = extraR;
    r.r2 = Math.max(r.r1, r.r2);
    r.c2 = Math.max(r.c1, r.c2);
    return asRange(r);
  }

  async function finishEdit(): Promise<boolean> {
    return commit(null);
  }

  let committing = false;
  async function commit(move: "down" | "up" | "right" | "left" | null): Promise<boolean> {
    const e = edit;
    if (!e) return true;
    if (committing) return false;
    committing = true;
    try {
      if (e.orig === null || e.text !== e.orig) await sheetApi.set(active, e.r, e.c, e.text);
      edit = null;
      notice = "";
      await refresh();
      if (move) {
        const dr = move === "down" ? 1 : move === "up" ? -1 : 0;
        const dc = move === "right" ? 1 : move === "left" ? -1 : 0;
        const r = Math.max(0, Math.min(MAX_ROW, e.r + dr));
        const c = Math.max(0, Math.min(MAX_COL, e.c + dc));
        sel = { ar: r, ac: c, fr: r, fc: c };
        void grid?.reveal(r, c);
      }
      grid?.focus();
      return true;
    } catch (err) {
      if (edit) edit.error = sheetError(err);
      fail(err);
      return false;
    } finally {
      committing = false;
    }
  }

  function cancelEdit() {
    edit = null;
    notice = "";
    grid?.focus();
  }

  async function startEdit(opts: { text?: string; mode: "enter" | "edit"; source?: "cell" | "bar" }) {
    if (edit) return;
    const r = sel.ar;
    const c = sel.ac;
    const origin = data.spillOrigin(r, c);
    if (origin) {
      notice = t("Esta célula faz parte de uma matriz dinâmica. Para mudar, edite a fórmula em {celula}.", {
        celula: cellLabel(origin[0], origin[1]),
      });
      return;
    }
    const source = opts.source ?? "cell";
    let text: string;
    let orig: string | null = null;
    if (opts.mode === "enter" && opts.text !== undefined) text = opts.text;
    else if (opts.text !== undefined) {
      text = opts.text;
      orig = text;
    } else {
      text = await sheetApi.input(active, r, c).catch(() => "");
      orig = text;
    }
    if (edit) return;
    edit = { r, c, text, orig, source, mode: opts.mode, error: "" };
  }

  async function format(change: SheetFormatChange) {
    if (!(await finishEdit())) return;
    try {
      await sheetApi.format(active, opRange("format"), change);
      notice = "";
      await refresh();
    } catch (e) {
      fail(e);
    }
    grid?.focus();
  }

  async function clearCells() {
    if (!(await finishEdit())) return;
    const r = selRect(sel);
    const origin = r.r1 === r.r2 && r.c1 === r.c2 ? data.spillOrigin(r.r1, r.c1) : null;
    if (origin) {
      notice = t("Esta célula faz parte de uma matriz dinâmica. Para mudar, edite a fórmula em {celula}.", {
        celula: cellLabel(origin[0], origin[1]),
      });
      return;
    }
    try {
      await sheetApi.clear(active, opRange("data"));
      await refresh();
    } catch (e) {
      fail(e);
    }
  }

  async function undo(redo = false) {
    if (!(await finishEdit())) return;
    try {
      await (redo ? sheetApi.redo() : sheetApi.undo());
      await refresh(true);
    } catch (e) {
      fail(e);
    }
    grid?.focus();
  }

  /** Num `.csv`, avisa antes que só os valores da aba ativa vão para o
   *  arquivo (R26). `false`: a pessoa desistiu. */
  function askCsv(): Promise<boolean> {
    return new Promise((resolve) => {
      confirm = {
        title: t("Salvar como CSV?"),
        message: t(
          "O arquivo .csv guarda só os valores da aba “{aba}”. Fórmulas, formatos e as outras abas não vão para o arquivo; nesta janela, tudo continua até você fechá-la.",
          { aba: meta.sheets[active] ?? "" },
        ),
        label: t("Salvar como CSV"),
        warnings: [],
        run: () => resolve(true),
        cancel: () => resolve(false),
      };
    });
  }

  /** O arquivo mudou fora do Papeo depois de aberto: sobrescrever?
   *  `false`: a pessoa desistiu. */
  function askDisk(): Promise<boolean> {
    return new Promise((resolve) => {
      confirm = {
        title: t("Sobrescrever o arquivo?"),
        message: t(
          "O arquivo foi alterado fora do Papeo depois de aberto. Salvar agora substitui essa versão pela desta janela; para manter as duas, use Salvar como.",
        ),
        label: t("Sobrescrever"),
        warnings: [],
        run: () => resolve(true),
        cancel: () => resolve(false),
      };
    });
  }

  /** Salvar (ou Salvar como) com os avisos do CSV e do arquivo mudado no
   *  disco. `null`: cancelado. */
  async function store(as: boolean): Promise<string | null> {
    const sheet = active;
    let csvOk = false;
    let force = false;
    for (;;) {
      try {
        return await (as && !csvOk ? sheetApi.saveAs(sheet) : sheetApi.save(sheet, csvOk, force));
      } catch (e) {
        if (e === "csvConfirm" && !csvOk) {
          if (!(await askCsv())) return null;
          csvOk = true;
        } else if (e === "changedOnDisk" && !force) {
          if (!(await askDisk())) return null;
          force = true;
        } else {
          throw e;
        }
      }
    }
  }

  async function save(as: boolean) {
    if (busy || !(await finishEdit())) return;
    busy = true;
    try {
      const path = await store(as);
      if (path !== null) notice = "";
      await refresh();
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }

  // ---- estrutura (R5, R11) ----

  /** Pergunta antes se o backend avisa de algo; senão executa direto. */
  async function guarded(title: string, label: string, run: () => Promise<void>) {
    if (!(await finishEdit())) return;
    let warnings: string[] = [];
    try {
      warnings = await sheetApi.warnings(active);
    } catch (e) {
      return fail(e);
    }
    const go = async () => {
      try {
        await run();
        notice = "";
      } catch (e) {
        fail(e);
      }
    };
    if (warnings.length) {
      confirm = {
        title,
        message: t("Isto pode deixar partes do arquivo desalinhadas, porque o Papeo não sabe ajustá-las:"),
        label,
        warnings,
        run: () => void go(),
      };
    } else await go();
  }

  const counts = () => {
    const r = selRect(sel);
    return { r, rows: r.r2 - r.r1 + 1, cols: r.c2 - r.c1 + 1 };
  };

  function structure(op: "insertRows" | "deleteRows" | "insertCols" | "deleteCols", after: boolean) {
    const { r, rows, cols } = counts();
    const isRow = op.endsWith("Rows");
    const n = isRow ? rows : cols;
    const at = op.startsWith("delete") ? (isRow ? r.r1 : r.c1) : (isRow ? (after ? r.r2 + 1 : r.r1) : after ? r.c2 + 1 : r.c1);
    const title = op.startsWith("delete") ? t("Excluir mesmo assim?") : t("Inserir mesmo assim?");
    void guarded(title, t("Continuar"), async () => {
      await sheetApi.structure(active, op, at, n);
      if (op === "deleteRows") sel = { ar: r.r1, ac: sel.ac, fr: r.r1, fc: sel.ac };
      else if (op === "deleteCols") sel = { ar: sel.ar, ac: r.c1, fr: sel.ar, fc: r.c1 };
      else if (op === "insertRows" && after) sel = { ar: at, ac: sel.ac, fr: at, fc: sel.ac };
      else if (op === "insertCols" && after) sel = { ar: sel.ar, ac: at, fr: sel.ar, fc: at };
      await refresh(true);
    });
  }

  async function plain(action: () => Promise<unknown>, layout = false) {
    if (!(await finishEdit())) return;
    try {
      await action();
      notice = "";
      await refresh(layout);
    } catch (e) {
      fail(e);
    }
  }

  function merge() {
    const r = data.grow(selRect(sel));
    let filled = 0;
    for (const cell of data.cells.values()) {
      if (cell.text !== "" && cell.r >= r.r1 && cell.r <= r.r2 && cell.c >= r.c1 && cell.c <= r.c2) filled++;
    }
    const run = () => plain(() => sheetApi.merge(active, asRange(r)), true);
    if (filled > 1) {
      confirm = {
        title: t("Mesclar células?"),
        message: t("Só o valor da célula superior esquerda será mantido."),
        label: t("Mesclar"),
        warnings: [],
        run: () => void run(),
      };
    } else void run();
  }

  const unmerge = () => plain(() => sheetApi.unmerge(active, asRange(data.grow(selRect(sel)))), true);

  function freeze(rows: number, cols: number) {
    void plain(() => sheetApi.freeze(active, rows, cols), true);
  }

  function askSize(kind: "col" | "row") {
    const { r } = counts();
    if (kind === "col") {
      prompt = {
        title: t("Largura da coluna"),
        label: t("Largura"),
        unit: t("caracteres"),
        value: String(pxCols(data.cols.sizeOf(r.c1))),
        run: (n) => void plain(() => sheetApi.colWidth(active, r.c1, Math.min(r.c2, r.c1 + 2000), n), true),
      };
    } else {
      prompt = {
        title: t("Altura da linha"),
        label: t("Altura"),
        unit: t("pontos"),
        value: String(pxRows(data.rows.sizeOf(r.r1))),
        run: (n) =>
          void plain(async () => {
            for (let row = r.r1; row <= Math.min(r.r2, r.r1 + 500); row++) await sheetApi.rowHeight(active, row, n);
          }, true),
      };
    }
  }

  function onresizeaxis(kind: "col" | "row", index: number, px: number | null) {
    const { r } = counts();
    if (kind === "col") {
      const whole = r.r1 === 0 && r.r2 === MAX_ROW && index >= r.c1 && index <= r.c2;
      const [a, b] = whole ? [r.c1, Math.min(r.c2, r.c1 + 2000)] : [index, index];
      void plain(() => sheetApi.colWidth(active, a, b, px == null ? null : pxCols(px)), true);
    } else {
      const whole = r.c1 === 0 && r.c2 === MAX_COL && index >= r.r1 && index <= r.r2;
      const [a, b] = whole ? [r.r1, Math.min(r.r2, r.r1 + 500)] : [index, index];
      void plain(async () => {
        for (let row = a; row <= b; row++) await sheetApi.rowHeight(active, row, px == null ? null : pxRows(px));
      }, true);
    }
  }

  // ---- abas ----

  function freeName(): string {
    const used = new Set(meta.sheets.map((s) => s.toLowerCase()));
    for (let n = meta.sheets.length + 1; ; n++) {
      const name = t("Planilha {n}", { n });
      if (!used.has(name.toLowerCase())) return name;
    }
  }

  async function selectTab(i: number) {
    if (i === active || !(await finishEdit())) return;
    active = i;
    data.invalidate(true);
    dataGen++;
    sel = { ar: 0, ac: 0, fr: 0, fc: 0 };
    version++;
    void ensureLoaded();
    grid?.focus();
  }

  async function addTab() {
    if (!(await finishEdit())) return;
    try {
      const index = await sheetApi.addTab(freeName());
      active = index;
      sel = { ar: 0, ac: 0, fr: 0, fc: 0 };
      await refresh(true);
    } catch (e) {
      fail(e);
    }
  }

  async function renameTab(i: number, name: string): Promise<string | null> {
    if (name === meta.sheets[i] || name === "") {
      renaming = null;
      return null;
    }
    let warnings: string[] = [];
    try {
      warnings = await sheetApi.warnings(i);
    } catch (e) {
      return sheetError(e);
    }
    const run = async (): Promise<string | null> => {
      try {
        await sheetApi.renameTab(i, name);
        renaming = null;
        notice = "";
        await refresh();
        return null;
      } catch (e) {
        return sheetError(e);
      }
    };
    if (warnings.length) {
      renaming = null;
      confirm = {
        title: t("Renomear mesmo assim?"),
        message: t("Isto pode deixar partes do arquivo desalinhadas, porque o Papeo não sabe ajustá-las:"),
        label: t("Continuar"),
        warnings,
        run: () => void run().then((msg) => msg && (notice = msg)),
      };
      return null;
    }
    return run();
  }

  async function deleteTab(i: number) {
    let warnings: string[] = [];
    try {
      warnings = await sheetApi.warnings(i);
    } catch (e) {
      return fail(e);
    }
    confirm = {
      title: t("Excluir a aba “{nome}”?", { nome: meta.sheets[i] }),
      message: warnings.length
        ? t("A aba e o que há nela serão excluídos. O Papeo avisa do que pode ficar desalinhado:")
        : t("A aba e o que há nela serão excluídos."),
      label: t("Excluir"),
      warnings,
      run: () =>
        void (async () => {
          try {
            await sheetApi.deleteTab(i);
            if (active > i) active--;
            sel = { ar: 0, ac: 0, fr: 0, fc: 0 };
            notice = "";
            await refresh(true);
          } catch (e) {
            fail(e);
          }
        })(),
    };
  }

  async function moveTab(i: number, to: number) {
    if (to < 0 || to >= meta.sheets.length) return;
    try {
      await sheetApi.moveTab(i, to);
      if (active === i) active = to;
      else if (i < to && active > i && active <= to) active--;
      else if (i > to && active >= to && active < i) active++;
      await refresh(true);
    } catch (e) {
      fail(e);
    }
  }

  function tabMenu(i: number, x: number, y: number) {
    menu = {
      x,
      y,
      items: [
        { label: tk("Renomear"), icon: Pencil, run: () => (renaming = i) },
        ...(i > 0 ? [{ label: tk("Mover para a esquerda"), icon: ArrowLeft, run: () => void moveTab(i, i - 1) }] : []),
        ...(i < meta.sheets.length - 1 ? [{ label: tk("Mover para a direita"), icon: ArrowRight, run: () => void moveTab(i, i + 1) }] : []),
        ...(meta.sheets.length > 1 ? [{ label: tk("Excluir"), icon: Trash, danger: true, run: () => void deleteTab(i) }] : []),
      ],
    };
  }

  // ---- menus da grade ----

  function gridMenu(e: { kind: "cell" | "col" | "row"; x: number; y: number }) {
    const { r, rows, cols } = counts();
    const rowN = rows === 1 ? "" : String(rows);
    const colN = cols === 1 ? "" : String(cols);
    const items: MenuItem[] = [];
    const rowItems: MenuItem[] = [
      { label: t("Inserir linha acima"), icon: ArrowUpFromLine, run: () => structure("insertRows", false) },
      { label: t("Inserir linha abaixo"), icon: ArrowDownFromLine, run: () => structure("insertRows", true) },
      {
        label: rows === 1 ? t("Excluir linha") : t("Excluir {n} linhas", { n: rowN }),
        icon: Trash,
        danger: true,
        run: () => structure("deleteRows", false),
      },
    ];
    const colItems: MenuItem[] = [
      { label: t("Inserir coluna à esquerda"), icon: ArrowLeftFromLine, run: () => structure("insertCols", false) },
      { label: t("Inserir coluna à direita"), icon: ArrowRightFromLine, run: () => structure("insertCols", true) },
      {
        label: cols === 1 ? t("Excluir coluna") : t("Excluir {n} colunas", { n: colN }),
        icon: Trash,
        danger: true,
        run: () => structure("deleteCols", false),
      },
    ];
    const [fr, fc] = data.freeze ?? [0, 0];
    const unfreeze: MenuItem[] = fr || fc ? [{ label: t("Descongelar painéis"), icon: Snowflake, run: () => freeze(0, 0) }] : [];
    if (e.kind === "row") {
      items.push(...rowItems);
      items.push({ label: t("Altura da linha…"), icon: Ruler, run: () => askSize("row") });
      items.push({ label: t("Congelar até a linha {n}", { n: r.r2 + 1 }), icon: Snowflake, run: () => freeze(r.r2 + 1, fc) });
      items.push(...unfreeze);
    } else if (e.kind === "col") {
      items.push(...colItems);
      items.push({ label: t("Largura da coluna…"), icon: Ruler, run: () => askSize("col") });
      items.push({ label: t("Congelar até a coluna {col}", { col: colLabel(r.c2) }), icon: Snowflake, run: () => freeze(fr, r.c2 + 1) });
      items.push(...unfreeze);
    } else {
      const grown = data.grow(r);
      const multi = grown.r1 !== grown.r2 || grown.c1 !== grown.c2;
      items.push({ label: t("Limpar conteúdo"), icon: Eraser, run: () => void clearCells() });
      items.push(...rowItems, ...colItems);
      if (data.mergeAt(sel.ar, sel.ac)) items.push({ label: t("Desfazer mescla"), icon: TableCellsSplit, run: () => void unmerge() });
      else if (multi) items.push({ label: t("Mesclar células"), icon: TableCellsMerge, run: merge });
      items.push({ label: t("Largura da coluna…"), icon: Ruler, run: () => askSize("col") });
      items.push({ label: t("Altura da linha…"), icon: Ruler, run: () => askSize("row") });
      items.push({ label: t("Congelar até a linha {n}", { n: r.r2 + 1 }), icon: Snowflake, run: () => freeze(r.r2 + 1, fc) });
      items.push({ label: t("Congelar até a coluna {col}", { col: colLabel(r.c2) }), icon: Snowflake, run: () => freeze(fr, r.c2 + 1) });
      items.push(...unfreeze);
    }
    menu = { x: e.x, y: e.y, items };
  }

  function go(text: string) {
    const ref = parseRef(text);
    if (!ref) {
      notice = t("Referência inválida: {ref}", { ref: text });
      return;
    }
    sel = { ar: ref.r1, ac: ref.c1, fr: ref.r2, fc: ref.c2 };
    void grid?.reveal(ref.r1, ref.c1);
    grid?.focus();
  }

  // ---- área de transferência (R7) ----
  // O evento `copy` pede texto na hora, mas o backend responde depois: a
  // primeira passada busca os dados e dispara `execCommand("copy")`, que
  // chega aqui de novo já com o conteúdo pronto.

  let ready: { tsv: string; data: string } | null = null;
  let lastCopy: { tsv: string; data: string } | null = null;

  const editable = (target: EventTarget | null) =>
    target instanceof HTMLElement && (target.tagName === "TEXTAREA" || target.tagName === "INPUT");

  function oncopy(e: ClipboardEvent, cut = false) {
    if (editable(e.target)) return;
    e.preventDefault();
    if (ready) {
      const clip = ready;
      ready = null;
      e.clipboardData?.setData("text/plain", clip.tsv);
      e.clipboardData?.setData("application/x-papeo-sheet", clip.data);
      lastCopy = clip;
      return;
    }
    const range = opRange("data");
    sheetApi
      .copy(active, range)
      .then(async (clip) => {
        ready = clip;
        if (!document.execCommand("copy")) {
          ready = null;
          lastCopy = clip;
          await navigator.clipboard?.writeText(clip.tsv).catch(() => {});
        }
        if (cut) await clearCells();
      })
      .catch(fail);
  }

  async function onpaste(e: ClipboardEvent) {
    if (editable(e.target)) return;
    e.preventDefault();
    const tsv = e.clipboardData?.getData("text/plain") ?? "";
    let internal: string | null = e.clipboardData?.getData("application/x-papeo-sheet") || null;
    if (!internal && lastCopy && lastCopy.tsv === tsv) internal = lastCopy.data;
    if (!tsv && !internal) return;
    if (!(await finishEdit())) return;
    const r = selRect(sel);
    try {
      const range = await sheetApi.paste(active, r.r1, r.c1, tsv, internal);
      notice = "";
      sel = { ar: range[0], ac: range[1], fr: range[2], fc: range[3] };
      await refresh();
      void grid?.reveal(range[0], range[1]);
    } catch (err) {
      fail(err);
    }
  }

  // ---- teclado global e fechamento (R15) ----

  /** Fechar (Ctrl+W, botão da janela ou saída do app): conclui a edição
   *  aberta e pergunta só se houver mudanças. Edição inválida ou resposta
   *  "Cancelar" interrompem também a saída do app. */
  async function requestClose() {
    if (!(await finishEdit())) {
      void sheetApi.cancelClose();
      return;
    }
    const fresh = await sheetApi.meta().catch(() => meta);
    if (fresh.modified) askClose = true;
    else await sheetApi.close(false).catch(fail);
  }

  function cancelAsk() {
    askClose = false;
    void sheetApi.cancelClose();
  }

  async function saveAndClose() {
    askClose = false;
    try {
      const path = await store(false);
      if (path !== null) await sheetApi.close(false);
      else {
        void sheetApi.cancelClose();
        await refresh();
      }
    } catch (e) {
      void sheetApi.cancelClose();
      fail(e);
    }
  }

  async function discardAndClose() {
    askClose = false;
    await sheetApi.close(true).catch(fail);
  }

  function onwindowkeydown(e: KeyboardEvent) {
    if (e.defaultPrevented) return;
    const mod = isMac ? e.metaKey : e.ctrlKey;
    if (!mod || e.altKey) return;
    const key = e.key.toLowerCase();
    if (key === "s") {
      e.preventDefault();
      // Com um diálogo aberto (o aviso do CSV, inclusive no fechar), espera a resposta.
      if (!confirm && !prompt && !askClose) void save(e.shiftKey);
    } else if (key === "w") {
      e.preventDefault();
      void requestClose();
    } else if (editable(e.target) || menu || confirm || prompt || askClose) {
      return;
    } else if (key === "z") {
      e.preventDefault();
      void undo(e.shiftKey);
    } else if (key === "y") {
      e.preventDefault();
      void undo(true);
    } else if (key === "b" || key === "i" || key === "u") {
      e.preventDefault();
      void format(key === "b" ? { b: !style.b } : key === "i" ? { i: !style.i } : { u: !style.u });
    }
  }

  onMount(() => {
    // Troca de idioma (R24): o backend relê a grade na forma nova.
    (window as { __papeoSheetRefresh?: () => void }).__papeoSheetRefresh = () => void refresh(true);
    const onScheme = (e: MediaQueryListEvent) => (theme = e.matches ? "dark" : "light");
    theme = systemDark.matches ? "dark" : "light";
    systemDark.addEventListener("change", onScheme);
    const cut = (e: ClipboardEvent) => oncopy(e, true);
    document.addEventListener("copy", oncopy);
    document.addEventListener("cut", cut);
    document.addEventListener("paste", onpaste);
    // Desmontar antes de o `listen` responder também solta o ouvinte.
    const unlisten = listen(SHEET_ASK_CLOSE, () => {
      void requestClose();
    });
    // Arquivo arrastado para a janela que não abriu (R2, R22).
    const unlistenError = listen<string>(SHEET_ERROR, (e) => fail(e.payload));
    sheetApi
      .meta()
      .then((m) => (meta = m))
      .catch(fail);
    return () => {
      systemDark.removeEventListener("change", onScheme);
      document.removeEventListener("copy", oncopy);
      document.removeEventListener("cut", cut);
      document.removeEventListener("paste", onpaste);
      void unlisten.then((off) => off());
      void unlistenError.then((off) => off());
    };
  });
</script>

<svelte:window onkeydown={onwindowkeydown} oncontextmenu={(e) => e.preventDefault()} />

<div class="sheet">
  <CloudSaveBar />
  <Toolbar
    {style}
    lang={meta.lang}
    canUndo={meta.canUndo}
    canRedo={meta.canRedo}
    {busy}
    onundo={() => void undo()}
    onredo={() => void undo(true)}
    onsave={() => void save(false)}
    onsaveas={() => void save(true)}
    onformat={(c) => void format(c)}
  />
  <FormulaBar
    {reference}
    text={barText}
    readonly={!edit && spillFrom ? cellLabel(spillFrom[0], spillFrom[1]) : ""}
    editing={!!edit}
    error={edit?.error ?? ""}
    onfocusbar={() => {
      if (!spillFrom) void startEdit({ mode: "edit", source: "bar", text: inputText });
    }}
    oninput={(text) => {
      if (edit) edit.text = text;
    }}
    oncommit={(m) => void commit(m)}
    oncancel={cancelEdit}
    ongo={go}
  />
  {#if spillNote && !notice}
    <div class="notice info" role="status">
      <span>{spillNote}</span>
    </div>
  {/if}
  {#if notice}
    <div class="notice" role="alert">
      <span>{notice}</span>
      <button class="icon-btn ghost" onclick={() => (notice = "")} aria-label={t("Fechar aviso")}><X size={14} /></button>
    </div>
  {/if}
  <Grid
    bind:this={grid}
    {data}
    {version}
    {theme}
    sheet={active}
    bind:sel
    bind:edit
    {onviewport}
    onstartedit={(o) => void startEdit(o)}
    onfinish={finishEdit}
    oncommit={(m) => void commit(m)}
    oncancel={cancelEdit}
    onclear={() => void clearCells()}
    oncontext={gridMenu}
    {onresizeaxis}
    onselect={() => (notice = "")}
  />
  <div class="foot">
    <Tabs
      sheets={meta.sheets}
      {active}
      {renaming}
      onselect={(i) => void selectTab(i)}
      onadd={() => void addTab()}
      onrenamestart={(i) => (renaming = i)}
      onrename={renameTab}
      onrenamecancel={() => (renaming = null)}
      oncontext={tabMenu}
    />
    <span class="state" class:dirty={meta.modified} role="status">
      {meta.modified ? t("Alterações não salvas") : t("Salvo")}
    </span>
  </div>
</div>

{#if menu}
  <ContextMenu x={menu.x} y={menu.y} items={menu.items} maxX={window.innerWidth} onclose={() => { menu = null; grid?.focus(); }} />
{/if}

{#if confirm}
  {@const c = confirm}
  <ConfirmDialog
    title={c.title}
    message={c.message}
    confirmLabel={c.label}
    danger={false}
    onclose={() => {
      confirm = null;
      c.cancel?.();
    }}
    onconfirm={() => {
      confirm = null;
      c.run();
    }}
  >
    {#if c.warnings.length}
      <ul class="warnings">
        {#each c.warnings as warning, i (i)}<li>{warning}</li>{/each}
      </ul>
    {/if}
  </ConfirmDialog>
{/if}

{#if prompt}
  {@const p = prompt}
  <PromptDialog
    title={p.title}
    label={p.label}
    unit={p.unit}
    value={p.value}
    onclose={() => (prompt = null)}
    onconfirm={(n) => {
      prompt = null;
      p.run(n);
    }}
  />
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

<style>
  .sheet {
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--bg);
    color: var(--text);
  }

  .notice {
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

  .notice.info {
    border-bottom-color: var(--border);
    background: var(--danger-bg);
    color: var(--text);
  }

  .notice .icon-btn {
    width: 24px;
    height: 24px;
    flex: none;
  }

  .foot {
    display: flex;
    align-items: stretch;
    background: var(--bg-sidebar);
    border-top: 1px solid var(--border);
  }

  .foot :global(.tabs) {
    flex: 1;
    min-width: 0;
    border-top: 0;
  }

  .state {
    align-self: center;
    flex: none;
    padding: 0 12px;
    font-size: 12.5px;
    color: var(--text-muted);
    white-space: nowrap;
  }

  .state.dirty {
    color: var(--warn-text);
  }

  .state.dirty::before {
    content: "● ";
  }

  .warnings {
    max-height: 180px;
    margin: 0 0 18px;
    padding: 0 0 0 20px;
    overflow-y: auto;
    font-size: 13.5px;
  }

  .warnings li + li {
    margin-top: 4px;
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

  .grow {
    flex: 1;
  }
</style>
