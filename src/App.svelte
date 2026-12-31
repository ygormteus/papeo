<script lang="ts">
  import { setLang, t, tk, locale } from "./lib/i18n.svelte";
  import { onMount, untrack } from "svelte";
  import {
    ArrowDown,
    ArrowUp,
    Bell,
    BellOff,
    AppWindow,
    CalendarClock,
    Check,
    Columns2,
    LogOut,
    MailCheck,
    Palette,
    RotateCw,
    Rows2,
    Snowflake,
    Trash2,
    UserPlus,
  } from "@lucide/svelte";
  import { destination } from "./lib/social";
  import { editingAccount, fingerprint } from "./lib/communication/records";
  import PasswordAsk from "./lib/PasswordAsk.svelte";
  import { passwordAsk } from "./lib/pdfPassword.svelte";
  import type { SettingsTarget } from "./lib/settingsIndex";
  import ContactPanel from "./lib/ContactPanel.svelte";
  import TaskList, { type TaskActions } from "./lib/TaskList.svelte";
  import { groupOf } from "./lib/tasks";
  import { minuteTick } from "./lib/when";
  import ConfirmDialog from "./lib/ConfirmDialog.svelte";
  import UpdateNotice from "./lib/UpdateNotice.svelte";
  import ContextMenu from "./lib/ContextMenu.svelte";
  import Home from "./lib/Home.svelte";
  import LockScreen from "./lib/LockScreen.svelte";
  import CallBar from "./lib/whatsapp/CallBar.svelte";
  import { callErrorText, startCall } from "./lib/whatsapp/calls.svelte";
  import Sidebar from "./lib/Sidebar.svelte";
  import { watchDeadlines } from "./lib/communication/deadlines";
  import Topbar from "./lib/Topbar.svelte";
  import HomeStats from "./lib/HomeStats.svelte";
  import { home, watchMemory } from "./lib/homeState.svelte";
  import { lazy, onLazyError, preloadWhenIdle } from "./lib/lazy.svelte";
  import { needsReader, readerKind } from "./lib/readerKind";
  import {
    SPLIT_GAP,
    dragRatio,
    edgeRatio,
    evenNeighbors,
    isCollapsed,
    loadLayout,
    nudgeRatio,
    paneSpans,
    saveLayout,
    savedRatios,
    sideDir,
    type SplitDir,
    type SplitSide,
  } from "./lib/splitLayout";
  // Telas e diálogos carregados sob demanda (spec 39).
  // Os leitores configurados têm prioridade na fila de pré-carga ociosa.
  const mailReader = lazy(() => import("./lib/MailReader.svelte"), () => needsReader(snap.services, "mail"));
  const talkReader = lazy(() => import("./lib/TalkReader.svelte"), () => needsReader(snap.services, "talk"));
  const whatsappReader = lazy(() => import("./lib/WhatsAppReader.svelte"), () => needsReader(snap.services, "whatsapp"));
  const commandPalette = lazy(() => import("./lib/CommandPalette.svelte"), false);
  const socialDialog = lazy(() => import("./lib/communication/SocialDialog.svelte"), false);
  const hub = lazy(() => import("./lib/communication/Hub.svelte"), false);
  const addServiceDialog = lazy(() => import("./lib/AddServiceDialog.svelte"));
  const tasksPage = lazy(() => import("./lib/Tasks.svelte"));
  const documentsPage = lazy(() => import("./lib/Documents.svelte"));
  const filesPage = lazy(() => import("./lib/files/CloudFiles.svelte"), false);
  const customizeDialog = lazy(() => import("./lib/CustomizeDialog.svelte"));
  const mailDialog = lazy(() => import("./lib/MailDialog.svelte"));
  const settingsPage = lazy(() => import("./lib/Settings.svelte"), false);
  const whatsNewDialog = lazy(() => import("./lib/WhatsNew.svelte"), false);
  const shortcutsDialog = lazy(() => import("./lib/ShortcutsDialog.svelte"));
  const diagnosticDialog = lazy(() => import("./lib/DiagnosticDialog.svelte"));
  import {
    EMPTY_ORGANIZER,
    EMPTY_SNAPSHOT,
    THEME_OPTIONS,
    api,
    errorMessage,
    isMuted,
    mediaPolicy,
    keepsUrl,
    supportsMailWatch,
    nextMode,
    serviceColor,
    usesModes,
    onCommand,
    onDownload,
    onMailReveal,
    onTalkReveal,
    onWaReveal,
    onShowFiles,
    notifyCloudAccounts,
    onMailSend,
    onOrganizer,
    onState,
    fresher,
    inSidebar,
    isMac,
    formatBytes,
    type ChatLink,
    type Contact,
    type Organizer,
    type TaskFields,
    type MenuItem,
    type Mode,
    type ServiceKind,
    type ServiceView,
    type Snapshot,
  } from "./lib/api";

  const store = {
    get(key: string) {
      try {
        return localStorage.getItem(key);
      } catch {
        return null;
      }
    },
    set(key: string, value: string) {
      try {
        localStorage.setItem(key, value);
      } catch {
        /* preferência local apenas */
      }
    },
    remove(key: string) {
      try {
        localStorage.removeItem(key);
      } catch {
        /* preferência local apenas */
      }
    },
  };

  type Toast = { text: string; deadline?: boolean; action?: { label: string; run: () => void } };

  import { provideWindowLock } from "./lib/communication/windowLock";
  let snap = $state<Snapshot>(EMPTY_SNAPSHOT);
  provideWindowLock(() => snap.locked);
  $effect(() => setLang(snap.lang));
  let ready = $state(false);
  let page = $state<"home" | "settings" | "tasks" | "documents" | "files">("home");
  /** Conta Nextcloud recém-adicionada que a tela Arquivos conecta (spec 51, R36). */
  let filesConnect = $state<string | null>(null);
  /** Contas Nextcloud (relê a lista da tela Arquivos quando mudam). */
  const cloudKey = $derived(
    snap.services
      .filter((s) => s.kind === "nextcloud")
      .map((s) => s.id)
      .join(","),
  );
  // Conta Nextcloud entrou ou saiu: a camada de Documentos (outra webview,
  // sem o estado) relê o cartão "Abrir do Nextcloud".
  let lastCloudKey: string | null = null;
  $effect(() => {
    const key = cloudKey;
    if (lastCloudKey !== null && key !== lastCloudKey) void notifyCloudAccounts().catch(() => {});
    lastCloudKey = key;
  });
  let org = $state<Organizer>(EMPTY_ORGANIZER);
  let panelOpen = $state(store.get("papeo.panel") === "open");
  // Relógio das tarefas ("Hoje", "Atrasada"): avança a cada 30 s.
  let now = $state(new Date());
  let collapsed = $state(store.get("papeo.sidebar") === "collapsed");
  const systemDark = window.matchMedia("(prefers-color-scheme: dark)");
  let systemIsDark = $state(systemDark.matches);
  // O tema fica nas configurações do app (o backend aplica na janela, e os
  // sites dos serviços seguem o claro/escuro dela).
  const appearance = $derived(snap.settings.appearance);
  const resolvedTheme = $derived(
    appearance === "system" ? (systemIsDark ? "dark" : "light") : appearance,
  );

  let addOpen = $state(false);
  let paletteOpen = $state(false);
  let hubOpen = $state<"mail" | "pending" | "new" | null>(null);
  let socialFor = $state("");
  const visibleServices = $derived(snap.services.filter((s) => s.inMode));
  const hubContext = $derived(JSON.stringify([snap.mode, visibleServices.map((s) => [fingerprint(s), s.reader, s.detached, s.talkGeneration])]));
  let hubFor = $state("");
  let dueCount = $state(0);
  const dueContext=$derived(ready&&!snap.locked?hubContext:"");
  $effect(()=>{
    const context=dueContext;
    dueCount=0;
    if(!context)return;
    return watchDeadlines(untrack(()=>$state.snapshot(visibleServices)),(total,wake)=>{
      if(!context||context!==dueContext)return;
      dueCount=total;
      if (wake && !snap.dndActive && !modalOpen && !snap.locked && !toast) showToast({
        deadline: true,
        text:t("Há pendências que chegaram ao prazo."),
        action:{label:t("Ver pendências"),run:()=>openHub("pending")},
      },8000);
    });
  });
  function openHub(first: "mail" | "pending" | "new" = "mail") {
    if (snap.locked) return;
    socialFor = "";
    hubFor = hubContext;
    hubOpen = first;
  }
  /** Paleta aberta pela busca global (Ctrl/Cmd+Shift+F, spec 47): modo "tudo". */
  let paletteEverything = $state(false);
  /** Pré-visualização do diagnóstico aberta pela paleta (spec 48). */
  let diagnosticOpen = $state(false);
  let shortcutsOpen = $state(false);
  let confirmRemove = $state<ServiceView | null>(null);
  let confirmClear = $state<ServiceView | null>(null);
  let customizing = $state<ServiceView | null>(null);
  /** Conta com o diálogo de avisos por IMAP aberto (pelo id: a situação
   *  da conexão chega ao vivo pelo estado). */
  let mailingId = $state<string | null>(null);
  // Servidor e usuário já informados ao adicionar a conta.
  let mailStart = $state<{ host: string; user: string } | null>(null);
  // Clique num aviso de e-mail de conta com o leitor: assunto a procurar.
  let mailReveal = $state<{ id: string; query: string; uid?: number | null; validity?: number | null; folder?: string | null; owner?: import("./lib/communication/records").AccountScope | null; n: number } | null>(null);
  let talkReveal = $state<{ id: string; token: string; message?: number | null; owner?: import("./lib/communication/records").AccountScope; n: number } | null>(null);
  let waReveal = $state<{ id: string; chat: string; message?: string | null; owner?: import("./lib/communication/records").AccountScope; n: number } | null>(null);
  const mailing = $derived(snap.services.find((s) => s.id === mailingId) ?? null);
  let restoring = $state<{
    path: string;
    services: string[];
    tasks?: number | null;
    notes?: number | null;
  } | null>(null);
  let menu = $state<{ service: ServiceView; x: number; y: number } | null>(null);
  let toast = $state<Toast | null>(null);
  // "O que mudou": da versão disponível ou da que acabou de ser instalada.
  // `notesEn`: as mesmas notas em inglês (spec 20), quando existem.
  let whatsNew = $state<{
    version: string;
    notes: string | null;
    notesEn: string | null;
    mode: "available" | "installed";
  } | null>(null);

  // Notas embutidas só carregam quando vão aparecer (spec 39).
  const loadNotes = () => import("./lib/bundledNotes").then((m) => m.bundledNotes);

  async function showNotes(mode: "available" | "installed") {
    if (mode === "available" && snap.update.state === "available") {
      whatsNew = { version: snap.update.version, notes: snap.update.notes ?? null, notesEn: snap.update.notesEn ?? null, mode };
    } else if (mode === "installed") {
      const v = snap.appVersion;
      try {
        const bundledNotes = await loadNotes();
        whatsNew = { version: v, notes: bundledNotes(v), notesEn: bundledNotes(v, "en"), mode };
      } catch (err) {
        showError(err);
      }
    }
  }
  let toastTimer: ReturnType<typeof setTimeout> | undefined;

  let content = $state<HTMLElement>();

  const active = $derived(snap.services.find((s) => s.id === snap.active) ?? null);

  // Tela dividida (specs 30 e 44): 2 ou 3 contas em colunas ou linhas. As
  // proporções arrastadas valem até o backend confirmar; o cálculo é o de
  // `Split::rects` no Rust (`splitLayout.ts`).
  const localStore = (() => {
    try {
      return localStorage;
    } catch {
      return null;
    }
  })();
  let layout = $state(loadLayout(localStore));
  let dragRatios = $state<number[] | null>(null);
  let contentWidth = $state(0);
  let contentHeight = $state(0);
  const splitLength = $derived(snap.split?.dir === "rows" ? contentHeight : contentWidth);
  // Recolhida (R12): calculado aqui também, para não esperar o backend.
  const splitCollapsed = $derived(
    !!snap.split && contentWidth > 0 && isCollapsed(snap.split.dir, snap.split.panes.length, splitLength),
  );
  type Pane = { parked?: boolean; service: ServiceView; x: number; y: number; width: number; height: number; single: boolean; hidden: boolean };
  const splitRatios = $derived(
    snap.split ? (dragRatios?.length === snap.split.panes.length - 1 ? dragRatios : snap.split.ratios) : [],
  );
  const splitPanes = $derived.by((): Pane[] | null => {
    const split = snap.split;
    if (!split) return null;
    const services = split.panes.map((id) => snap.services.find((s) => s.id === id));
    if (services.some((s) => !s)) return null;
    const n = services.length;
    const spans = paneSpans(split.dir, splitRatios, n, splitLength);
    return services.map((service, i) => {
      const { start, size } = spans[i];
      // Recolhida: só a em foco, na área toda; as outras continuam montadas.
      if (splitCollapsed) {
        const shown = service!.id === snap.active;
        return { service: service!, x: 0, y: 0, width: contentWidth, height: contentHeight, single: true, hidden: !shown };
      }
      return split.dir === "columns"
        ? { service: service!, x: start, y: 0, width: size, height: contentHeight, single: false, hidden: false }
        : { service: service!, x: 0, y: start, width: contentWidth, height: size, single: false, hidden: false };
    });
  });
  // Divisores entre os painéis vizinhos (R6).
  const dividers = $derived.by(() => {
    const split = snap.split;
    if (!split || !splitPanes || splitCollapsed) return [];
    const spans = paneSpans(split.dir, splitRatios, split.panes.length, splitLength);
    return spans.slice(0, -1).map((s, i) => ({ index: i, at: s.start + s.size, ratio: splitRatios[i] ?? 0.5 }));
  });
  // Uma conta só com o leitor: a mesma lista (um painel inteiro), para o
  // leitor não recomeçar ao abrir ou fechar a divisão.
  const panes = $derived(
    splitPanes ??
      (active?.reader
        ? [{ service: active, x: 0, y: 0, width: contentWidth, height: contentHeight, single: true, hidden: false }]
        : null),
  );

  // Como na janela destacada, o PIN e a troca de modo não desmontam uma
  // aba em edição. Conserve só esses leitores até a pessoa voltar à conta.
  // Retirar a conta ou substituir o login sempre descarta o painel antigo.
  let parked = $state.raw<string[]>([]);
  $effect.pre(() => {
    const previous = untrack(() => parked);
    const visible = snap.locked ? [] : (panes ?? []);
    const next = snap.services
      .filter((s) => s.mail && !s.detached && editingAccount(s.id, s)
        && !visible.some((p) => p.service.reader && p.service.id === s.id)
        && (snap.locked || !s.inMode || !s.reader || previous.includes(fingerprint(s))))
      .map(fingerprint);
    if (next.length !== previous.length || next.some((v, i) => v !== previous[i])) parked = next;
  });
  const mountedPanes = $derived.by((): Pane[] => {
    const live = snap.locked ? [] : (panes ?? []);
    if (!parked.length) return live;
    const result: Pane[] = live.filter((p) => !parked.includes(fingerprint(p.service)));
    for (const service of snap.services) {
      if (parked.includes(fingerprint(service))) {
        result.push({ service, x: 0, y: 0, width: 0, height: 0, hidden: true, single: true, parked: true });
      }
    }
    return result;
  });

  /** Põe a conta na divisão (lado ou painel), com as proporções guardadas da combinação que resulta (R7). */
  function placeAccount(service: ServiceView, side: SplitSide, pane?: number) {
    const split = snap.split;
    const inSplit = !!split?.panes.includes(service.id);
    const dir: SplitDir = !split || (inSplit && split.panes.length === 2 && pane === undefined) ? sideDir(side) : split.dir;
    const n = !split ? 2 : inSplit || pane !== undefined ? split.panes.length : split.panes.length + 1;
    const ratios = savedRatios(layout, dir, n);
    // Última orientação usada neste computador (R2).
    if (layout.dir !== dir) layout = { ...saveLayout(localStore, layout, dir, ratios) };
    run(api.splitPlace(service.id, side, ratios, pane));
  }
  const pickSide = (dir: SplitDir): SplitSide => (dir === "rows" ? "bottom" : "right");
  /** Troca lado a lado ↔ um sobre o outro (R4), com as proporções guardadas da nova combinação. */
  function toggleDir() {
    const split = snap.split;
    if (!split) return;
    const dir: SplitDir = split.dir === "columns" ? "rows" : "columns";
    const ratios = savedRatios(layout, dir, split.panes.length);
    layout = { ...saveLayout(localStore, layout, dir, ratios) };
    run(api.splitDir(dir, ratios));
  }

  // Escolher a conta do outro painel (botão da barra, menu da conta). Sem
  // divisão, a orientação também é escolhida aqui (a última vale de início).
  let splitPicker = $state<{ x: number; y: number } | null>(null);
  let pickDir = $state<SplitDir>("columns");
  function openPicker(x: number, y: number) {
    pickDir = snap.split?.dir ?? layout.dir;
    splitPicker = { x, y };
  }
  function pickerItems(): MenuItem[] {
    const split = snap.split;
    const others = snap.services.filter(
      (s) => s.inMode && !s.detached && s.id !== snap.active && !split?.panes.includes(s.id),
    );
    if (!others.length) return [{ label: t("Adicione outra conta para dividir a tela"), icon: UserPlus, run: openAdd }];
    const at = splitPicker;
    const reopen = (dir: SplitDir) => () => {
      pickDir = dir;
      splitPicker = at;
    };
    const orientation: MenuItem[] = split
      ? []
      : [
          { label: tk("Lado a lado"), icon: pickDir === "columns" ? Check : Columns2, run: reopen("columns") },
          { label: tk("Um sobre o outro"), icon: pickDir === "rows" ? Check : Rows2, run: reopen("rows") },
        ];
    return [
      ...orientation,
      ...others.map((s) => ({
        label: s.name,
        icon: pickDir === "rows" ? Rows2 : Columns2,
        run: () => placeAccount(s, pickSide(pickDir)),
      })),
    ];
  }
  async function splitWith(service: ServiceView, x: number, y: number) {
    if (snap.active !== service.id && !(await run(api.activate(service.id)))) return;
    openPicker(x, y);
  }

  // Conta arrastada da barra lateral: áreas de soltar por cima do conteúdo
  // (as webviews somem durante o arraste para a interface receber o soltar).
  // Sem divisão: os 4 lados; com 2 painéis: os 2 lados da orientação atual
  // (terceiro painel ou nova posição); com 3: um por painel (troca a conta).
  type Drop = { key: string; side: SplitSide | "here"; pane?: number; label: string };
  let draggingId = $state<string | null>(null);
  let dropKey = $state<string | null>(null);
  const SIDE_LABELS: Record<SplitSide | "here", string> = {
    left: tk("Abrir à esquerda"),
    right: tk("Abrir à direita"),
    top: tk("Abrir em cima"),
    bottom: tk("Abrir embaixo"),
    here: tk("Abrir aqui"),
  };
  const dropZones = $derived.by((): Drop[] => {
    if (!draggingId) return [];
    const dragged = snap.services.find((s) => s.id === draggingId);
    if (dragged?.detached) return [];
    const zone = (side: SplitSide | "here", pane?: number): Drop => ({
      key: pane === undefined ? side : `pane-${pane}`,
      side,
      pane,
      label: SIDE_LABELS[side],
    });
    const split = snap.split;
    if (split && split.panes.length >= 3) {
      const side: SplitSide = split.dir === "rows" ? "top" : "left";
      return split.panes.map((_, i) => ({ ...zone(side, i), label: SIDE_LABELS.here }));
    }
    if (split) return split.dir === "rows" ? [zone("top"), zone("bottom")] : [zone("left"), zone("right")];
    if (snap.active && draggingId !== snap.active) return [zone("left"), zone("right"), zone("top"), zone("bottom")];
    return [zone("here")];
  });
  const dropRows = $derived(!!snap.split && snap.split.dir === "rows");
  /** Área sob o cursor durante o arraste (pelo ponto: a barra lateral prende o ponteiro). */
  function zoneAt(x: number, y: number) {
    const el = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-drop-side]");
    return el?.dataset.dropKey ?? null;
  }
  function dropAccount(id: string, x: number, y: number) {
    const key = zoneAt(x, y);
    dropKey = null;
    const service = snap.services.find((s) => s.id === id);
    const zone = dropZones.find((z) => z.key === key);
    if (!zone || !service) return;
    if (zone.side === "here") run(api.activate(id));
    else placeAccount(service, zone.side, zone.pane);
  }

  /** Clique num painel com leitor do Papeo: ele fica em foco. */
  function focusPane(id: string) {
    if (snap.active !== id) run(api.activate(id));
  }

  /** Foco para o painel vizinho na direção do leiaute (R10). */
  function focusNeighbor(key: string): boolean {
    const split = snap.split;
    if (!split || !snap.active) return false;
    const back = split.dir === "columns" ? "ArrowLeft" : "ArrowUp";
    const fwd = split.dir === "columns" ? "ArrowRight" : "ArrowDown";
    if (key !== back && key !== fwd) return false;
    const i = split.panes.indexOf(snap.active);
    const next = split.panes[i + (key === fwd ? 1 : -1)];
    if (next) run(api.activate(next));
    return true;
  }

  // Memória somada dos painéis (R15), medida só enquanto há divisão: vai
  // na dica de "Fechar divisão" (abrir as Configurações fecha a divisão).
  const splitIds = $derived(snap.split?.panes ?? []);
  const splitting = $derived(splitIds.length > 0);
  $effect(() => (splitting ? watchMemory() : undefined));
  const splitMemory = $derived(
    splitting && home.memory
      ? t("Os {n} painéis usam {memoria}", {
          n: splitIds.length,
          memoria: formatBytes(splitIds.reduce((sum, id) => sum + (home.memory?.services[id] ?? 0), 0)),
        })
      : undefined,
  );

  // Aviso de memória com 3 painéis, uma vez cada vez que o terceiro abre (R15).
  let warnedThree = false;
  $effect(() => {
    const three = (snap.split?.panes.length ?? 0) >= 3;
    if (!three) warnedThree = false;
    else if (!warnedThree) {
      warnedThree = true;
      showToast({ text: t("Cada painel mantém a conta ativa e usa memória") }, 6000);
    }
  });

  let ratioFrame = 0;
  let dragSeq = 0;
  /** Guarda e confirma as proporções; fica a arrastada até o estado do backend trazer a mesma. */
  function commitRatios(ratios: number[]) {
    const split = snap.split;
    if (!split) return;
    const seq = ++dragSeq;
    dragRatios = ratios;
    layout = { ...saveLayout(localStore, layout, split.dir, ratios) };
    api
      .splitRatios(ratios)
      .then(() => api.getState())
      .then((s) => (snap = fresher(s, snap)))
      .catch(() => {})
      // Outro arraste já começou: o valor é dele.
      .finally(() => seq === dragSeq && (dragRatios = null));
  }
  function dragDivider(e: PointerEvent, index: number) {
    const split = snap.split;
    if (!content || !split || e.button !== 0) return;
    ++dragSeq;
    const handle = e.currentTarget as HTMLElement;
    handle.setPointerCapture(e.pointerId);
    const rows = split.dir === "rows";
    const n = split.panes.length;
    // Por dentro da moldura da conta (a mesma origem dos painéis).
    const r = content.getBoundingClientRect();
    const origin = rows ? r.top + content.clientTop : r.left + content.clientLeft;
    const length = rows ? content.clientHeight : content.clientWidth;
    const start = [...splitRatios];
    let moved = false;
    const move = (ev: PointerEvent) => {
      moved = true;
      dragRatios = dragRatio(split.dir, dragRatios ?? start, n, length, index, (rows ? ev.clientY : ev.clientX) - origin);
      if (ratioFrame) return;
      ratioFrame = requestAnimationFrame(() => {
        ratioFrame = 0;
        if (dragRatios) api.splitRatios(dragRatios).catch(() => {});
      });
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
      handle.removeEventListener("lostpointercapture", up);
      if (moved && dragRatios) commitRatios(dragRatios);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
    handle.addEventListener("lostpointercapture", up);
  }
  /** Teclado no divisor (R8, R9): setas no eixo 2% (10% com Shift), Home/End, Enter divide igual. */
  function dividerKey(e: KeyboardEvent, index: number) {
    const split = snap.split;
    if (!split) return;
    const n = split.panes.length;
    const rows = split.dir === "rows";
    const back = rows ? "ArrowUp" : "ArrowLeft";
    const fwd = rows ? "ArrowDown" : "ArrowRight";
    let next: number[] | null = null;
    if ((e.key === back || e.key === fwd) && !e.ctrlKey && !e.metaKey && !e.altKey) {
      const step = e.shiftKey ? 0.1 : 0.02;
      next = nudgeRatio(split.dir, splitRatios, n, splitLength, index, e.key === fwd ? step : -step);
    } else if (e.key === "Home" || e.key === "End") {
      next = edgeRatio(split.dir, splitRatios, n, splitLength, index, e.key === "End");
    } else if (e.key === "Enter") {
      next = evenNeighbors(split.dir, splitRatios, n, splitLength, index);
    }
    if (!next) return;
    e.preventDefault();
    commitRatios(next);
  }
  function evenDivider(index: number) {
    const split = snap.split;
    if (split) commitRatios(evenNeighbors(split.dir, splitRatios, split.panes.length, splitLength, index));
  }
  // Outra conta do mesmo serviço: o risco de responder pela conta errada.
  const twin = $derived(
    !!active && snap.services.some((s) => s.id !== active.id && s.kind === active.kind),
  );
  // Moldura na cor da conta em volta do site aberto.
  const frame = $derived(
    active && snap.settings.accountFrame && (active.color || active.context || twin)
      ? serviceColor(active)
      : null,
  );
  // Aviso único de que a verificação de atualizações consulta o GitHub;
  // até a resposta, nada é consultado automaticamente.
  const updateNotice = $derived(ready && !snap.locked && !snap.settings.updates.noticeSeen);
  // Para quem já usava o Papeo: uma vez só, a pergunta da instalação
  // sozinha (spec 10, R9), depois do "o que mudou" e sem nada mais aberto.
  const autoAsk = $derived(
    ready &&
      !snap.locked &&
      snap.settings.updates.noticeSeen &&
      snap.settings.updates.check &&
      !snap.settings.updates.autoAsked,
  );
  const autoAskOpen = $derived(autoAsk && !whatsNew);
  const modalOpen = $derived(
    addOpen ||
      paletteOpen ||
      !!hubOpen || !!socialFor ||
      diagnosticOpen ||
      shortcutsOpen ||
      !!confirmRemove ||
      !!confirmClear ||
      !!customizing ||
      !!mailing ||
      !!restoring ||
      (!!whatsNew && !snap.locked) ||
      updateNotice ||
      autoAskOpen,
  );

  $effect(() => {
    // Ao bloquear, fecha tudo o que estava aberto por cima.
    if (locked) {
      menu = null;
      addOpen = paletteOpen = diagnosticOpen = shortcutsOpen = false;
      hubOpen = null;
      socialFor = "";
      confirmRemove = confirmClear = customizing = null;
      mailingId = null;
      restoring = null;
      toast = null;
    }
  });

  $effect(() => {
    document.documentElement.dataset.theme = resolvedTheme;
  });

  // Tarefas e anotações só com o app desbloqueado; busca só quando o
  // bloqueio muda (o estado chega a todo momento).
  const locked = $derived(snap.locked);
  $effect(() => {
    // Senha de PDF digitada e não confirmada some ao bloquear (spec 46 R24).
    if (locked) untrack(() => passwordAsk.clear(true));
    if (!ready) return;
    if (locked) org = EMPTY_ORGANIZER;
    else api.getOrganizer().then((o) => (org = o)).catch(showError);
  });

  // Com a barra recolhida, o menu de contexto não cabe à esquerda da
  // webview do serviço, que é nativa e ficaria por cima dele.
  const menuCovers = $derived(!!menu && collapsed);
  /** A lista das chamadas do WhatsApp que tocam, aberta (spec 53). */
  let callsCover = $state(false);
  /** A faixa de chamada está à vista: ela fica onde os avisos aparecem, e
   * por isso é ela quem os mostra (spec 53, R19). */
  let callsShowing = $state(false);
  const overlay = $derived(modalOpen || menuCovers || !!splitPicker || !!draggingId || callsCover);

  $effect(() => {
    // A webview do serviço fica por cima da interface; some enquanto há um modal aberto.
    if (ready) api.setOverlay(overlay).catch(() => {});
  });

  function showToast(next: Toast, ms = 5000) {
    toast = next;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toast = null), ms);
  }

  const showError = (err: unknown) => showToast({ text: errorMessage(err) });
  /** Ligação de voz pelo leitor do WhatsApp (spec 53). */
  async function waCall(id: string, chat: string) {
    try {
      await startCall(id, chat);
    } catch (e) {
      // Sem texto próprio: uma chamada por vez (R11).
      showToast({ text: callErrorText(e) ?? t("Já há uma chamada em andamento.") }, 8000);
    }
  }

  // Configuração que não grava no lugar: avisa uma vez por abertura, com a
  // janela à vista (aberta escondida no início do sistema, espera aparecer).
  let provisionalShown = false;
  let pageVisible = $state(document.visibilityState === "visible");
  $effect(() => {
    const onVisibility = () => (pageVisible = document.visibilityState === "visible");
    document.addEventListener("visibilitychange", onVisibility);
    return () => document.removeEventListener("visibilitychange", onVisibility);
  });
  $effect(() => {
    if (!ready || !pageVisible || snap.locked || !snap.configProvisional || provisionalShown) return;
    provisionalShown = true;
    showToast(
      {
        text: t(
          "O Papeo não pôde gravar a configuração no lugar de sempre (arquivo de uma versão mais nova, em uso ou com itens ilegíveis). O que você mudar agora não fica salvo. Atualize o Papeo; se continuar, confira o services.json na pasta de configuração.",
        ),
      },
      15000,
    );
  });

  /** Executa a ação; `false` se falhou (o erro já apareceu). */
  async function run(action: Promise<Snapshot | void>): Promise<boolean> {
    try {
      const next = await action;
      if (next) snap = fresher(next, snap);
      return true;
    } catch (err) {
      showError(err);
      return false;
    }
  }

  function changeMode(mode: Mode) {
    run(api.setMode(mode));
  }

  // Ao mudar de modo, a conta aberta que ficou de fora fecha (volta ao Início).
  let lastMode: Mode | null = null;
  $effect(() => {
    const mode = snap.mode;
    if (socialFor && (!active || !active.inMode || fingerprint(active) !== socialFor)) socialFor = "";
    if (hubOpen && hubFor !== hubContext) hubOpen = null;
    if (lastMode !== null && mode !== lastMode && active && !active.inMode) select(null);
    lastMode = mode;
  });

  const select = (id: string | null) => {
    paletteOpen = false;
    if (id === null) page = "home";
    run(api.activate(id));
  };

  /** Abre a conta e procura a conversa na busca do próprio WhatsApp/Telegram. */
  function openChat(serviceId: string, query: string, exact: boolean) {
    paletteOpen = false;
    run(api.openChat(serviceId, query, exact));
  }

  function openTasks() {
    paletteOpen = false;
    page = "tasks";
    if (snap.active !== null) run(api.activate(null));
  }

  // Tela Documentos sem conta aberta: o backend põe por cima a camada que
  // aceita soltar arquivos (a interface não tem o soltar nativo).
  const docsOpen = $derived(page === "documents" && !active);
  $effect(() => {
    if (ready) api.docsView(docsOpen, resolvedTheme).catch(() => {});
  });

  function openDocuments() {
    paletteOpen = false;
    page = "documents";
    if (snap.active !== null) run(api.activate(null));
  }

  /** Tela Arquivos do Nextcloud (spec 51, R2); `connect`: conta que já
   *  começa a conectar (R36). */
  function openFiles(connect: string | null = null) {
    paletteOpen = false;
    filesConnect = connect;
    page = "files";
    if (snap.active !== null) run(api.activate(null));
  }

  function togglePanel() {
    panelOpen = !panelOpen;
    store.set("papeo.panel", panelOpen ? "open" : "closed");
  }

  let panel = $state<ContactPanel>();

  /** Grava a anotação em edição antes de bloquear (bloqueado, não grava). */
  async function lockApp() {
    await panel?.flush();
    run(api.lockNow());
  }

  async function orgRun(action: Promise<Organizer>) {
    try {
      org = await action;
    } catch (err) {
      showError(err);
      throw err;
    }
  }

  const quiet = (p: Promise<void>) => p.catch(() => {});

  /** Ações das listas de tarefas (Início, página Tarefas, painel). */
  const taskActions: TaskActions = {
    done: (task, done) => quiet(orgRun(api.setTaskDone(task.id, done, task))),
    snooze: (id, until) => quiet(orgRun(api.snoozeTask(id, until))),
    remove: (id) => {
      quiet(orgRun(api.deleteTask(id)));
    },
    edit: (id, fields) => orgRun(api.saveTask(id, fields)),
    open: (contact: Contact) => {
      if (!snap.services.some((s) => s.id === contact.serviceId)) return;
      if (!panelOpen) togglePanel();
      if (contact.chat) openChat(contact.serviceId, contact.chat, true);
      else select(contact.serviceId);
    },
  };

  async function createTask(fields: TaskFields) {
    await orgRun(api.saveTask(null, fields));
    if (!fields.link && !fields.contactId && active) {
      showToast({ text: t("Tarefa criada sem conversa: está em Tarefas.") });
    }
  }

  const replyLater = (serviceId: string, chat: string, at: number) =>
    orgRun(api.replyLater(serviceId, chat, at));

  const saveNote = (link: ChatLink, note: string) => orgRun(api.saveNote({ link }, note));

  const todayTasks = $derived(
    org.tasks.filter((t) => {
      const g = groupOf(t, now);
      return g === "overdue" || g === "today";
    }),
  );

  /** Opção das Configurações a mostrar (vinda da busca); objeto novo a cada pedido. */
  let settingsTarget = $state<SettingsTarget | null>(null);

  function openSettings(target?: SettingsTarget) {
    settingsTarget = target ?? null;
    paletteOpen = false;
    page = "settings";
    if (snap.active !== null) run(api.activate(null));
  }

  // Durante o redimensionamento chegam vários avisos por quadro: envia no
  // máximo um por quadro e só quando a área mudou.
  let areaFrame = 0;
  let lastArea = "";
  function reportArea() {
    if (areaFrame) return;
    areaFrame = requestAnimationFrame(() => {
      areaFrame = 0;
      if (!content) return;
      // Sem a borda (moldura da conta): a webview fica por dentro dela.
      const r = content.getBoundingClientRect();
      const area = {
        x: r.left + content.clientLeft,
        y: r.top + content.clientTop,
        width: content.clientWidth,
        height: content.clientHeight,
      };
      const key = JSON.stringify(area);
      if (key === lastArea) return;
      lastArea = key;
      api.setContentArea(area).catch(() => (lastArea = ""));
    });
  }

  /** Botão da barra superior: Sistema → Claro → Escuro → OLED → Sistema. */
  function cycleTheme() {
    const i = THEME_OPTIONS.findIndex((o) => o.value === appearance);
    run(api.setAppearance(THEME_OPTIONS[(i + 1) % THEME_OPTIONS.length].value));
  }

  function toggleSidebar() {
    collapsed = !collapsed;
    store.set("papeo.sidebar", collapsed ? "collapsed" : "expanded");
  }

  async function addService(
    kind: ServiceKind,
    name: string,
    url: string,
    reader: boolean,
    mail?: { host: string; user: string },
    files = false,
  ) {
    // Erros sobem para o diálogo, que os mostra no próprio formulário.
    snap = fresher(await api.addService(kind, name || undefined, url || undefined, reader), snap);
    addOpen = false;
    // Nextcloud pelo site com "Também usar meus arquivos": a tela Arquivos
    // abre e já pede a aprovação no navegador (spec 51, R36).
    if (files && kind === "nextcloud" && !reader && snap.active) {
      openFiles(snap.active);
      return;
    }
    // E-mail no leitor do Papeo: já pede o IMAP (sem carregar o site).
    if (reader && supportsMailWatch(kind) && snap.active) {
      mailStart = mail ?? null;
      mailingId = snap.active;
    }
  }

  function zoom(change: { zoom?: number; delta?: number }) {
    if (active) run(api.setZoom(active.id, change));
  }

  function menuItems(service: ServiceView): MenuItem[] {
    // Onde o menu abriu (a escolha da outra metade abre no mesmo lugar).
    const at = menu;
    const index = snap.services.findIndex((s) => s.id === service.id);
    // Vizinhos visíveis na barra (contas fora do modo ficam ocultas).
    const shown = (s: ServiceView) => inSidebar(snap, s);
    const above = snap.services.map((s, i) => (i < index && shown(s) ? i : -1)).reduce((a, b) => Math.max(a, b), -1);
    const below = snap.services.findIndex((s, i) => i > index && shown(s));
    const items: MenuItem[] = [
      { label: t("Recarregar"), icon: RotateCw, run: () => run(api.reload(service.id)) },
      { label: t("Hibernar agora"), icon: Snowflake, run: () => run(api.hibernate(service.id)) },
    ];
    if (isMuted(service)) {
      items.push({
        label: t("Reativar notificações"),
        icon: Bell,
        run: () => run(api.setNotifications(service.id, true)),
      });
    } else {
      items.push(
        { label: t("Silenciar por 1 hora"), icon: BellOff, run: () => run(api.muteService(service.id, 60)) },
        { label: t("Silenciar por 8 horas"), icon: BellOff, run: () => run(api.muteService(service.id, 480)) },
        {
          label: t("Silenciar sempre"),
          icon: BellOff,
          run: () => run(api.setNotifications(service.id, false)),
        },
      );
    }
    if (above >= 0) {
      items.push({ label: t("Mover para cima"), icon: ArrowUp, run: () => run(api.moveService(service.id, above)) });
    }
    if (below >= 0) {
      items.push({
        label: t("Mover para baixo"),
        icon: ArrowDown,
        run: () => run(api.moveService(service.id, below)),
      });
    }
    items.push(
      {
        label: t("Adicionar outra conta"),
        icon: UserPlus,
        // Outra conta do mesmo jeito que esta: pelo site ou pelo leitor.
        run: () =>
          run(api.addService(service.kind, undefined, keepsUrl(service.kind) ? service.url : undefined, !!service.mail || (!!service.talk && !service.talk.site))),
      },
      ...(snap.split?.panes.includes(service.id) || service.detached || (snap.split?.panes.length ?? 0) >= 3
        ? []
        : snap.active && snap.active !== service.id
          ? [
              {
                label: t("Abrir em tela dividida"),
                icon: (snap.split?.dir ?? layout.dir) === "rows" ? Rows2 : Columns2,
                run: () => placeAccount(service, pickSide(snap.split?.dir ?? layout.dir)),
              },
            ]
          : [
              {
                label: t("Dividir a tela com…"),
                icon: Columns2,
                run: () => void splitWith(service, at?.x ?? 120, at?.y ?? 120),
              },
            ]),
      service.detached
        ? { label: t("Voltar para a janela principal"), icon: AppWindow, run: () => run(api.attachService(service.id)) }
        : { label: t("Abrir em janela separada"), icon: AppWindow, run: () => run(api.detachService(service.id)) },
      { label: t("Personalizar…"), icon: Palette, run: () => (customizing = service) },
      ...(supportsMailWatch(service.kind)
        ? [{ label: t("E-mail por IMAP…"), icon: MailCheck, run: () => (mailingId = service.id) }]
        : []),
      { label: t("Sair e apagar dados…"), icon: LogOut, danger: true, run: () => (confirmClear = service) },
      { label: t("Remover…"), icon: Trash2, danger: true, run: () => (confirmRemove = service) },
    );
    return items;
  }

  function restoreMessage(backup: { services: string[]; tasks?: number | null; notes?: number | null }) {
    const servicos = backup.services.join(", ") || t("nenhum serviço");
    if (backup.tasks == null) {
      return t(
        "Os serviços atuais serão substituídos por: {servicos}. As tarefas atuais continuam (este backup não tem tarefas). Logins que já existem neste computador continuam; os outros pedem login de novo.",
        { servicos },
      );
    }
    const notes = backup.notes ?? 0;
    return t(
      "Os serviços atuais serão substituídos por: {servicos}. Tarefas e anotações também: {tarefas} e {anotacoes}. Logins que já existem neste computador continuam; os outros pedem login de novo.",
      {
        servicos,
        tarefas:
          backup.tasks === 1
            ? t("{n} tarefa aberta", { n: backup.tasks })
            : t("{n} tarefas abertas", { n: backup.tasks }),
        anotacoes:
          notes === 1 ? t("{n} anotação", { n: notes }) : t("{n} anotações", { n: notes }),
      },
    );
  }

  function openAdd() {
    paletteOpen = false;
    addOpen = true;
  }

  // Diálogo aberto por uma tela (Configurações, por exemplo) fora das
  // variáveis acima: atalhos e comandos também esperam ele fechar.
  const dialogOpen = () => !!document.querySelector("dialog[open]");

  function handleCommand(cmd: string) {
    if (modalOpen || snap.locked || dialogOpen()) return;
    if (cmd === "search") {
      paletteEverything = false;
      paletteOpen = true;
    } else if (cmd === "search-all") {
      paletteEverything = true;
      paletteOpen = true;
    }
    else if (cmd === "settings") openSettings();
    else if (cmd === "tasks") openTasks();
    else if (cmd === "panel") {
      if (active) togglePanel();
      else openTasks();
    }
    else if (cmd.startsWith("mail-setup:")) {
      const id = cmd.slice("mail-setup:".length);
      if (snap.services.some((s) => s.id === id)) mailingId = id;
    }
    else if (cmd === "zoom:in") zoom({ delta: 0.1 });
    else if (cmd === "zoom:out") zoom({ delta: -0.1 });
    else if (cmd === "zoom:reset") zoom({ zoom: 1 });
  }

  function keydown(e: KeyboardEvent) {
    // Foco entre os painéis da tela dividida (spec 44, R10): ⌘⌥ + seta no
    // macOS, Ctrl+Alt + seta no Windows (com Shift também, se o driver de
    // vídeo usar Ctrl+Alt+seta para girar a tela).
    if (e.altKey && (isMac ? e.metaKey : e.ctrlKey) && e.key.startsWith("Arrow")) {
      if (!modalOpen && !snap.locked && focusNeighbor(e.key)) e.preventDefault();
      return;
    }
    const mod = e.metaKey || e.ctrlKey;
    if (!mod || e.altKey || modalOpen || snap.locked || dialogOpen()) return;
    const key = e.key.toLowerCase();
    const commands: Record<string, string> = {
      k: "search",
      ",": "settings",
      "=": "zoom:in",
      "+": "zoom:in",
      "-": "zoom:out",
    };
    if (e.shiftKey && key === "f") {
      e.preventDefault();
      handleCommand("search-all");
    } else if (e.shiftKey && key === "n") {
      e.preventDefault();
      handleCommand("panel");
    } else if (e.shiftKey && (e.code === "Digit0" || key === ")")) {
      e.preventDefault();
      handleCommand("zoom:reset");
    } else if (commands[key]) {
      e.preventDefault();
      handleCommand(commands[key]);
    } else if (key === "n") {
      e.preventDefault();
      openAdd();
    } else if (key === "l" && snap.settings.lock.enabled) {
      e.preventDefault();
      lockApp();
    } else if (e.shiftKey && key === "m" && usesModes(snap)) {
      e.preventDefault();
      changeMode(nextMode(snap.mode));
    } else if (/^[0-9]$/.test(key)) {
      e.preventDefault();
      const n = Number(key);
      // Mesma numeração da barra lateral: só as contas do modo atual.
      const inMode = snap.services.filter((s) => s.inMode);
      if (n === 0) select(null);
      else if (inMode[n - 1]) select(inMode[n - 1].id);
    }
  }

  onMount(() => {
    // Diálogo que não carregou: fecha (senão a webview fica escondida sem
    // nada para fechar) e mostra o erro. Abrir de novo tenta outra vez.
    onLazyError((err) => {
      paletteOpen = false;
      hubOpen = null;
      socialFor = "";
      addOpen = false;
      diagnosticOpen = false;
      shortcutsOpen = false;
      customizing = null;
      mailingId = null;
      mailStart = null;
      whatsNew = null;
      showError(err);
    });
    preloadWhenIdle();
    const unlisten = [
      onState(() => snap, (s) => (snap = fresher(s, snap))),
      onOrganizer((o) => {
        if (!snap.locked) org = o;
      }),
      onCommand(handleCommand),
      // Conta em janela separada: o leitor de lá cuida (aqui ficaria velho).
      onMailReveal((r) => {
        if (!snap.services.find((s) => s.id === r.id)?.detached) mailReveal = { ...r, n: (mailReveal?.n ?? 0) + 1 };
      }),
      // "Abrir do Nextcloud" em Documentos (também da camada `docs-*`).
      onShowFiles(() => {
        if (!snap.locked) openFiles();
      }),
      onTalkReveal((r) => {
        if (!snap.services.find((s) => s.id === r.id)?.detached) talkReveal = { ...r, n: (talkReveal?.n ?? 0) + 1 };
      }),
      onWaReveal((r) => {
        if (!snap.services.find((s) => s.id === r.id)?.detached) waReveal = { ...r, n: (waReveal?.n ?? 0) + 1 };
      }),
      // Envio em espera que falhou: o e-mail fica guardado e volta ao editor
      // quando o leitor da conta estiver livre (aviso mesmo se ele já estiver
      // escrevendo outra mensagem).
      onMailSend((o) => {
        if (!o.error || snap.locked) return;
        const account = snap.services.find((x) => x.id === o.id);
        const here = active?.id === o.id && active.reader;
        showToast(
          {
            text: account
              ? t("Não deu para enviar o e-mail ({conta}). Ele volta ao editor da conta.", { conta: account.name })
              : t("Não deu para enviar o e-mail. Ele volta ao editor da conta."),
            action: account && !here ? { label: t("Abrir"), run: () => run(api.activate(o.id)) } : undefined,
          },
          8000,
        );
      }),
      onDownload((d) =>
        !snap.locked &&
        showToast(
          d.success
            ? {
                text: t("Download concluído: {nome}", { nome: d.fileName }),
                action: { label: t("Mostrar na pasta"), run: () => run(api.revealDownload(d.id)) },
              }
            : { text: t("Download falhou: {nome}", { nome: d.fileName }) },
          8000,
        ),
      ),
    ];
    api
      .getState()
      .then((s) => {
        snap = fresher(s, snap);
        ready = true;
        // Versões antigas guardavam o tema só na interface: leva para o app.
        const legacy = store.get("papeo.theme");
        if ((legacy === "light" || legacy === "dark") && s.settings.appearance === "system") {
          run(api.setAppearance(legacy));
        }
        store.remove("papeo.theme");
        // Primeira abertura depois de atualizar: mostra o que mudou (uma vez
        // por versão). Instalação nova não mostra: ainda não viu o aviso das
        // atualizações.
        if (s.appVersion && store.get("papeo.notesSeen") !== s.appVersion) {
          const version = s.appVersion;
          store.set("papeo.notesSeen", version);
          if (s.settings.updates.noticeSeen) {
            loadNotes()
              .then((bundledNotes) => {
                const notes = bundledNotes(version);
                if (notes) whatsNew = { version, notes, notesEn: bundledNotes(version, "en"), mode: "installed" };
              })
              .catch(showError);
          }
        }
      })
      .catch(showError);

    const onScheme = (e: MediaQueryListEvent) => (systemIsDark = e.matches);
    systemDark.addEventListener("change", onScheme);

    const clock = setInterval(() => (now = minuteTick(now)), 30_000);
    const observer = new ResizeObserver(reportArea);
    if (content) observer.observe(content);
    window.addEventListener("resize", reportArea);

    return () => {
      unlisten.forEach((p) => p.then((off) => off()));
      systemDark.removeEventListener("change", onScheme);
      observer.disconnect();
      clearInterval(clock);
      cancelAnimationFrame(areaFrame);
      window.removeEventListener("resize", reportArea);
    };
  });
