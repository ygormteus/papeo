<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import CloudSaveBar from "./files/CloudSaveBar.svelte";
  import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
  import { Minus, Plus, RotateCw, MoveHorizontal, Maximize, PanelLeft, Search, Printer, Download, Pencil, KeyRound } from "@lucide/svelte";
  import {
    PDF_ASK_CLOSE,
    PDF_LOCKED,
    PDF_WORKER_FAILED,
    isMac,
    isWindows,
    pdfApi,
    type PdfLink,
    type PdfMeta,
    type PdfOutlineItem,
    type PdfFormField,
    type PdfPageAnnotation,
    type PdfRect,
    type PdfRgb,
    type PdfSaved,
    type PdfProtect,
  } from "./api";
  import { setLang, t, tk } from "./i18n.svelte";
  import Page from "./pdf/Page.svelte";
  import SearchBar from "./pdf/SearchBar.svelte";
  import PrintView from "./pdf/PrintView.svelte";
  import Sidebar from "./pdf/Sidebar.svelte";
  import { createPageData } from "./pdf/data";
  import { PAD, boxPoint, buildLayout, clampZoom, pageAt, pageBox, scaleBand } from "./pdf/layout";
  import { PdfSearch, type PdfHit } from "./pdf/search.svelte";
  import EditBar from "./pdf/EditBar.svelte";
  import FormLayer from "./pdf/FormLayer.svelte";
  import EditLayer from "./pdf/EditLayer.svelte";
  import SignDialog from "./pdf/SignDialog.svelte";
  import { PdfEditor, isMarkup } from "./pdf/editor.svelte";
  import { mergeLineRects, rectBox, translate, unboxPoint } from "./pdf/annot";
  import PasswordAsk from "./PasswordAsk.svelte";
  import { passwordAsk } from "./pdfPassword.svelte";
  import ProtectDialog from "./pdf/ProtectDialog.svelte";
  import { PERM_REASON, can, permOfCode } from "./pdf/protection";

  // Janela de um PDF (spec 36, tarefas 2 e 3): rolagem contínua virtual. Só as
  // páginas a ±1 tela da área visível existem no DOM (e têm imagem, texto
  // selecionável, links e realces da busca), mais o painel lateral e a busca.

  let meta = $state<PdfMeta>({
    title: "",
    path: null,
    pages: [],
    lang: "pt",
    position: null,
    signed: false,
    form: false,
    attachment: false,
    edit: { rev: 0, pages: [], canUndo: false, canRedo: false, modified: false },
    locked: false,
    protection: null,
  });
  let zoom = $state(1);
  let rot = $state(0);
  let scrollTop = $state(0);
  let viewW = $state(800);
  let viewH = $state(600);
  let dpr = $state(window.devicePixelRatio || 1);
  let failure = $state<string | null>(null);
  let pageInput = $state("1");
  let editing = false;
  let theme = $state("light");
  let scroller: HTMLDivElement | undefined = $state();
  let inner: HTMLDivElement | undefined = $state();
  let side = $state(false);
  let outline = $state.raw<PdfOutlineItem[]>([]);
  /** Aviso curto da barra (cópia salva, erro). */
  let notice = $state("");
  let noticeTimer: ReturnType<typeof setTimeout> | undefined;
  /** Impressão (R6): pergunta acima de 300 páginas, depois a preparação. */
  let printAsk = $state(false);
  let printUrls = $state.raw<string[]>([]);
  let printDone = $state(0);
  let printing = $state(false);
  let printGen = $state(0);
  /** A posição já foi restaurada (antes disso não se grava nada, R9). */
  let restored = $state(false);

  // ---- edição (spec 37) ----

  /** Pergunta em andamento na faixa abaixo da barra. */
  type Ask =
    | { kind: "author"; name: string; done: (v: string | null) => void }
    | { kind: "signed"; done: (ok: boolean) => void }
    | { kind: "close" }
    | { kind: "disk" };
  let ask = $state<Ask | null>(null);
  /** Diálogo de assinatura aberto (R17). */
  let signing = $state(false);
  let authorField: HTMLInputElement | undefined = $state();
  const NO_ANNOTS: PdfPageAnnotation[] = [];
  const NO_FIELDS: PdfFormField[] = [];

  const EDIT_ERRORS: Record<string, string> = {
    ownerRequired: tk("Mudar a proteção pede a senha de dono (Desbloquear permissões…)."),
    sourceWrongPassword: tk("Senha incorreta."),
    editUnsupported: tk("O Papeo não consegue alterar este PDF: a estrutura do arquivo está fora do padrão."),
    charset: tk("O texto tem caracteres que o Papeo ainda não grava em PDF."),
    annotOutOfRange: tk("A anotação mudou enquanto você editava. Tente de novo."),
    formField: tk("Campos de formulário ainda não podem ser alterados aqui."),
    fieldNotFound: tk("Esse campo não existe mais no documento."),
    fieldReadOnly: tk("Esse campo é somente leitura."),
    editVerify: tk("A alteração não pôde ser conferida e não foi aplicada."),
    textLocked: tk("Esse texto não pode ser trocado."),
    crashed: tk("O leitor parou durante a alteração. Tente de novo."),
    notPdf: tk("O arquivo escolhido não é um PDF."),
    pdfTooLarge: tk("O PDF escolhido passa de 500 MB ou pede memória demais para abrir."),
    encryptedUnsupported: tk("O PDF escolhido usa uma proteção por senha que o Papeo não abre."),
    corrupt: tk("O PDF escolhido está corrompido ou não pôde ser lido."),
    sourceTooLarge: tk("Os PDFs inseridos nesta janela passam de 256 MB."),
    timeout: tk("A alteração demorou demais. Tente de novo."),
    memory: tk("Faltou memória para aplicar a alteração."),
  };
  const editor = new PdfEditor({
    changed: (e) => {
      // As páginas podem ter mudado (girar, excluir, inserir; R24).
      meta = { ...meta, edit: e, pages: e.pages };
      failure = null;
    },
    failed: (code) => {
      if (code !== "locked") say(editError(code));
    },
    confirmSigned: () => new Promise((done) => (ask = { kind: "signed", done: (ok) => ((ask = null), done(ok)) })),
    askAuthor: () =>
      new Promise((done) => {
        ask = { kind: "author", name: "", done: (v) => ((ask = null), done(v)) };
        void tick().then(() => authorField?.focus());
      }),
    sourcePassword: (check) =>
      passwordAsk.ask({
        title: t("PDF protegido"),
        message: t("O PDF escolhido pede uma senha para abrir."),
        label: t("Senha"),
        confirm: t("Inserir"),
        check: async (password) => {
          const code = await check(password);
          return code ? editError(code) : null;
        },
      }),
  });
  /** Mensagem de um erro de alteração (inclusive as permissões, spec 46 R8). */
  function editError(code: string): string {
    const perm = permOfCode(code);
    if (perm) return t(PERM_REASON[perm]);
    return t(EDIT_ERRORS[code] ?? tk("Não foi possível aplicar a alteração."));
  }

  // ---- senha (spec 46) ----

  /** O que o `/P` deixa (sem proteção ou como dono, tudo). */
  const canPrint = $derived(can(meta.protection, "print"));
  const canCopy = $derived(can(meta.protection, "copy"));
  /** Proteção da cópia em andamento (R15). */
  let protecting = $state<{ title: string; done: (p: PdfProtect | null) => void } | null>(null);
  /** Pergunta a proteção da cópia; `null` se a pessoa cancelar. */
  function chooseProtect(title: string): Promise<PdfProtect | null> {
    return new Promise((done) => {
      protecting = {
        title,
        done: (p) => {
          protecting = null;
          done(p);
          if (!p) scroller?.focus();
        },
      };
    });
  }
  function unlockError(e: unknown): string {
    return e === "wrongPassword"
      ? t("Senha incorreta.")
      : e === "notOwner"
        ? t("Essa é a senha de abertura, não a de dono.")
        : e === "encryptedUnsupported"
          ? t("Este PDF usa uma proteção por senha que o Papeo não abre.")
          : e === "locked"
            ? t("Desbloqueie o Papeo para continuar.")
            : e === "timeout"
              ? t("O leitor demorou demais. Tente de novo.")
              : t("O leitor parou. Tente de novo.");
  }
  /** Janela bloqueada (R1–R4): pede a senha de abertura; cancelar fecha. */
  async function unlock(): Promise<boolean> {
    const ok = await passwordAsk.ask({
      title: t("PDF protegido"),
      message: t("“{name}” pede uma senha para abrir.", { name: meta.title }),
      label: t("Senha"),
      confirm: t("Abrir"),
      check: async (password) => {
        try {
          await pdfApi.unlock(password);
          return null;
        } catch (e) {
          return unlockError(e);
        }
      },
    });
    if (!ok) await pdfApi.close(true).catch(() => {});
    return ok;
  }
  /** "Desbloquear permissões…" (R9): a senha de dono libera tudo. */
  async function unlockOwner() {
    const ok = await passwordAsk.ask({
      title: t("Desbloquear permissões"),
      message: t("A senha de dono libera imprimir, copiar e editar este PDF."),
      label: t("Senha de dono"),
      confirm: t("Desbloquear"),
      check: async (password) => {
        try {
          await pdfApi.unlockOwner(password);
          return null;
        } catch (e) {
          return unlockError(e);
        }
      },
    });
    if (!ok) {
      scroller?.focus();
      return;
    }
    await refreshProtection();
    say(t("Permissões liberadas."));
    scroller?.focus();
  }
  /** A proteção pode ter mudado (dono, "Salvar como"). */
  async function refreshProtection() {
    try {
      const m = await pdfApi.meta();
      meta = { ...meta, protection: m.protection };
    } catch {
      // A janela segue com o que tinha.
    }
  }
  /** Sem "copiar" (R8): nada sai da camada de texto. */
  function blockCopy(e: ClipboardEvent) {
    if (canCopy) return;
    const target = e.target instanceof Element ? e.target : null;
    if (target?.closest("input, textarea")) return;
    e.preventDefault();
    say(t(PERM_REASON.copy));
  }

  $effect(() => {
    editor.signed = meta.signed;
  });
  // Versão nova: anotações relidas; no modo de edição, as das páginas à vista.
  $effect(() => {
    editor.sync(meta.edit.rev);
    if (!editor.on) return;
    const pages = visible;
    untrack(() => {
      for (const i of pages) editor.load(i).catch(() => {});
    });
  });

  // Formulário (R14): campos das páginas à vista, em leitura e em edição.
  $effect(() => {
    void meta.edit.rev;
    if (!meta.form) return;
    const pages = visible;
    untrack(() => {
      for (const i of pages) editor.loadFields(i).catch(() => {});
    });
  });

  /** Campo com texto digitado e ainda não gravado: grava antes de salvar
   *  (o valor vira operação ao sair do campo) e espera a fila. */
  async function settleFields() {
    const el = document.activeElement;
    if (el instanceof HTMLElement && el.closest(".form")) {
      el.blur();
      await tick();
    }
    await editor.settle();
  }

  function toggleEdit() {
    editor.on = !editor.on;
    editor.selected = null;
    if (!editor.on) scroller?.focus();
  }

  /** Retângulos da seleção de texto por página, em pontos da página. */
  function selectionRects(): Map<number, PdfRect[]> {
    const out = new Map<number, PdfRect[]>();
    const sel = getSelection();
    if (!sel || sel.isCollapsed || !inner) return out;
    const papers = [...inner.querySelectorAll<HTMLElement>(".paper[data-page]")].map((el) => ({
      page: Number(el.dataset.page),
      r: el.getBoundingClientRect(),
    }));
    for (let k = 0; k < sel.rangeCount; k++) {
      for (const cr of sel.getRangeAt(k).getClientRects()) {
        if (cr.width < 1 || cr.height < 1) continue;
        const cx = cr.left + cr.width / 2;
        const cy = cr.top + cr.height / 2;
        const p = papers.find((q) => cx >= q.r.left && cx <= q.r.right && cy >= q.r.top && cy <= q.r.bottom);
        const size = p && meta.pages[p.page];
        if (!p || !size) continue;
        const a = unboxPoint(size, zoom, rot, cr.left - p.r.left, cr.top - p.r.top);
        const b = unboxPoint(size, zoom, rot, cr.right - p.r.left, cr.bottom - p.r.top);
        const r: PdfRect = [Math.min(a.x, b.x), Math.min(a.y, b.y), Math.max(a.x, b.x), Math.max(a.y, b.y)];
        out.set(p.page, [...(out.get(p.page) ?? []), r]);
      }
    }
    for (const [page, rs] of out) out.set(page, mergeLineRects(rs));
    return out;
  }

  /** Soltou o botão com uma ferramenta de marcação: marca o texto selecionado. */
  function onmarkup() {
    const tool = editor.tool;
    if (!editor.on || !isMarkup(tool) || editor.busy) return;
    // A seleção termina depois do evento.
    setTimeout(async () => {
      const byPage = selectionRects();
      if (!byPage.size) return;
      getSelection()?.removeAllRanges();
      for (const [page, rects] of byPage) {
        if (rects.length && !(await editor.add(page, { type: "markup", kind: tool, rects: rects.map(rectBox) }))) break;
      }
    }, 0);
  }

  function recolor(c: PdfRgb) {
    const s = editor.selected;
    const a = editor.find(s);
    if (!s || !a?.kind) return;
    void editor.replace(s, a.kind, c, a.author);
  }
  function removeSelected() {
    const s = editor.selected;
    if (s) void editor.remove(s);
  }
  /** Setas com uma anotação selecionada: move 1 pt (10 com Shift). */
  function nudge(dx: number, dy: number) {
    const s = editor.selected;
    const a = editor.find(s);
    const p = s && meta.pages[s.page];
    if (!s || !a?.kind || !p) return;
    void editor.replace(s, translate(a.kind, dx, dy, p), a.color ?? editor.color, a.author);
  }

  // ---- salvar (R2, R5–R7) ----

  let savingEdit = $state(false);
  /** Alteração ou gravação passando de 1 s: aviso de andamento (R30). */
  let slow = $state("");
  $effect(() => {
    // Com a pergunta da proteção aberta, ainda não está gravando.
    const what = savingEdit && !protecting ? tk("Salvando o PDF…") : editor.busy ? tk("Aplicando a alteração…") : "";
    slow = "";
    if (!what) return;
    const timer = setTimeout(() => (slow = t(what)), 1000);
    return () => clearTimeout(timer);
  });
  function afterSave(r: PdfSaved) {
    meta = { ...meta, title: r.title, path: r.path, attachment: false, edit: r.edit };
    say(t("Salvo em {path}", { path: r.path }));
  }
  /** "Atualizar para AES-256" que não dá (spec 46): a proteção fica. */
  const UPGRADE_BLOCKED: Record<string, string> = {
    samePassword: tk(
      "Não dá para atualizar para AES-256: a senha de dono é igual à de abertura e há restrições. A proteção fica como está.",
    ),
    password: tk(
      "Não dá para atualizar para AES-256 sem mudar a senha de abertura (ela tem caracteres que o AES-256 grava de outro jeito). A proteção fica como está.",
    ),
  };
  function saveError(e: unknown) {
    const code = String(e);
    const perm = permOfCode(code);
    const known: Record<string, string> = {
      exists: tk("Já existe um arquivo com esse nome. Escolha outro."),
      savedReopen: tk("Salvo. Para continuar editando com a proteção nova, feche e abra o arquivo de novo."),
      staleReopen: tk("Este arquivo já foi gravado com a proteção nova. Feche e abra de novo, ou use Salvar como para outro arquivo."),
      openElsewhere: tk("Esse arquivo está aberto em outra janela do Papeo. Feche-a ou escolha outro nome."),
      flattenOwnFile: tk("A cópia achatada precisa de outro nome: este é o arquivo aberto."),
      locked: tk("Desbloqueie o Papeo para salvar."),
      ownerRequired: tk("Mudar a proteção pede a senha de dono (Desbloquear permissões…)."),
      // Sem proteção, o problema é a estrutura do arquivo, não a senha.
      editUnsupported: meta.protection
        ? tk("O Papeo não consegue gravar este PDF mantendo a proteção. Use \"Salvar como\".")
        : EDIT_ERRORS.editUnsupported,
      upgradeSamePassword: UPGRADE_BLOCKED.samePassword,
      upgradePassword: UPGRADE_BLOCKED.password,
    };
    say(t(known[code] ?? (perm ? PERM_REASON[perm] : tk("Não foi possível salvar o PDF."))));
  }
  /** Salva no próprio arquivo; `true` se gravou. */
  async function saveEdits(force = false): Promise<boolean> {
    if (savingEdit) return false;
    savingEdit = true;
    await settleFields();
    try {
      afterSave(await pdfApi.save(force));
      return true;
    } catch (e) {
      if (e === "needsSaveAs") {
        savingEdit = false;
        return await saveEditsAs();
      }
      if (e === "changedOnDisk") ask = { kind: "disk" };
      else saveError(e);
      return false;
    } finally {
      savingEdit = false;
    }
  }
  async function saveEditsAs(): Promise<boolean> {
    if (savingEdit) return false;
    savingEdit = true;
    await settleFields();
    try {
      const protect = await chooseProtect(t("Salvar como"));
      if (!protect) return false;
      const r = await pdfApi.saveAs(false, protect);
      if (!r) return false;
      afterSave(r);
      // A proteção escolhida passa a ser a do documento (R19).
      if (protect.mode !== "keep") await refreshProtection();
      return true;
    } catch (e) {
      saveError(e);
      return false;
    } finally {
      savingEdit = false;
    }
  }
  /** "Salvar como achatado…" (R16): cópia com o formulário achatado; a
   *  janela continua no documento dela. */
  async function saveFlat() {
    if (savingEdit) return;
    savingEdit = true;
    await settleFields();
    try {
      const protect = await chooseProtect(t("Salvar como achatado"));
      if (!protect) return;
      const r = await pdfApi.saveAs(true, protect);
      if (r) say(t("Cópia com o formulário achatado salva."));
    } catch (e) {
      saveError(e);
    } finally {
      savingEdit = false;
    }
  }
  /** Resposta à pergunta de fechar (R5). */
  async function answerClose(choice: "save" | "discard" | "cancel") {
    ask = null;
    if (choice === "cancel") {
      await pdfApi.cancelClose().catch(() => {});
      scroller?.focus();
      return;
    }
    if (choice === "save" && !(await saveEdits())) {
      // Não salvou (cancelou o "Salvar como", erro): a saída do app para.
      await pdfApi.cancelClose().catch(() => {});
      return;
    }
    await pdfApi.close(true).catch(() => {});
  }

  const label = (() => {
    try {
      return getCurrentWebviewWindow().label;
    } catch {
      return "pdf-1";
    }
  })();
  const base = isWindows ? "http://papeo-pdf.localhost" : "papeo-pdf://localhost";
  const mock = () => (window as { __PAPEO_PDF_MOCK?: (p: number, w: number, h: number) => string }).__PAPEO_PDF_MOCK;

  const layout = $derived(buildLayout(meta.pages, zoom, rot));
  const innerW = $derived(Math.max(viewW, layout.maxW + PAD * 2));
  const visible = $derived.by(() => {
    const out: number[] = [];
    if (!meta.pages.length) return out;
    const a = pageAt(layout.tops, Math.max(0, scrollTop - viewH));
    const b = pageAt(layout.tops, scrollTop + viewH * 2);
    for (let i = a; i <= b; i++) out.push(i);
    return out;
  });
  const current = $derived(meta.pages.length ? pageAt(layout.tops, scrollTop + viewH / 2) : 0);

  // Texto e links por versão: depois de uma alteração (inclusive de
  // páginas) a camada de texto relê.
  const pageData = $derived.by(() => {
    void meta.edit.rev;
    return createPageData();
  });
  // Sumário relido a cada versão (excluir e mover páginas mudam os destinos).
  $effect(() => {
    void meta.edit.rev;
    untrack(() => {
      pdfApi
        .outline()
        .then((o) => (outline = o))
        .catch(() => {});
      // Resultados da busca de antes apontariam para as páginas velhas.
      if (search.open && search.hits.length) search.refresh();
    });
  });
  const search = new PdfSearch(() => current, reveal);
  const NO_MARKS: { r: PdfRect; cur: boolean }[] = [];

  /** Realces da busca na página `i` (o resultado atual marcado). */
  function marksFor(i: number) {
    const ids = search.byPage.get(i);
    if (!ids) return NO_MARKS;
    const out: { r: PdfRect; cur: boolean }[] = [];
    for (const id of ids) for (const r of search.hits[id].rects) out.push({ r, cur: id === search.index });
    return out;
  }

  /** Rola até centralizar o 1º retângulo do resultado. */
  function reveal(hit: PdfHit) {
    const el = scroller;
    const p = meta.pages[hit.page];
    const r = hit.rects[0];
    if (!el || !p || !r) return;
    const c = boxPoint(p, zoom, rot, (r[0] + r[2]) / 2, (r[1] + r[3]) / 2);
    const b = pageBox(p, zoom, rot);
    el.scrollTop = Math.max(0, layout.tops[hit.page] + c.y - el.clientHeight / 2);
    el.scrollLeft = Math.max(0, (innerW - b.w) / 2 + c.x - el.clientWidth / 2);
    scrollTop = el.scrollTop;
  }

  function openLink(page: number, l: PdfLink, n: number) {
    if (l.page !== undefined && l.page !== null) goTo(l.page + 1);
    else if (l.uri) pdfApi.openLink(page, n).catch(() => {});
    // O foco não fica no botão do link (as teclas de rolagem voltam a valer).
    scroller?.focus();
  }

  function closeSearch() {
    search.close();
    scroller?.focus();
  }

  $effect(() => {
    document.documentElement.dataset.theme = theme;
  });
  $effect(() => {
    document.title = meta.edit.modified ? `${meta.title} •` : meta.title;
  });
  $effect(() => {
    const c = current + 1;
    if (!editing) pageInput = String(c);
  });

  function url(i: number): string {
    const m = mock();
    const p = meta.pages[i];
    // A versão no endereço: depois de uma alteração a imagem é pedida de novo
    // (o desenho do mock também depende dela).
    const v = meta.edit.rev;
    if (m) return m(i, p.w, p.h) + `#${v}`;
    return `${base}/${label}/${i}/${scaleBand(zoom, dpr, p)}.png?v=${v}`;
  }
  // ---- imprimir, salvar cópia, posição ----

  const PRINT_WARN = 300;
  /** Ações que mostram que o diálogo de impressão já fechou. */
  const PRINT_DONE_EVENTS = ["pointerdown", "keydown", "wheel"] as const;
  function say(text: string) {
    notice = text;
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => (notice = ""), 6000);
  }
  function printUrl(i: number, scale: number): string {
    const m = mock();
    const p = meta.pages[i];
    if (m) return m(i, p.w, p.h);
    return `${base}/${label}/${i}/${scale}.png?v=${meta.edit.rev}`;
  }
  function askPrint() {
    if (printing || !meta.pages.length || failure) return;
    if (!canPrint) {
      say(t(PERM_REASON.print));
      return;
    }
    if (meta.pages.length > PRINT_WARN) printAsk = true;
    else startPrint();
  }
  /** Monta as páginas (≈150 dpi; acima de 300 páginas, menos) e imprime. */
  function startPrint() {
    printAsk = false;
    const scale = meta.pages.length > PRINT_WARN ? 1.5 : 2;
    printGen++;
    printDone = 0;
    printing = true;
    // Por página, a maior escala que caiba no teto de pixels (até `scale`).
    printUrls = meta.pages.map((p, i) => printUrl(i, Math.min(scale, scaleBand(scale, 1, p))));
  }
  function cancelPrint() {
    printGen++;
    printing = false;
    printUrls = [];
    scroller?.focus();
  }
  async function printReady() {
    const gen = printGen;
    await tick();
    if (gen !== printGen) return;
    printing = false;
    try {
      await pdfApi.print();
      // Reserva para quando `afterprint` não vem (impressão nativa do
      // macOS): a visão some na próxima ação da pessoa na janela (com o
      // diálogo de impressão aberto a janela não recebe nenhuma).
      const done = () => {
        for (const ev of PRINT_DONE_EVENTS) window.removeEventListener(ev, done, true);
        if (gen === printGen && !printing) printUrls = [];
      };
      for (const ev of PRINT_DONE_EVENTS) window.addEventListener(ev, done, true);
    } catch (e) {
      say(e === "permPrint" ? t(PERM_REASON.print) : t("Não foi possível preparar a impressão."));
      printUrls = [];
    }
  }
  function printFailed() {
    printing = false;
    printUrls = [];
    say(t("Não foi possível preparar a impressão."));
  }
  let saving = false;
  async function saveCopy() {
    if (saving) return;
    saving = true;
    try {
      const path = await pdfApi.saveCopy();
      if (path) say(t("Cópia salva em {path}", { path }));
    } catch (e) {
      say(
        e === "noSource"
          ? t("Este PDF não tem arquivo de origem para copiar.")
          : e === "exists"
            ? t("Já existe um arquivo com esse nome. Escolha outro.")
            : t("Não foi possível salvar a cópia."),
      );
    } finally {
      saving = false;
    }
  }
  // Grava a posição um instante depois de a pessoa parar (R9): a página no
  // topo da área visível (a que `goTo` põe no topo ao restaurar) e só se
  // mudou desde a abertura (PDF só aberto não entra no arquivo).
  const topPage = $derived(meta.pages.length ? pageAt(layout.tops, scrollTop + PAD) : 0);
  let opened = "";
  let moved = false;
  $effect(() => {
    const page = topPage;
    const z = zoom;
    if (!restored || !meta.path) return;
    const at = `${page}@${z}`;
    if (!opened) opened = at;
    // Depois de a pessoa sair do ponto de abertura, voltar a ele também grava.
    if (at !== opened) moved = true;
    if (!moved) return;
    const timer = setTimeout(() => pdfApi.position(page, z).catch(() => {}), 1000);
    return () => clearTimeout(timer);
  });

  /** Miniatura: mesma URL, na escala 0.25. */
  function thumbUrl(i: number): string {
    const m = mock();
    const p = meta.pages[i];
    if (m) return m(i, p.w, p.h) + `#${meta.edit.rev}`;
    return `${base}/${label}/${i}/0.25.png?v=${meta.edit.rev}`;
  }

  // ---- zoom e navegação ----

  /** Troca zoom/rotação mantendo o ponto de leitura (página + deslocamento relativo) sob `py`. */
  async function relayout(change: () => void, py = viewH / 2, px = viewW / 2) {
    const el = scroller;
    if (!el || !meta.pages.length) {
      change();
      return;
    }
    const y = el.scrollTop + py;
    const i = pageAt(layout.tops, y);
    const h = pageBox(meta.pages[i], zoom, rot).h;
    const rel = h > 0 ? (y - layout.tops[i]) / h : 0;
    const xr = innerW > 0 ? (el.scrollLeft + px) / innerW : 0.5;
    change();
    await tick();
    const nh = pageBox(meta.pages[i], zoom, rot).h;
    el.scrollTop = layout.tops[i] + rel * nh - py;
    el.scrollLeft = xr * innerW - px;
    scrollTop = el.scrollTop;
  }

  function setZoom(z: number, py?: number, px?: number) {
    const nz = clampZoom(z);
    if (Math.abs(nz - zoom) < 1e-6) return;
    void relayout(() => (zoom = nz), py, px);
  }
  const step = (f: number) => setZoom(zoom * f);

  function fitWidth() {
    const widest = Math.max(1, ...meta.pages.map((p) => pageBox(p, 1, rot).w));
    setZoom((viewW - PAD * 2 - 2) / widest);
  }
  function fitPage() {
    const p = meta.pages[current];
    if (!p) return;
    const b = pageBox(p, 1, rot);
    setZoom(Math.min((viewW - PAD * 2 - 2) / b.w, (viewH - PAD * 2) / b.h));
  }
  function rotate() {
    void relayout(() => (rot = (rot + 90) % 360));
  }

  function goTo(n: number) {
    const el = scroller;
    if (!el || !meta.pages.length) return;
    const i = Math.min(meta.pages.length - 1, Math.max(0, Math.round(n) - 1));
    el.scrollTop = layout.tops[i] - PAD / 2;
    scrollTop = el.scrollTop;
  }
  function commitPage() {
    editing = false;
    const n = parseInt(pageInput, 10);
    if (Number.isFinite(n)) goTo(n);
    else pageInput = String(current + 1);
  }

  function onwheel(e: WheelEvent) {
    if (!(e.ctrlKey || e.metaKey) || !scroller) return;
    e.preventDefault();
    const r = scroller.getBoundingClientRect();
    const dy = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
    setZoom(zoom * Math.exp(-Math.max(-120, Math.min(120, dy)) * 0.0025), e.clientY - r.top, e.clientX - r.left);
  }

  function onkeydown(e: KeyboardEvent) {
    // O diálogo de assinatura cuida das próprias teclas (Esc fecha).
    if (signing || protecting || passwordAsk.current || meta.locked) return;
    const mod = isMac ? e.metaKey : e.ctrlKey;
    const key = e.key;
    if (mod && key.toLowerCase() === "w") {
      e.preventDefault();
      // O campo em digitação grava antes (fechar com alteração pergunta).
      void settleFields().then(() => pdfApi.close());
      return;
    }
    if (mod && (key === "=" || key === "+")) {
      e.preventDefault();
      step(1.25);
      return;
    }
    if (mod && (key === "-" || key === "_")) {
      e.preventDefault();
      step(0.8);
      return;
    }
    if (mod && key === "0") {
      e.preventDefault();
      setZoom(1);
      return;
    }
    if (mod && key.toLowerCase() === "p") {
      e.preventDefault();
      askPrint();
      return;
    }
    const target0 = e.target instanceof Element ? e.target : null;
    const inField = !!target0?.closest("input, textarea, select");
    if (mod && key.toLowerCase() === "s") {
      e.preventDefault();
      // Com alterações, salva no arquivo (R2); sem, "Salvar uma cópia". O
      // campo em digitação grava antes de decidir.
      const shift = e.shiftKey;
      void settleFields().then(() => {
        if (shift) void saveEditsAs();
        else if (meta.edit.modified) void saveEdits();
        else void saveCopy();
      });
      return;
    }
    if (mod && key.toLowerCase() === "e") {
      e.preventDefault();
      toggleEdit();
      return;
    }
    if (mod && !inField && (key.toLowerCase() === "z" || (key.toLowerCase() === "y" && !isMac))) {
      e.preventDefault();
      if (key.toLowerCase() === "y" || e.shiftKey) void editor.redo();
      else void editor.undo();
      return;
    }
    // Teclas da anotação selecionada só com o foco na página (num botão,
    // numa aba ou num item da lista, Enter e setas são deles).
    const interactive = !!target0?.closest("input, textarea, select, button, a, [role=tab], [contenteditable]");
    if (editor.on && !interactive && !mod && editor.selected) {
      const sel = editor.selected;
      if (key === "Delete" || key === "Backspace") {
        e.preventDefault();
        removeSelected();
        return;
      }
      if (key === "Escape") {
        e.preventDefault();
        editor.selected = null;
        return;
      }
      if (key === "Enter") {
        e.preventDefault();
        editor.textRequest = sel;
        return;
      }
      const d = e.shiftKey ? 10 : 1;
      const arrows: Record<string, [number, number]> = { ArrowLeft: [-d, 0], ArrowRight: [d, 0], ArrowUp: [0, -d], ArrowDown: [0, d] };
      if (arrows[key]) {
        e.preventDefault();
        nudge(...arrows[key]);
        return;
      }
    }
    if (editor.on && !inField && key === "Escape" && editor.tool !== "select" && !search.open) {
      e.preventDefault();
      editor.tool = "select";
      return;
    }
    if (mod && key.toLowerCase() === "f") {
      e.preventDefault();
      search.show();
      return;
    }
    if (key === "Escape" && search.open) {
      e.preventDefault();
      closeSearch();
      return;
    }
    const target = e.target instanceof Element ? e.target : null;
    // Ctrl/⌘+A seleciona só o texto das páginas (nos campos, o nativo).
    if (mod && key.toLowerCase() === "a" && !target?.closest("input, textarea") && inner && canCopy) {
      e.preventDefault();
      getSelection()?.selectAllChildren(inner);
      return;
    }
    // Rolagem pelo teclado: nunca com Ctrl/⌘/Alt (Ctrl+C e afins ficam nativos).
    if (target?.closest("input, button, select, textarea") || !scroller || mod || e.altKey) return;
    const el = scroller;
    const page = el.clientHeight * 0.9;
    const move = (dy: number) => {
      e.preventDefault();
      el.scrollTop += dy;
    };
    if (key === "PageDown" || (key === " " && !e.shiftKey)) move(page);
    else if (key === "PageUp" || (key === " " && e.shiftKey)) move(-page);
    else if (key === "ArrowDown") move(48);
    else if (key === "ArrowUp") move(-48);
    else if (key === "ArrowRight") {
      e.preventDefault();
      el.scrollLeft += 48;
    } else if (key === "ArrowLeft") {
      e.preventDefault();
      el.scrollLeft -= 48;
    } else if (key === "Home") {
      e.preventDefault();
      el.scrollTop = 0;
    } else if (key === "End") {
      e.preventDefault();
      el.scrollTop = el.scrollHeight;
    }
  }

  const failureText = $derived(
    failure === "timeout"
      ? t("Este PDF não pôde ser exibido: o leitor demorou demais.")
      : failure === "memory"
        ? t("Este PDF não pôde ser exibido: faltou memória.")
        : failure
          ? t("Este PDF não pôde ser exibido: o leitor parou.")
          : "",
  );

  /** Abre ajustado à largura, sem passar de 100%. */
  function fitWidthInitial() {
    const widest = Math.max(1, ...meta.pages.map((p) => p.w));
    zoom = clampZoom(Math.min(1, (viewW - PAD * 2 - 2) / widest));
  }

  onMount(() => {
    const dark = window.matchMedia("(prefers-color-scheme: dark)");
    const onScheme = (e: MediaQueryListEvent) => (theme = e.matches ? "dark" : "light");
    theme = dark.matches ? "dark" : "light";
    dark.addEventListener("change", onScheme);
    const el = scroller!;
    el.addEventListener("wheel", onwheel, { passive: false });
    viewW = el.clientWidth;
    viewH = el.clientHeight;
    const ro = new ResizeObserver(() => {
      viewW = el.clientWidth;
      viewH = el.clientHeight;
      dpr = window.devicePixelRatio || 1;
    });
    ro.observe(el);
    // Outro monitor, outra densidade: o tamanho em CSS px não muda.
    let dppx: MediaQueryList | undefined;
    const onDpr = () => {
      dpr = window.devicePixelRatio || 1;
      watchDpr();
    };
    const watchDpr = () => {
      dppx?.removeEventListener("change", onDpr);
      dppx = window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`);
      dppx.addEventListener("change", onDpr);
    };
    watchDpr();
    // Desmontar antes de o `listen` responder também solta os ouvintes.
    const unlisten = listen<string>(PDF_WORKER_FAILED, (e) => (failure = e.payload || "crashed"));
    const unlistenClose = listen(PDF_ASK_CLOSE, () => (ask = { kind: "close" }));
    const unlistenLocked = listen(PDF_LOCKED, () => passwordAsk.clear());
    pdfApi
      .meta()
      .then(async (m) => {
        setLang(m.lang);
        meta = m;
        if (m.locked) {
          // Senha de abertura (R1): nada do documento antes dela.
          if (!(await unlock())) return;
          m = await pdfApi.meta();
          meta = m;
          scroller?.focus();
        }
        const pos = m.position;
        if (pos && pos.page < m.pages.length) {
          // Volta onde a pessoa parou (R9).
          zoom = clampZoom(pos.zoom);
          await tick();
          goTo(pos.page + 1);
        } else if (m.pages.length) fitWidthInitial();
        restored = true;
      })
      .catch(() => (failure = "crashed"));
    el.focus();
    return () => {
      dark.removeEventListener("change", onScheme);
      el.removeEventListener("wheel", onwheel);
      ro.disconnect();
      dppx?.removeEventListener("change", onDpr);
      void unlisten.then((off) => off());
      void unlistenClose.then((off) => off());
      void unlistenLocked.then((off) => off());
    };
  });
</script>

<svelte:window
  {onkeydown}
  onpointerup={onmarkup}
  oncontextmenu={(e) => e.preventDefault()}
  onafterprint={() => (printUrls = [])}
/>

<div class="pdf">
  <CloudSaveBar />
  <div class="bar" role="toolbar" aria-label={t("Ferramentas do leitor de PDF")} inert={meta.locked}>
    <button
      aria-label={t("Painel lateral")}
      title={t("Painel lateral")}
      aria-pressed={side}
      class:on={side}
      onclick={() => (side = !side)}
    >
      <PanelLeft size={16} />
    </button>
    <span class="name" title={meta.path ?? meta.title}>{meta.title}{meta.edit.modified ? " •" : ""}</span>
    <span class="grow"></span>
    {#if meta.protection && !meta.protection.owner}
      <button
        aria-label={t("Desbloquear permissões…")}
        title={t("Desbloquear permissões…")}
        data-action="unlock-owner"
        onclick={() => void unlockOwner()}
      >
        <KeyRound size={16} />
      </button>
    {/if}
    <button
      aria-label={t("Editar")}
      title={t("Editar (Ctrl/⌘+E)")}
      aria-pressed={editor.on}
      data-action="edit"
      class:on={editor.on}
      onclick={toggleEdit}
    >
      <Pencil size={16} />
    </button>
    <button
      aria-label={t("Buscar no documento")}
      title={t("Buscar no documento")}
      aria-pressed={search.open}
      class:on={search.open}
      onclick={() => (search.open ? closeSearch() : search.show())}
    >
      <Search size={16} />
    </button>
    <button
      aria-label={t("Imprimir")}
      title={canPrint ? t("Imprimir") : t(PERM_REASON.print)}
      onclick={askPrint}
      disabled={printing || !canPrint}
    >
      <Printer size={16} />
    </button>
    <button aria-label={t("Salvar uma cópia")} title={t("Salvar uma cópia")} onclick={() => void saveCopy()}>
      <Download size={16} />
    </button>
    <span class="sep"></span>
    <input
      class="pg"
      type="number"
      min="1"
      max={meta.pages.length}
      aria-label={t("Ir para a página")}
      title={t("Ir para a página")}
      bind:value={pageInput}
      onfocus={() => (editing = true)}
      onblur={commitPage}
      onkeydown={(e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          (e.currentTarget as HTMLInputElement).blur();
          scroller?.focus();
        }
      }}
    />
    <span class="muted">{t("de {n}", { n: meta.pages.length })}</span>
    <span class="sep"></span>
    <button aria-label={t("Diminuir zoom")} title={t("Diminuir zoom")} onclick={() => step(0.8)}><Minus size={16} /></button>
    <span class="zoom" aria-live="polite">{Math.round(zoom * 100)}%</span>
    <button aria-label={t("Aumentar zoom")} title={t("Aumentar zoom")} onclick={() => step(1.25)}><Plus size={16} /></button>
    <button aria-label={t("Ajustar à largura")} title={t("Ajustar à largura")} onclick={fitWidth}><MoveHorizontal size={16} /></button>
    <button aria-label={t("Ajustar à página")} title={t("Ajustar à página")} onclick={fitPage}><Maximize size={16} /></button>
    <button aria-label={t("Girar 90°")} title={t("Girar 90°")} onclick={rotate}><RotateCw size={16} /></button>
  </div>

  {#if editor.on}
    <EditBar
      {editor}
      edit={meta.edit}
      form={meta.form}
      protection={meta.protection}
      onsave={() => void saveEdits()}
      onflatten={() => void saveFlat()}
      onsign={() => (signing = true)}
      onremove={removeSelected}
      onrecolor={recolor}
    />
  {/if}
  {#if ask?.kind === "close"}
    <div class="warn" role="alertdialog" aria-label={t("Alterações não salvas")}>
      <span>{t("Salvar as alterações em \"{name}\" antes de fechar?", { name: meta.title })}</span>
      <button class="text" onclick={() => void answerClose("save")}>{t("Salvar")}</button>
      <button class="text" onclick={() => void answerClose("discard")}>{t("Não salvar")}</button>
      <button class="text" onclick={() => void answerClose("cancel")}>{t("Cancelar")}</button>
    </div>
  {:else if ask?.kind === "disk"}
    <div class="warn" role="alertdialog" aria-label={t("Arquivo alterado")}>
      <span>{t("O arquivo foi alterado por outro programa depois de aberto. Sobrescrever perde essas mudanças.")}</span>
      <button class="text" onclick={() => ((ask = null), void saveEditsAs())}>{t("Salvar como…")}</button>
      <button class="text" onclick={() => ((ask = null), void saveEdits(true))}>{t("Sobrescrever")}</button>
      <button class="text" onclick={() => (ask = null)}>{t("Cancelar")}</button>
    </div>
  {:else if ask?.kind === "signed"}
    {@const a = ask}
    <div class="warn" role="alertdialog" aria-label={t("Documento assinado")}>
      <span>{t("Este PDF tem assinatura digital. Qualquer alteração invalida a assinatura.")}</span>
      <button class="text" onclick={() => a.done(true)}>{t("Alterar mesmo assim")}</button>
      <button class="text" onclick={() => a.done(false)}>{t("Cancelar")}</button>
    </div>
  {:else if ask?.kind === "author"}
    {@const a = ask}
    <form
      class="warn ask"
      aria-label={t("Autor das anotações")}
      onsubmit={(e) => {
        e.preventDefault();
        a.done(a.name);
      }}
    >
      <label for="pdf-author">{t("Seu nome nas anotações (fica gravado no PDF; muda depois nas Configurações):")}</label>
      <input
        id="pdf-author"
        bind:this={authorField}
        bind:value={a.name}
        maxlength="100"
        autocomplete="name"
        onkeydown={(e) => {
          e.stopPropagation();
          if (e.key === "Escape") a.done(null);
        }}
      />
      <button class="text" type="submit" data-action="author-ok">{t("Continuar")}</button>
      <button class="text" type="button" onclick={() => a.done("")}>{t("Sem autor")}</button>
    </form>
  {/if}
  {#if failure}
    <div class="warn" role="alert">{failureText}</div>
  {/if}
  {#if printAsk}
    <div class="warn" role="alert">
      <span>{t("Este PDF tem {n} páginas. Imprimir pode demorar e usar muita memória.", { n: meta.pages.length })}</span>
      <button class="text" onclick={startPrint}>{t("Imprimir mesmo assim")}</button>
      <button class="text" onclick={() => ((printAsk = false), scroller?.focus())}>{t("Cancelar")}</button>
    </div>
  {/if}
  {#if printing}
    <div class="note" role="status">
      <span>{t("Preparando a impressão… {done} de {n}", { done: printDone, n: printUrls.length })}</span>
      <button class="text" onclick={cancelPrint}>{t("Cancelar")}</button>
    </div>
  {:else if slow}
    <div class="note" role="status" aria-live="polite">{slow}</div>
  {:else if notice}
    <div class="note" role="status">{notice}</div>
  {/if}

  <div class="body">
  {#if side}
    <Sidebar
      pages={meta.pages}
      {rot}
      {current}
      {outline}
      {thumbUrl}
      {editor}
      rev={meta.edit.rev}
      onsay={say}
      protection={meta.protection}
      onprotect={chooseProtect}
      ongo={(i, keepFocus) => {
        goTo(i + 1);
        if (!keepFocus) scroller?.focus();
      }}
      onannot={(page, index) => {
        goTo(page + 1);
        editor.on = true;
        editor.tool = "select";
        editor.selected = { page, index };
      }}
    />
  {/if}
  <div
    class="scroller"
    class:nocopy={!canCopy && !(editor.on && isMarkup(editor.tool))}
    oncopy={blockCopy}
    oncut={blockCopy}
    bind:this={scroller}
    tabindex="-1"
    role="document"
    aria-label={t("Documento PDF")}
    onscroll={(e) => (scrollTop = e.currentTarget.scrollTop)}
  >
    <div class="inner" bind:this={inner} style:width="{innerW}px" style:height="{layout.total}px">
      {#each visible as i (i)}
        {@const p = meta.pages[i]}
        {@const b = pageBox(p, zoom, rot)}
        <div class="slot" style:top="{layout.tops[i]}px" style:left="{(innerW - b.w) / 2}px">
          <Page
            url={url(i)}
            w={b.w}
            h={b.h}
            iw={p.w * zoom}
            ih={p.h * zoom}
            {rot}
            label={t("Página {n}", { n: i + 1 })}
            index={i}
            {zoom}
            load={pageData}
            marks={marksFor(i)}
            onlink={openLink}
          >
            {#snippet overlay()}
              {#if meta.form}
                <FormLayer
                  index={i}
                  {zoom}
                  {editor}
                  fields={editor.fields.get(i)?.list ?? NO_FIELDS}
                  inert={(editor.on && editor.tool !== "select") || !can(meta.protection, "fill")}
                />
              {/if}
              {#if editor.on}
                <EditLayer index={i} page={p} {zoom} {rot} {editor} list={editor.annots.get(i) ?? NO_ANNOTS} />
              {/if}
            {/snippet}
          </Page>
        </div>
      {/each}
    </div>
  </div>
  {#if search.open}
    <SearchBar {search} onclose={closeSearch} />
  {/if}
  </div>
</div>

{#if signing}
  <SignDialog
    onclose={() => (signing = false)}
    onuse={(mark, aspect) => {
      signing = false;
      editor.stamp = { mark, aspect };
      editor.tool = "stamp";
      editor.selected = null;
    }}
  />
{/if}

<PasswordAsk />
{#if protecting}
  {@const pr = protecting}
  <ProtectDialog
    title={pr.title}
    protection={meta.protection}
    signed={meta.signed}
    protectedSources={meta.protectedSources ?? false}
    onconfirm={(p) => pr.done(p)}
    oncancel={() => pr.done(null)}
  />
{/if}

{#if printUrls.length}
  {#key printGen}
    <PrintView
      urls={printUrls}
      onprogress={(n) => (printDone = n)}
      onready={() => void printReady()}
      onfail={printFailed}
    />
  {/key}
{/if}

<style>
  .pdf {
    display: flex;
    flex-direction: column;
    height: 100vh;
    background: var(--bg-subtle);
    color: var(--text);
    font-family: var(--font);
    font-size: 13px;
  }
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px;
    padding: 6px 10px;
    background: var(--bg);
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }
  .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .grow {
    flex: 1;
  }
  .sep {
    width: 1px;
    height: 18px;
    background: var(--border);
    margin: 0 6px;
  }
  .muted {
    color: var(--text-muted);
    margin-left: 4px;
    white-space: nowrap;
  }
  .zoom {
    min-width: 46px;
    text-align: center;
    font-variant-numeric: tabular-nums;
  }
  .pg {
    width: 52px;
    text-align: center;
    padding: 3px 4px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    appearance: textfield;
  }
  .pg::-webkit-inner-spin-button,
  .pg::-webkit-outer-spin-button {
    display: none;
  }
  button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text);
    cursor: pointer;
  }
  button:hover {
    background: var(--bg-hover);
  }
  button.on {
    background: var(--bg-hover);
    color: var(--accent);
  }
  .note {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 14px;
    background: var(--bg);
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
    overflow-wrap: anywhere;
  }
  button.text {
    width: auto;
    padding: 2px 8px;
    color: var(--accent);
  }
  @media print {
    .pdf {
      display: none;
    }
    :global(html),
    :global(body) {
      height: auto !important;
      overflow: visible !important;
      background: #fff !important;
    }
  }
  .warn {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
    padding: 8px 14px;
    background: var(--warn-bg);
    color: var(--warn-text);
    border-bottom: 1px solid var(--warn-border);
    flex-shrink: 0;
  }
  .body {
    position: relative;
    display: flex;
    flex: 1;
    min-height: 0;
  }
  .scroller.nocopy :global(.text) {
    user-select: none;
    -webkit-user-select: none;
  }
  .scroller {
    flex: 1;
    min-width: 0;
    min-height: 0;
    overflow: auto;
    outline: none;
  }
  .inner {
    position: relative;
  }
  .slot {
    position: absolute;
  }
  .ask label {
    white-space: normal;
  }
  .ask input {
    min-width: 160px;
    flex: 1;
    max-width: 260px;
    padding: 4px 8px;
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
  }
</style>
