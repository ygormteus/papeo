<script lang="ts">
  import { setLang, t, locale } from "./lib/i18n.svelte";
  import { onMount } from "svelte";
  import {
    ArrowDown,
    ArrowUp,
    Bell,
    BellOff,
    AppWindow,
    CalendarClock,
    Columns2,
    LogOut,
    MailCheck,
    Palette,
    RotateCw,
    Snowflake,
    Trash2,
    UserPlus,
  } from "@lucide/svelte";
  import CommandPalette from "./lib/CommandPalette.svelte";
  import type { SettingsTarget } from "./lib/settingsIndex";
  import ContactPanel from "./lib/ContactPanel.svelte";
  import TaskList, { type TaskActions } from "./lib/TaskList.svelte";
  import { groupOf } from "./lib/tasks";
  import { minuteTick } from "./lib/when";
  import ConfirmDialog from "./lib/ConfirmDialog.svelte";
  import ContextMenu from "./lib/ContextMenu.svelte";
  import Home from "./lib/Home.svelte";
  import LockScreen from "./lib/LockScreen.svelte";
  import Sidebar from "./lib/Sidebar.svelte";
  import Topbar from "./lib/Topbar.svelte";
  import HomeStats from "./lib/HomeStats.svelte";
  import { lazy, onLazyError, preloadWhenIdle } from "./lib/lazy.svelte";
  // Telas e diálogos carregados sob demanda (spec 39).
  const addServiceDialog = lazy(() => import("./lib/AddServiceDialog.svelte"));
  const tasksPage = lazy(() => import("./lib/Tasks.svelte"));
  const documentsPage = lazy(() => import("./lib/Documents.svelte"));
  const customizeDialog = lazy(() => import("./lib/CustomizeDialog.svelte"));
  const mailDialog = lazy(() => import("./lib/MailDialog.svelte"));
  const mailReader = lazy(() => import("./lib/MailReader.svelte"));
  const talkReader = lazy(() => import("./lib/TalkReader.svelte"));
  const settingsPage = lazy(() => import("./lib/Settings.svelte"));
  const whatsNewDialog = lazy(() => import("./lib/WhatsNew.svelte"));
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
    onMailSend,
    onOrganizer,
    onState,
    fresher,
    inSidebar,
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

  type Toast = { text: string; action?: { label: string; run: () => void } };

  let snap = $state<Snapshot>(EMPTY_SNAPSHOT);
  $effect(() => setLang(snap.lang));
  let ready = $state(false);
  let page = $state<"home" | "settings" | "tasks" | "documents">("home");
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
  /** Paleta aberta pela busca global (Ctrl/Cmd+Shift+F, spec 47): modo "tudo". */
  let paletteEverything = $state(false);
  /** Pré-visualização do diagnóstico aberta pela paleta (spec 48). */
  let diagnosticOpen = $state(false);
  let confirmRemove = $state<ServiceView | null>(null);
  let confirmClear = $state<ServiceView | null>(null);
  let customizing = $state<ServiceView | null>(null);
  /** Conta com o diálogo de avisos por IMAP aberto (pelo id: a situação
   *  da conexão chega ao vivo pelo estado). */
  let mailingId = $state<string | null>(null);
  // Servidor e usuário já informados ao adicionar a conta.
  let mailStart = $state<{ host: string; user: string } | null>(null);
  // Clique num aviso de e-mail de conta com o leitor: assunto a procurar.
  let mailReveal = $state<{ id: string; query: string; uid?: number | null; validity?: number | null; folder?: string | null; n: number } | null>(null);
  let talkReveal = $state<{ id: string; token: string; n: number } | null>(null);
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

  // Tela dividida (spec 30): as duas contas e a proporção (a arrastada vale
  // até o backend confirmar). Mesmo cálculo de `Split::panes` no Rust.
  const SPLIT_GAP = 6;
  const RATIO_KEY = "papeo.splitRatio";
  const savedRatio = () => {
    try {
      const n = Number(localStorage.getItem(RATIO_KEY));
      return n >= 0.25 && n <= 0.75 ? n : 0.5;
    } catch {
      return 0.5;
    }
  };
  let dragRatio = $state<number | null>(null);
  let contentWidth = $state(0);
  const splitPanes = $derived.by(() => {
    const split = snap.split;
    if (!split) return null;
    const left = snap.services.find((s) => s.id === split.left);
    const right = snap.services.find((s) => s.id === split.right);
    if (!left || !right) return null;
    const ratio = dragRatio ?? split.ratio;
    const leftW = Math.round(Math.max(0, contentWidth - SPLIT_GAP) * ratio);
    return [
      { service: left, x: 0, width: leftW, single: false },
      { service: right, x: leftW + SPLIT_GAP, width: Math.max(0, contentWidth - leftW - SPLIT_GAP), single: false },
    ];
  });
  // Uma conta só com o leitor: a mesma lista (uma metade inteira), para o
  // leitor não recomeçar ao abrir ou fechar a divisão.
  const panes = $derived(
    splitPanes ?? (active?.reader ? [{ service: active, x: 0, width: contentWidth, single: true }] : null),
  );

  function openBeside(service: ServiceView, left = false) {
    run(api.splitOpen(service.id, savedRatio(), left));
  }

  // Escolher a conta da outra metade (botão da barra, menu da conta).
  let splitPicker = $state<{ x: number; y: number } | null>(null);
  function pickerItems(): MenuItem[] {
    const split = snap.split;
    const others = snap.services.filter(
      (s) => s.inMode && s.id !== snap.active && !(split && (split.left === s.id || split.right === s.id)),
    );
    if (!others.length) return [{ label: t("Adicione outra conta para dividir a tela"), icon: UserPlus, run: openAdd }];
    return others.map((s) => ({ label: s.name, icon: Columns2, run: () => openBeside(s) }));
  }
  async function splitWith(service: ServiceView, x: number, y: number) {
    if (snap.active !== service.id && !(await run(api.activate(service.id)))) return;
    splitPicker = { x, y };
  }

  // Conta arrastada da barra lateral: as metades viram áreas de soltar
  // (as webviews somem durante o arraste para a interface receber o soltar).
  let draggingId = $state<string | null>(null);
  let dropSide = $state<"left" | "right" | "here" | null>(null);
  const dropZones = $derived.by((): ("left" | "right" | "here")[] => {
    if (!draggingId) return [];
    if (snap.active && (snap.split || draggingId !== snap.active)) return ["left", "right"];
    return ["here"];
  });
  /** Lado sob o cursor durante o arraste (pelo ponto: a barra lateral prende o ponteiro). */
  function sideAt(x: number, y: number) {
    const zone = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-drop-side]");
    return (zone?.dataset.dropSide as "left" | "right" | "here" | undefined) ?? null;
  }
  function dropAccount(id: string, x: number, y: number) {
    const side = sideAt(x, y);
    dropSide = null;
    const service = snap.services.find((s) => s.id === id);
    if (!side) return;
    if (!service) return;
    if (side === "here") run(api.activate(id));
    else openBeside(service, side === "left");
  }

  /** Clique numa metade com leitor do Papeo: ela fica em foco. */
  function focusPane(id: string) {
    if (snap.active !== id) run(api.activate(id));
  }

  let ratioFrame = 0;
  let dragSeq = 0;
  function dragDivider(e: PointerEvent) {
    if (!content || e.button !== 0) return;
    const seq = ++dragSeq;
    const handle = e.currentTarget as HTMLElement;
    handle.setPointerCapture(e.pointerId);
    // Por dentro da moldura da conta (a mesma origem das metades).
    const left = content.getBoundingClientRect().left + content.clientLeft;
    const width = content.clientWidth;
    const move = (ev: PointerEvent) => {
      const ratio = Math.min(0.75, Math.max(0.25, (ev.clientX - left - SPLIT_GAP / 2) / Math.max(1, width - SPLIT_GAP)));
      dragRatio = ratio;
      if (ratioFrame) return;
      ratioFrame = requestAnimationFrame(() => {
        ratioFrame = 0;
        if (dragRatio !== null) api.splitRatio(dragRatio).catch(() => {});
      });
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
      handle.removeEventListener("lostpointercapture", up);
      const ratio = dragRatio;
      if (ratio === null) return;
      try {
        localStorage.setItem(RATIO_KEY, String(ratio));
      } catch {
        /* só a proporção deste computador */
      }
      // Fica a arrastada até o próximo estado do backend trazer a mesma.
      api
        .splitRatio(ratio)
        .then(() => api.getState())
        .then((s) => (snap = fresher(s, snap)))
        .catch(() => {})
        // Outro arraste já começou: o valor é dele.
        .finally(() => seq === dragSeq && (dragRatio = null));
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
    handle.addEventListener("lostpointercapture", up);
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
  const modalOpen = $derived(
    addOpen ||
      paletteOpen ||
      diagnosticOpen ||
      !!confirmRemove ||
      !!confirmClear ||
      !!customizing ||
      !!mailing ||
      !!restoring ||
      (!!whatsNew && !snap.locked) ||
      updateNotice,
  );

  $effect(() => {
    // Ao bloquear, fecha tudo o que estava aberto por cima.
    if (locked) {
      menu = null;
      addOpen = paletteOpen = diagnosticOpen = false;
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
    if (!ready) return;
    if (locked) org = EMPTY_ORGANIZER;
    else api.getOrganizer().then((o) => (org = o)).catch(showError);
  });

  // Com a barra recolhida, o menu de contexto não cabe à esquerda da
  // webview do serviço, que é nativa e ficaria por cima dele.
  const menuCovers = $derived(!!menu && collapsed);
  const overlay = $derived(modalOpen || menuCovers || !!splitPicker || !!draggingId);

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
  ) {
    // Erros sobem para o diálogo, que os mostra no próprio formulário.
    snap = fresher(await api.addService(kind, name || undefined, url || undefined, reader), snap);
    addOpen = false;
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
          run(api.addService(service.kind, undefined, keepsUrl(service.kind) ? service.url : undefined, !!service.mail || !!service.talk)),
      },
      ...(snap.split && [snap.split.left, snap.split.right].includes(service.id)
        ? []
        : snap.active && snap.active !== service.id
          ? [{ label: t("Abrir em tela dividida"), icon: Columns2, run: () => openBeside(service) }]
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
      addOpen = false;
      diagnosticOpen = false;
      customizing = null;
      mailingId = null;
      mailStart = null;
      whatsNew = null;
      showError(err);
    });
    preloadWhenIdle();
    const unlisten = [
      onState((s) => (snap = fresher(s, snap))),
      onOrganizer((o) => {
        if (!snap.locked) org = o;
      }),
      onCommand(handleCommand),
      // Conta em janela separada: o leitor de lá cuida (aqui ficaria velho).
      onMailReveal((r) => {
        if (!snap.services.find((s) => s.id === r.id)?.detached) mailReveal = { ...r, n: (mailReveal?.n ?? 0) + 1 };
      }),
      onTalkReveal((r) => {
        if (!snap.services.find((s) => s.id === r.id)?.detached) talkReveal = { ...r, n: (talkReveal?.n ?? 0) + 1 };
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
          loadNotes()
            .then((bundledNotes) => {
              const notes = bundledNotes(version);
              if (notes && s.settings.updates.noticeSeen) {
                whatsNew = { version, notes, notesEn: bundledNotes(version, "en"), mode: "installed" };
              }
            })
            .catch(showError);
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
      if (!id) dropSide = null;
    }}
    ondragpoint={(x, y) => (dropSide = sideAt(x, y))}
    ondropaccount={dropAccount}
    onupdate={() => run(api.installUpdate())}
    onnotes={() => showNotes("available")}
    ontasks={openTasks}
    ondocuments={openDocuments}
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
      onsplit={active && !snap.split ? (x, y) => (splitPicker = { x, y }) : undefined}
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
      aria-live="polite"
    >
      {#if dropZones.length}
        <div class="dropzones">
          {#each dropZones as side (side)}
            <div
              class="dropzone"
              class:over={dropSide === side}
              role="region"
              data-drop-side={side}
              aria-label={side === "left" ? t("Abrir à esquerda") : side === "right" ? t("Abrir à direita") : t("Abrir aqui")}
            >
              <span>
                <Columns2 size={20} />
                {side === "left" ? t("Abrir à esquerda") : side === "right" ? t("Abrir à direita") : t("Abrir aqui")}
              </span>
            </div>
          {/each}
        </div>
      {/if}
      {#snippet reader(service: ServiceView, focused: boolean)}
        {#key service.id}
        <!-- Zoom da conta também no leitor (letras e tudo, como no site). -->
        <div class="reader-zoom" style:zoom={service.zoom}>
        {#if service.kind === "nextcloud"}
        <talkReader.component
          {service}
          reveal={talkReveal?.id === service.id ? talkReveal : null}
          onsite={() => run(api.mailShowSite(service.id, true))}
          ontoast={(text, action) => showToast({ text, action }, action ? 8000 : 4000)}
        />
        {:else}
        <mailReader.component
          {service}
          {focused}
          reveal={mailReveal?.id === service.id ? mailReveal : null}
          undoSecs={snap.settings.mailUndoSecs}
          composeMode={snap.settings.mailCompose}
          onsite={() => run(api.mailShowSite(service.id, true))}
          onconfigure={() => (mailingId = service.id)}
          ontoast={(text, action) => showToast({ text, action }, action ? 8000 : 4000)}
        />
        {/if}
        </div>
        {/key}
      {/snippet}
      {#if panes && !snap.locked}
        <!-- Tela dividida: o site de cada metade fica por cima (webview);
             a faixa do alto marca a em foco. Sem divisão, uma metade só. -->
        {#each panes as pane (pane.service.id)}
          {@const focused = pane.service.id === snap.active}
          <div
            class="pane"
            class:single={pane.single}
            class:focused
            style:left="{pane.x}px"
            style:width={pane.single ? undefined : `${pane.width}px`}
            onpointerdown={() => !pane.single && focusPane(pane.service.id)}
            role="group"
            aria-label={pane.service.name}
          >
            <div class="pane-body">
              {#if pane.service.reader}
                {@render reader(pane.service, focused)}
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
        {#if splitPanes}
        <div
          class="divider"
          style:left="{splitPanes[0].width}px"
          style:width="{SPLIT_GAP}px"
          role="separator"
          aria-orientation="vertical"
          aria-label={t("Divisor da tela dividida")}
          onpointerdown={dragDivider}
        ></div>
        {/if}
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
      {:else}
        <Home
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

{#if addOpen}
  <addServiceDialog.component onclose={() => (addOpen = false)} onsubmit={addService} />
{/if}

{#if paletteOpen}
  <CommandPalette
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
    onmail={(h) => {
      paletteOpen = false;
      // Abre o leitor na mensagem, com a pasta e a geração dela (spec 47 R13).
      run(api.mailReveal(h.serviceId, h.folder, h.message.uid, h.validity, h.message.subject));
    }}
    ondiagnostic={() => {
      paletteOpen = false;
      diagnosticOpen = true;
    }}
  />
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
      snap = fresher(await api.setMailAccount(target.id, account), snap);
    }}
    onmicrosoft={async (sleepSite) => {
      snap = fresher(await api.mailMicrosoftLogin(target.id, sleepSite), snap);
    }}
  />
{/if}

{#if updateNotice && !addOpen && !paletteOpen && !confirmRemove && !confirmClear && !customizing && !mailing && !restoring}
  <ConfirmDialog
    title={t("Verificar atualizações?")}
    message={t("A cada 2 horas, o Papeo consulta o GitHub para saber se há versão nova. O GitHub vê o seu endereço IP; nada mais é enviado. A instalação só acontece quando você clica em Atualizar. Dá para mudar em Configurações → Sistema.")}
    confirmLabel={t("Manter ligada")}
    cancelLabel={t("Desligar")}
    danger={false}
    onclose={() => run(api.setUpdates(true))}
    oncancel={() => run(api.setUpdates(false))}
    onconfirm={() => run(api.setUpdates(true))}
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

{#if toast}
  <!-- No topo: a área de conteúdo pode estar coberta pela webview do serviço. -->
  <div class="toast" role="status">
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
    position: absolute;
    inset: 0;
  }

  /* Tela dividida (spec 30). */
  .pane {
    position: absolute;
    top: 0;
    bottom: 0;
    /* A faixa tem a altura de `SPLIT_BAR` (o site começa logo abaixo). */
    border-top: 3px solid var(--border);
  }

  .pane.focused {
    border-top-color: var(--accent);
  }

  .pane.single {
    border-top: 0;
    right: 0;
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

  .dropzone {
    flex: 1;
    display: grid;
    place-items: center;
    border: 2px dashed var(--border);
    border-radius: 12px;
    color: var(--text-muted);
    font-weight: 600;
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

  .divider:hover,
  .divider:active {
    background: var(--accent);
  }
</style>