</script>

<svelte:window onkeydown={keydown} />

<!-- Bloqueado: nada atrás da tela de desbloqueio recebe foco ou cliques. -->
<div class="shell" inert={snap.locked}>
  <Sidebar
    {snap}
    {collapsed}
    {page}
    onselect={select}
    onadd={openAdd}
    onsettings={() => openSettings()}
    onmenu={(service, x, y) => (menu = { service, x, y })}
    onmove={(id, to) => run(api.moveService(id, to))}
    ondragaccount={(id) => {
      draggingId = id;
      if (!id) dropKey = null;
    }}
    ondragpoint={(x, y) => (dropKey = zoneAt(x, y))}
    ondropaccount={dropAccount}
    onupdate={() => run(api.installUpdate())}
    onnotes={() => showNotes("available")}
    ontasks={openTasks}
    ondocuments={openDocuments}
    onfiles={() => openFiles()}
    onmode={changeMode}
    onautomode={() => run(api.setModeSchedule(snap.settings.mode, snap.settings.workHours))}
  />

  <main class="main">
    <Topbar
      {active}
      {appearance}
      lockable={snap.settings.lock.enabled && snap.lockAvailable}
      onlock={lockApp}
      ontogglesidebar={toggleSidebar}
      onsearch={() => handleCommand("search")}
      {dueCount}
      onhub={visibleServices.length ? () => openHub(dueCount?"pending":"mail") : undefined}
      onsocial={active?.inMode && destination(active) && !active.detached ? () => { if (active) socialFor = fingerprint(active); } : undefined}
      ontheme={cycleTheme}
      onreload={() => active && run(api.reload(active.id))}
      onhibernate={() => active && run(api.hibernate(active.id))}
      onsite={(site) => active && run(api.mailShowSite(active.id, site))}
      onzoom={zoom}
      {panelOpen}
      onpanel={togglePanel}
      extra={!active && page === "home" && snap.services.length ? homeStats : undefined}
      {twin}
      diagnostics={snap.settings.diagnostics}
      ondiagnostics={() => openSettings({ tab: "sistema", label: "Modo de diagnóstico" })}
      onunsplit={snap.split ? () => run(api.splitClose()) : undefined}
      onsplit={active && !active.detached && (snap.split?.panes.length ?? 0) < 3 ? openPicker : undefined}
      splitDir={snap.split?.panes.length === 2 ? snap.split.dir : undefined}
      onsplitdir={toggleDir}
      splitCollapsed={splitCollapsed}
      {splitMemory}
      ondetach={active ? () => active && run(api.detachService(active.id)) : undefined}
    />
    {#snippet homeStats()}
      <HomeStats {snap} {run} onopen={select} />
    {/snippet}
    <div class="body">
    <section
      class="content"
      class:framed={!!frame}
      style:--frame={frame}
      bind:this={content}
      bind:clientWidth={contentWidth}
      bind:clientHeight={contentHeight}
      aria-live="polite"
    >
      {#if dropZones.length}
        <div class="dropzones" class:rows={dropRows} class:cross={dropZones.length === 4}>
          {#each dropZones as zone (zone.key)}
            <div
              class="dropzone"
              class:over={dropKey === zone.key}
              role="region"
              data-drop-side={zone.side}
              data-drop-key={zone.key}
              aria-label={t(zone.label)}
            >
              <span>
                {#if zone.side === "top" || zone.side === "bottom"}<Rows2 size={20} />{:else}<Columns2 size={20} />{/if}
                {t(zone.label)}
              </span>
            </div>
          {/each}
        </div>
      {/if}
      {#snippet reader(service: ServiceView, focused: boolean, paused: boolean)}
        {#key fingerprint(service) + "|" + (service.talkGeneration ?? "")}
        <!-- Zoom da conta também no leitor (letras e tudo, como no site). -->
        <div class="reader-zoom" style:zoom={service.zoom}>
        {#if readerKind(service.kind) === "talk"}
        <talkReader.component
          {service}
          reveal={talkReveal?.id === service.id ? talkReveal : null}
          onsite={() => run(api.mailShowSite(service.id, true))}
          ontoast={(text, action) => showToast({ text, action }, action ? 8000 : 4000)}
        />
        {:else if readerKind(service.kind) === "whatsapp"}
        <whatsappReader.component
          {service}
          reveal={waReveal?.id === service.id ? waReveal : null}
          onsite={() => run(api.mailShowSite(service.id, true))}
          oncall={(chat: string) => void waCall(service.id, chat)}
          ontoast={(text, action) => showToast({ text, action }, action ? 8000 : 4000)}
        />
        {:else}
        <mailReader.component
          {service}
          {paused}
          {focused}
          reveal={mailReveal?.id === service.id ? mailReveal : null}
          undoSecs={snap.settings.mailUndoSecs}
          composeMode={snap.settings.mailCompose}
          mailThreads={snap.settings.mailThreads}
          mailOffline={snap.settings.mailOffline}
          autostart={snap.autostart}
          onthreads={(on: boolean) => void run(api.setPreferences({ mailThreads: on }))}
          onsite={() => run(api.mailShowSite(service.id, true))}
          onconfigure={() => (mailingId = service.id)}
          ontoast={(text, action) => showToast({ text, action }, action ? 8000 : 4000)}
        />
        {/if}
        </div>
        {/key}
      {/snippet}
        <!-- Tela dividida: o site de cada metade fica por cima (webview);
             a faixa do alto marca a em foco. Sem divisão, uma metade só. -->
        {#each mountedPanes as pane (pane.service.id)}
          {@const focused = !pane.hidden && pane.service.id === snap.active}
          <div
            inert={pane.hidden}
            class="pane"
            class:single={pane.single}
            class:gone={pane.hidden}
            class:focused
            style:left={pane.single ? undefined : `${pane.x}px`}
            style:top={pane.single ? undefined : `${pane.y}px`}
            style:width={pane.single ? undefined : `${pane.width}px`}
            style:height={pane.single ? undefined : `${pane.height}px`}
            onpointerdown={() => !pane.single && focusPane(pane.service.id)}
            role="group"
            aria-label={pane.service.name}
          >
            <div class="pane-body">
              {#if pane.service.reader || pane.parked}
                {@render reader(pane.service, focused, !!pane.parked)}
              {:else}
                <div class="placeholder">
                  {#if menuCovers || modalOpen}
                    {t("{nome} oculto enquanto o menu está aberto.", { nome: pane.service.name })}
                  {:else}
                    {t("Carregando {nome}…", { nome: pane.service.name })}
                  {/if}
                </div>
              {/if}
            </div>
          </div>
        {/each}
      {#if panes && !snap.locked}
        {#each dividers as d (d.index)}
          {@const rows = snap.split?.dir === "rows"}
          <!-- Divisor focável é um controle (ARIA "separator" com valor); o Svelte o trata como estático. -->
          <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
          <div
            class="divider"
            class:rows
            style:left={rows ? undefined : `${d.at}px`}
            style:top={rows ? `${d.at}px` : undefined}
            style:width={rows ? undefined : `${SPLIT_GAP}px`}
            style:height={rows ? `${SPLIT_GAP}px` : undefined}
            role="separator"
            tabindex="0"
            aria-orientation={rows ? "horizontal" : "vertical"}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(d.ratio * 100)}
            aria-label={t("Divisor da tela dividida")}
            title={t("Arraste, use as setas ou dê duplo clique para dividir igual")}
            onpointerdown={(e) => dragDivider(e, d.index)}
            ondblclick={() => evenDivider(d.index)}
            onkeydown={(e) => dividerKey(e, d.index)}
          ></div>
        {/each}
      {:else if active}
        <div class="placeholder">
          {#if menuCovers && !modalOpen}
            {t("{nome} oculto enquanto o menu está aberto.", { nome: active.name })}
          {:else if modalOpen}
            {t("{nome} oculto enquanto a janela de diálogo está aberta.", { nome: active.name })}
          {:else}
            {t("Carregando {nome}…", { nome: active.name })}
          {/if}
        </div>
      {:else if page === "settings"}
        <settingsPage.component
          {snap}
          {run}
          onrestore={(path, preview) => (restoring = { path, ...preview })}
          onnotes={showNotes}
          target={settingsTarget}
        />
      {:else if page === "tasks"}
        <tasksPage.component {org} services={snap.services} actions={taskActions} {now} oncreate={createTask} />
      {:else if page === "documents"}
        <documentsPage.component />
      {:else if page === "files"}
        <filesPage.component accountsKey={cloudKey} connect={filesConnect} onstarted={() => (filesConnect = null)} onadd={openAdd} />
      {:else}
        <Home
          onhub={() => openHub()}
          {snap}
          {run}
          onadd={openAdd}
          onopen={select}
          onremove={(service) => (confirmRemove = service)}
          oncustomize={(service) => (customizing = service)}
          onchat={(id, chat) => openChat(id, chat, true)}
          today={todayTasks.length ? todayCard : undefined}
          oncreatetask={createTask}
          clock={now}
          onlater={replyLater}
        />
      {/if}
    </section>
    {#if active && panelOpen && !snap.locked}
      <ContactPanel
        bind:this={panel}
        service={active}
        {org}
        actions={taskActions}
        {now}
        oncreate={createTask}
        onnote={saveNote}
        onclose={togglePanel}
      />
    {/if}
    </div>
    {#snippet todayCard()}
      <section class="card today" aria-labelledby="today-title">
        <div class="today-head">
          <h2 id="today-title"><CalendarClock size={18} /> {t("Para hoje")}</h2>
          <button class="link-btn" onclick={openTasks}>{t("Ver todas")}</button>
        </div>
        <TaskList
          tasks={todayTasks.slice(0, 5)}
          {org}
          services={snap.services}
          actions={taskActions}
          {now}
        />
      </section>
    {/snippet}
  </main>
</div>

{#if splitPicker}
  <ContextMenu
    x={splitPicker.x}
    y={splitPicker.y}
    maxX={window.innerWidth}
    items={pickerItems()}
    onclose={() => (splitPicker = null)}
  />
{/if}

{#if menu}
  <ContextMenu
    x={menu.x}
    y={menu.y}
    maxX={collapsed ? 260 : Math.max(260, content?.getBoundingClientRect().left ?? 260)}
    items={menuItems(menu.service)}
    onclose={() => (menu = null)}
  />
{/if}

{#if !snap.locked && socialFor && active?.inMode && fingerprint(active) === socialFor}
  <socialDialog.component service={active} onclose={() => (socialFor = "")} onfollow={() => openHub("new")} />
{/if}
{#if !snap.locked && hubOpen && hubFor === hubContext}
  <hub.component services={visibleServices} initial={hubOpen} {active} split={snap.split}
    onclose={() => (hubOpen = null)}
    onselect={select}
    onchat={(s,o) => run(api.centralOpenChat(s,o))}
    onmail={(s, folder, uid, validity, subject) => run(api.mailReveal(s.id, folder, uid, validity, subject, s))}
    onworkspace={(request) => run(request)}
  />
{/if}

{#if addOpen}
  <addServiceDialog.component preferReader={snap.settings.memoryProfile !== "performance"} onclose={() => (addOpen = false)} onsubmit={addService} />
{/if}

<PasswordAsk />

{#if paletteOpen && !snap.locked}
  <commandPalette.component
    onhub={(first) => { paletteOpen = false; openHub(first); }}
    everything={paletteEverything}
    services={snap.services}
    recent={snap.recent}
    onclose={() => (paletteOpen = false)}
    onselect={select}
    onadd={openAdd}
    onchat={openChat}
    onerror={(text) => showToast({ text }, 6000)}
    {org}
    ontasks={openTasks}
    oncontact={taskActions.open}
    onsetting={openSettings}
    onmail={(h, service) => {
      paletteOpen = false;
      // Abre o leitor na mensagem, com a pasta e a geração dela (spec 47 R13).
      run(api.mailReveal(h.serviceId, h.folder, h.message.uid, h.validity, h.message.subject, service));
    }}
    onshortcuts={() => {
      paletteOpen = false;
      shortcutsOpen = true;
    }}
    ondiagnostic={() => {
      paletteOpen = false;
      diagnosticOpen = true;
    }}
  />
{/if}

{#if shortcutsOpen && !snap.locked}
  <shortcutsDialog.component lock={snap.settings.lock.enabled} modes={usesModes(snap)} onclose={() => (shortcutsOpen = false)} />
{/if}

{#if diagnosticOpen && !snap.locked}
  <diagnosticDialog.component onclose={() => (diagnosticOpen = false)} />
{/if}

{#if confirmRemove}
  {@const service = confirmRemove}
  <ConfirmDialog
    title={t("Remover {nome}?", { nome: service.name })}
    message={t("A sessão deste serviço será apagada. Para usá-lo de novo, será preciso fazer login outra vez. Tarefas e anotações ligadas a ele continuam em Tarefas.")}
    confirmLabel={t("Remover")}
    onclose={() => (confirmRemove = null)}
    onconfirm={() => {
      // `{@const}` é derivado: lê o id antes de fechar o diálogo.
      const { id } = service;
      confirmRemove = null;
      run(api.removeService(id));
    }}
  />
{/if}

{#if confirmClear}
  {@const service = confirmClear}
  <ConfirmDialog
    title={t("Sair de {nome} e apagar dados?", { nome: service.name })}
    message={t("Apaga deste computador os cookies, o cache e as conversas guardadas desta conta. O serviço continua na lista e pede login de novo.")}
    confirmLabel={t("Sair e apagar")}
    onclose={() => (confirmClear = null)}
    onconfirm={async () => {
      const { id, name } = service;
      confirmClear = null;
      if (await run(api.clearServiceData(id))) {
        showToast({ text: t("Dados de {nome} apagados deste computador.", { nome: name }) });
      }
    }}
  />
{/if}

{#if restoring}
  {@const backup = restoring}
  <ConfirmDialog
    title={t("Restaurar backup?")}
    message={restoreMessage(backup)}
    confirmLabel={t("Restaurar")}
    onclose={() => (restoring = null)}
    onconfirm={async () => {
      const { path } = backup;
      restoring = null;
      if (await run(api.importConfig(path))) {
        page = "home";
        showToast({ text: t("Configuração restaurada.") });
      }
    }}
  />
{/if}

{#if customizing}
  {@const target = customizing}
  <customizeDialog.component
    service={target}
    onclose={() => (customizing = null)}
    onsubmit={async (name, color, emoji, media, context) => {
      // Erros sobem para o diálogo, que os mostra no formulário.
      snap = fresher(await api.customizeService(target.id, name, color, emoji, context), snap);
      if (media !== mediaPolicy(target)) snap = fresher(await api.setMediaPolicy(target.id, media), snap);
      customizing = null;
    }}
  />
{/if}

{#if mailing}
  {@const target = mailing}
  <mailDialog.component
    service={target}
    initial={mailStart}
    onclose={() => {
      mailingId = null;
      mailStart = null;
    }}
    onsave={async (account) => {
      // Erros sobem para o diálogo, que os mostra no formulário.
      const was=target.mail;
      if(was && editingAccount(target.id) && (!account || was.host!==account.host || was.port!==account.port || was.user!==account.user))
        throw t("Feche os rascunhos desta conta antes de trocar o e-mail.");
      snap = fresher(await api.setMailAccount(target.id, account), snap);
    }}
    onmicrosoft={async (sleepSite) => {
      if(editingAccount(target.id))throw t("Feche os rascunhos desta conta antes de trocar o e-mail.");
      snap = fresher(await api.mailMicrosoftLogin(target.id, sleepSite), snap);
    }}
  />
{/if}

{#if (updateNotice || autoAskOpen) && !addOpen && !paletteOpen && !confirmRemove && !confirmClear && !customizing && !mailing && !restoring}
  <UpdateNotice
    first={updateNotice}
    onchoose={(check: boolean, auto: boolean) => run(api.setUpdates(check, auto))}
  />
{/if}

{#if whatsNew && !snap.locked}
  <!-- Trocar de "instalada" para "disponível" com o modal aberto recria o
       componente (a versão selecionada no histórico recomeça). -->
  {#key `${whatsNew.mode}-${whatsNew.version}`}
  <whatsNewDialog.component
    version={whatsNew.version}
    notes={whatsNew.notes}
    notesEn={whatsNew.notesEn}
    mode={whatsNew.mode}
    current={snap.appVersion}
    onclose={() => (whatsNew = null)}
    onupdate={() => {
      whatsNew = null;
      run(api.installUpdate());
    }}
  />
  {/key}
{/if}

<CallBar
  locked={snap.locked}
  onsite={(id) => run(api.mailShowSite(id, true))}
  notice={toast}
  onnoticedone={() => (toast = null)}
  onshowing={(showing) => (callsShowing = showing)}
  ontoast={(text) => showToast({ text }, 8000)}
  oncover={(open) => (callsCover = open)}
/>

{#if snap.locked}
  <LockScreen
    method={snap.lockMethod}
    onunlock={async (pin) => {
      snap = fresher(await api.unlock(pin), snap);
    }}
    onforget={async () => {
      snap = fresher(await api.forgetLockPin(), snap);
    }}
  />
{/if}

{#if toast && !callsShowing}
  <!-- No topo: a área de conteúdo pode estar coberta pela webview do serviço.
       Com a faixa de chamada à vista, o aviso sai nela (ocupa este lugar). -->
  <div class="toast" class:deadline={toast.deadline} role="status">
    <span>{toast.text}</span>
    {#if toast.action}
      {@const action = toast.action}
      <button
        class="toast-action"
        onclick={() => {
          action.run();
          toast = null;
        }}
      >
        {action.label}
      </button>
    {/if}
  </div>
{/if}

<style>
  .shell {
    display: flex;
    height: 100%;
  }

  .main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .body {
    flex: 1;
    min-height: 0;
    display: flex;
  }

  .content {
    flex: 1;
    min-width: 0;
    min-height: 0;
    position: relative;
  }

  .content.framed {
    border: 3px solid var(--frame);
    border-top-width: 2px;
  }

  .today {
    padding: 14px 12px 10px;
  }

  .today-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin: 0 8px 6px;
  }

  .today-head h2 {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    font-size: 18px;
    font-weight: 600;
  }

  .link-btn {
    border: 0;
    background: none;
    color: var(--accent);
    font-size: 13px;
  }

  .link-btn:hover {
    text-decoration: underline;
  }

  .placeholder {
    display: grid;
    place-items: center;
    height: 100%;
    color: var(--text-muted);
  }

  .toast {
    position: fixed;
    top: 9px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 60;
    display: flex;
    align-items: center;
    gap: 14px;
    max-width: min(560px, calc(100vw - 32px));
    padding: 8px 10px 8px 16px;
    border-radius: 10px;
    background: var(--primary);
    color: var(--primary-text);
    box-shadow: var(--shadow-pop);
    font-size: 13.5px;
  }

  /* O número de pendências é clicável mesmo enquanto o aviso aparece. */
  .toast.deadline {
    left: auto;
    right: 16px;
    transform: none;
  }

  .toast span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .toast-action {
    flex: none;
    height: 28px;
    padding: 0 10px;
    border: 0;
    border-radius: 7px;
    background: color-mix(in srgb, var(--primary-text) 16%, transparent);
    color: inherit;
    font-weight: 600;
  }
  .reader-zoom {
    container: reader / inline-size;
    position: absolute;
    inset: 0;
  }

  /* Tela dividida (specs 30 e 44). */
  .pane {
    position: absolute;
    /* O leitor de um painel estreito não invade o vizinho. */
    overflow: hidden;
    /* A faixa tem a altura de `SPLIT_BAR` (o site começa logo abaixo). */
    border-top: 3px solid var(--border);
  }

  .pane.focused {
    border-top-color: var(--accent);
  }

  .pane.single {
    inset: 0;
    border-top: 0;
  }

  .pane.gone {
    display: none;
  }

  .pane-body {
    position: absolute;
    inset: 0;
  }

  .dropzones {
    position: absolute;
    inset: 0;
    z-index: 20;
    display: flex;
    gap: 8px;
    padding: 8px;
    background: color-mix(in srgb, var(--bg) 82%, transparent);
  }

  .dropzones.rows {
    flex-direction: column;
  }

  /* Sem divisão: os 4 lados em cruz (o meio fica livre). */
  .dropzones.cross {
    display: grid;
    grid-template: ". top ." 1fr "left . right" 1fr ". bottom ." 1fr / 1fr 1fr 1fr;
  }

  .cross [data-drop-side="left"] {
    grid-area: left;
  }

  .cross [data-drop-side="right"] {
    grid-area: right;
  }

  .cross [data-drop-side="top"] {
    grid-area: top;
  }

  .cross [data-drop-side="bottom"] {
    grid-area: bottom;
  }

  .dropzone {
    flex: 1;
    display: grid;
    place-items: center;
    min-width: 0;
    min-height: 0;
    border: 2px dashed var(--border);
    border-radius: 12px;
    color: var(--text-muted);
    font-weight: 600;
    text-align: center;
    transition: background 0.12s, border-color 0.12s;
  }

  .dropzone span {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    pointer-events: none;
  }

  .dropzone.over {
    border-color: var(--accent);
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    color: var(--text);
  }

  .divider {
    position: absolute;
    top: 0;
    bottom: 0;
    cursor: col-resize;
    background: var(--border);
    touch-action: none;
  }

  .divider.rows {
    top: auto;
    bottom: auto;
    left: 0;
    right: 0;
    cursor: row-resize;
  }

  .divider:hover,
  .divider:active,
  .divider:focus-visible {
    background: var(--accent);
    outline: none;
  }
</style>
