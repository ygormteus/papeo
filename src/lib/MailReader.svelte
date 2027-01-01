<script lang="ts">
  import { untrack } from "svelte";
  import { CircleAlert, Folder, Globe, LoaderCircle, Mail } from "@lucide/svelte";
  import { locale, t } from "./i18n.svelte";
  import { stringBytes, trimCache } from "./mediaCache";
  import MailComposer, { type ComposeStart } from "./MailComposer.svelte";
  import SignatureDialog from "./SignatureDialog.svelte";
  import MailAliasesDialog from "./MailAliasesDialog.svelte";
  import MailRulesDialog from "./MailRulesDialog.svelte";
  import ContextMenu from "./ContextMenu.svelte";
  import MailDraftTabs from "./mail/MailDraftTabs.svelte";
  import MailFolderBar from "./mail/MailFolderBar.svelte";
  import MailFolderMenu, { type FolderChange } from "./mail/MailFolderMenu.svelte";
  import MailList from "./mail/MailList.svelte";
  import ShortcutsDialog from "./ShortcutsDialog.svelte";
  import { scopeOf, matchesScope, type AccountScope } from "./communication/records";
  import MailSearch from "./mail/MailSearch.svelte";
  import MailSnooze from "./mail/MailSnooze.svelte";
  import MailSnoozed from "./mail/MailSnoozed.svelte";
  import { snoozedIn, snoozeKey, splitSnoozed, type Snoozed } from "./communication/snooze";
  import { cleanLabel, createItem, type Follow, type Item } from "./communication/records";
  import { eventTask, type InvitationAnswer } from "./mail/invitation";
  import MailMessageView from "./mail/MailMessage.svelte";
  import MailSending from "./mail/MailSending.svelte";
  import MailScheduledList from "./mail/MailScheduled.svelte";
  import { forwardStart, mailtoStart, replyStart } from "./mail/compose";
  import { FORWARD_MAX_BYTES, forwardFiles, forwardPick } from "./mail/forward";
  import { ROLE_ICON, folderName } from "./mail/folders";
  import { who } from "./mail/format";
  import { group, type MailThread } from "./mail/threads";
  import { fingerprint, protectEditor } from "./communication/records";
  import { loadUnsent, outbox, releaseReturned, startOutbox, takeReturned, trackHold, undoSend } from "./outbox.svelte";
  import {
    api,
    errorMessage,
    holdUpdate,
    isStaleMail,
    isOfflineMail,
    type MailCache,
    type MailFilter,
    type MailFolder,
    type MailMessage,
    type MailRole,
    type MailRuleRun,
    type MailSearchTerms,
    type MailSummary,
    type MailValidity,
    type MailMoved,
    type MailScheduled,
    type ServiceView,
    onCentralChange,
    onMailRules,
    onMailScheduled,
    type MenuItem,
  } from "./api";

  let {
    service,
    reveal,
    undoSecs,
    composeMode = "tab",
    mailThreads = false,
    mailOffline = false,
    autostart = true,
    onthreads,
    onsite,
    onconfigure,
    ontoast,
    paused = false,
    focused = true,
  }: {
    service: ServiceView;
    /** Assunto a procurar (clique num aviso); muda a cada pedido. */
    reveal: { query: string; n: number; uid?: number | null; validity?: MailValidity; folder?: string | null; owner?: AccountScope | null } | null;
    /** Espera para desfazer o envio (spec 16); 0 envia na hora. */
    undoSecs: number;
    /** Onde abrir o editor (spec 38): abas aqui ou janela própria. */
    composeMode?: "tab" | "window";
    /** "Agrupar em conversas" (spec 40). */
    mailThreads?: boolean;
    /** "Ler e-mail sem rede" ligado (spec 42). */
    mailOffline?: boolean;
    /** O Papeo abre com o sistema (aviso dos agendados, spec 41 R22). */
    autostart?: boolean;
    /** Liga ou desliga o agrupamento (a preferência global). */
    onthreads?: (on: boolean) => void;
    onsite: () => void;
    onconfigure: () => void;
    ontoast: (text: string, action?: { label: string; run: () => void }) => void;
    /** Tela dividida: só a metade em foco atende os atalhos de teclado. */
    paused?: boolean;
    focused?: boolean;
  } = $props();

  const PAGE = 50;
  /** Editor da assinatura aberto (spec 16). */
  let signing = $state(false);
  let aliasing = $state(false);
  let ruling = $state(false);
  let folders = $state<MailFolder[]>([]);
  let folder = $state("INBOX");
  let messages = $state<MailSummary[]>([]);
  /** Geração (UIDVALIDITY) da lista em `messages`: toda ação por UID dela
   * leva esta; outra no servidor, nada é feito e a lista recarrega. */
  let validity = $state<MailValidity>(null);
  let total = $state(0);
  /** Buscando a próxima leva da rolagem infinita (spec 27). */
  let more = $state(false);
  let moreError = $state("");
  let query = $state("");
  let searched = $state("");
  // Filtros da pesquisa (spec 66): os do painel e os que valem na lista.
  const noTerms = (): MailSearchTerms => ({ from: "", to: "", subject: "", since: "", until: "" });
  let asking = $state<MailSearchTerms>(noTerms());
  let terms = $state.raw<MailSearchTerms | null>(null);
  let advanced = $state(false);
  const searching = $derived(!!searched || terms !== null);
  /** Os filtros do painel, se algum está preenchido. */
  function filled(): MailSearchTerms | null {
    const next = $state.snapshot(asking);
    return Object.values(next).some((v) => v.trim()) ? next : null;
  }
  function resetSearch() {
    query = searched = "";
    terms = null;
    asking = noTerms();
  }
  /** Filtro rápido (spec 28). */
  let filter = $state<MailFilter>("all");
  /** Seleção com Cmd/Ctrl ou Shift (spec 28): várias de uma vez. */
  let picked = $state<number[]>([]);
  let moveMenu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);
  let searchInput: HTMLInputElement | undefined = $state();
  let loading = $state(false);
  let error = $state("");
  let selected = $state<number | null>(null);
  let message = $state<MailMessage | null>(null);
  /** Dois cliques na lista: a mensagem abre em outra janela assim que
   * chegar (spec 55, R1). Vale só para o pedido de abertura em curso
   * (`seq`): outra abertura, um erro ou fechar a mensagem o desfazem. */
  let pop: { uid: number; seq: number } | null = null;
  /** Geração da lista de onde `message` foi aberta. */
  let messageGen = $state<MailValidity>(null);
  let opening = $state(false);
  let openError = $state("");
  /** A última abertura falhou por falta de conexão e não havia cópia (R8). */
  let openNeedsNet = $state(false);
  // ---- Sem rede (spec 42)
  /** A última ida ao servidor falhou por conexão (R9, R13). */
  let offline = $state(false);
  /** Mensagens guardadas para ler sem rede: chaves `pasta\0geração\0uid`. */
  let storedKeys = $state<Set<string>>(new Set());
  let storedSeq = 0;
  async function loadStored() {
    if (paused) return;
    const id = service.id;
    const seq = ++storedSeq;
    if (!mailOffline) {
      storedKeys = new Set();
      return;
    }
    const list = await api.mailOfflineIndex(id).catch(() => null);
    if (!list || seq !== storedSeq || id !== service.id) return;
    storedKeys = new Set(list.flatMap((s) => s.uids.map((u) => `${s.folder}\u0000${s.validity}\u0000${u}`)));
  }
  /** Adianta a Caixa de Entrada até encher a cota (spec 49, R8–R10), uma
   * página por passo, enquanto o leitor estiver à vista (R9); recomeça a
   * cada leva, pulando as já guardadas. */
  let prefetchingInbox = false;
  let readerGone = false;
  $effect(() => () => {
    readerGone = true;
  });
  const hidden = () => paused || (typeof document !== "undefined" && document.hidden);
  async function prefetchInbox() {
    if (!mailOffline || prefetchingInbox || offline || hidden()) return;
    const id = service.id;
    prefetchingInbox = true;
    try {
      let skip = 0;
      let changed = false;
      let lastSync = 0;
      while (mailOffline && !offline && !readerGone && !hidden() && id === service.id) {
        const step = await api.mailPrefetch(id, skip);
        changed ||= step.saved > 0;
        if (changed && id === service.id && !readerGone && (step.next == null || Date.now() - lastSync > 5000)) {
          lastSync = Date.now();
          changed = false;
          void loadStored();
        }
        if (step.next == null) break;
        skip = step.next;
      }
    } catch {
      // Sem conexão ou conta mudou: tenta na próxima leva.
    } finally {
      prefetchingInbox = false;
    }
  }
  $effect(() => {
    // Opção ligada ou desligada nas Preferências: refaz os ícones.
    void mailOffline;
    void loadStored();
  });
  let showImages = $state(false);
  // Editores abertos (spec 38): ficam montados em abas enquanto a pessoa
  // lê outras mensagens; `shown` é o que está à vista (`null`: nenhum).
  type Draft = { key: number; start: ComposeStart; subject: string; token: string };
  const MAX_DRAFTS = 6;
  let drafts = $state<Draft[]>([]);
  // E-mail em edição (aba ou painel): o Papeo não se atualiza sozinho no
  // meio (spec 10, R11). O editor em janela própria segura pelo backend.
  const editingMail = $derived(drafts.length > 0);
  const editorOwner = $derived(fingerprint(service));
  const holdKey = $derived(`mail:${service.id}`);
  $effect(() => {
    const key = holdKey;
    const id = service.id;
    holdUpdate(key, editingMail);
    protectEditor(id, editingMail ? editorOwner : null);
    return () => {
      holdUpdate(key, false);
      protectEditor(id, null);
    };
  });
  let shown = $state<number | null>(null);
  let draftSeq = 0;
  /** Um editor à vista: os atalhos do leitor ficam quietos. */
  const composing = $derived(shown !== null && drafts.some((d) => d.key === shown));

  /** Abre um editor novo: em aba ou, no modo janela, numa janela própria. */
  function openEditor(start: ComposeStart, inTab = composeMode === "tab") {
    if(start.owner && !matchesScope(service,start.owner)){
      ontoast(t("A conta original mudou ou saiu deste modo. O envio e o salvamento estão bloqueados."));
      return;
    }
    start = {...start,owner:start.owner ?? scopeOf(service)};
    if (!inTab) {
      void popOut(start);
      return;
    }
    if (drafts.length >= MAX_DRAFTS) {
      ontoast(t("Feche um dos e-mails em edição antes de abrir outro."));
      return;
    }
    const key = ++draftSeq;
    drafts.push({ key, start, subject: start.subject ?? "", token: start.draftToken ?? "" });
    shown = key;
  }

  /** Abre a janela do editor; `false` (com aviso) se não deu. */
  async function popOut(start: ComposeStart): Promise<boolean> {
    try {
      await api.mailComposeWindow(service.id, start);
      return true;
    } catch (err) {
      ontoast(errorMessage(err));
      return false;
    }
  }

  /** Aba passada para a janela própria (spec 38, R5). */
  async function popOutDraft(key: number, start: ComposeStart): Promise<boolean> {
    const ok = await popOut(start);
    if (ok) dropDraft(key);
    return ok;
  }

  function dropDraft(key: number) {
    drafts = drafts.filter((d) => d.key !== key);
    if (shown === key) shown = null;
  }

  function draftMeta(key: number, m: { subject: string; token: string }) {
    const d = drafts.find((x) => x.key === key);
    if (d && (d.subject !== m.subject || d.token !== m.token)) {
      d.subject = m.subject;
      d.token = m.token;
    }
  }

  /** Volta para uma aba: a mensagem aberta continua na lista. */
  function showDraft(key: number) {
    shown = key;
  }
  let confirmDelete = $state(false);

  const current = $derived(folders.find((f) => f.path === folder));
  const inTrash = $derived(current?.role === "trash");
  // Sem Lixeira (ou já nela), excluir é de vez: pede confirmação.
  const permanent = $derived(inTrash || !folders.some((f) => f.role === "trash"));
  const status = $derived(service.mailStatus?.state);
  const noPassword = $derived(status === "noPassword");
  // Conta nova ainda sem o IMAP: só a tela de configuração.
  const unset = $derived(!service.mail);
  const hasArchive = $derived(folders.some((f) => f.role === "archive" || f.role === "all"));
  const hasJunk = $derived(folders.some((f) => f.role === "junk"));

  // Sequência de pedidos: resposta atrasada de uma pasta antiga não vale.
  let listSeq = 0;
  let openSeq = 0;

  async function loadFolders(refresh = false) {
    if (paused) return;
    try {
      const list = await api.mailFolders(service, refresh);
      // O número já mostrado continua até a próxima rodada (spec 40, R7).
      const before = new Map(folders.map((f) => [f.path, f.unseen]));
      folders = list.map((f) => (f.unseen == null && before.get(f.path) != null ? { ...f, unseen: before.get(f.path) } : f));
      if (!list.some((f) => f.path === folder)) {
        folder = list.find((f) => f.role === "inbox")?.path ?? list[0]?.path ?? "INBOX";
      }
    } catch (err) {
      error = errorMessage(err);
    }
  }

  // ---- Gerenciar pastas (spec 73)

  let folderMenu = $state<{ x: number; y: number; folder: MailFolder | null } | null>(null);
  async function folderChanged(change: FolderChange) {
    const open = folder;
    // O texto das que saíram para sempre não fica na memória.
    if (change.kind !== "created") cache.clear();
    if (change.kind === "renamed") {
      await loadFolders(true);
      // A aberta era ela, ou estava dentro dela: continua no nome novo.
      const moved = open.startsWith(change.from) ? change.path + open.slice(change.from.length) : "";
      if (folders.some((f) => f.path === moved) && !folders.some((f) => f.path === open)) chooseFolder(moved);
      return;
    }
    await loadFolders(true);
    if (change.kind === "created") return chooseFolder(change.path);
    if (folder !== open) chooseFolder(folder);
    else if (open === change.path) {
      picked = [];
      closeMessage();
      void loadList();
    }
    void loadCounts();
  }

  // ---- Não lidas por pasta (spec 40)

  const COUNTS_EVERY = 5 * 60_000;
  /** Uma rodada curta no servidor; erro ou conexão ocupada: nada muda (R6, R8). */
  async function loadCounts() {
    if (paused) return;
    if (typeof document !== "undefined" && document.hidden) return;
    const id = service.id;
    try {
      const list = await api.mailFolderCounts(id);
      if (!list || id !== service.id) return;
      const by = new Map(list.map((f) => [f.path, f.unseen ?? null]));
      folders = folders.map((f) => (by.has(f.path) ? { ...f, unseen: by.get(f.path) } : f));
    } catch {
      // Sem número nesta rodada; a lista e as mensagens seguem.
    }
  }
  // A cada 5 min enquanto o leitor estiver à vista.
  $effect(() => {
    if (paused || unset || noPassword) return;
    const timer = setInterval(() => void loadCounts(), COUNTS_EVERY);
    return () => clearInterval(timer);
  });
  /** Ajuste local do número de `path` (R4); a rodada seguinte corrige. */
  function bump(path: string | undefined, delta: number) {
    if (!path || !delta) return;
    folders = folders.map((f) =>
      f.path === path && typeof f.unseen === "number" ? { ...f, unseen: Math.max(0, f.unseen + delta) } : f,
    );
  }

  // ---- Adiados (spec 68)

  let board = $state.raw<Item[]>([]);
  let boardSeq = 0;
  let clock = $state(Date.now());
  /** Mensagem que a pessoa está adiando. */
  let snoozing = $state<{ message: MailMessage; folder: string; gen: number } | null>(null);
  async function loadBoard() {
    if (paused) return;
    const owner = scopeOf(service);
    const seq = ++boardSeq;
    const rows = await api.centralList(service).catch(() => null);
    // Sem leitura, nada fica escondido (R5, R6).
    if (paused || seq !== boardSeq || !matchesScope(service, owner)) return;
    clock = Date.now();
    board = rows ?? [];
  }
  $effect(() => {
    // Só a identidade da conta: um contador novo não relê (nem pisca) a lista.
    void editorOwner;
    if (paused || unset || noPassword) return;
    const id = untrack(() => service.id);
    board = [];
    untrack(() => void loadBoard());
    let stop: (() => void) | undefined;
    let gone = false;
    void onCentralChange((changed) => {
      if (changed === id) void loadBoard();
    }).then((u) => {
      if (gone) u();
      else stop = u;
    });
    return () => {
      gone = true;
      boardSeq++;
      stop?.();
    };
  });
  /** Adiados desta lista: só na Caixa de Entrada, sem busca nem filtro (R2). */
  const snoozed = $derived(
    current?.role === "inbox" && !searching && filter === "all" ? snoozedIn(board, folder, validity) : [],
  );
  const naps = $derived(splitSnoozed(snoozed, clock));
  // A hora também passa com o computador dormindo: confere o relógio.
  $effect(() => {
    const next = naps.waiting[0]?.data.due;
    if (paused || next === undefined) return;
    const timer = setInterval(() => {
      if (Date.now() >= next) clock = Date.now();
    }, 5000);
    return () => clearInterval(timer);
  });
  /** A lista à vista: as adiadas (e as de volta, que estão no topo) saem. A
   * paginação continua contando `messages`. */
  const listed = $derived.by(() => {
    if (!snoozed.length) return messages;
    const away = new Set(snoozed.map((s) => s.data.origin.uid));
    return messages.filter((m) => !away.has(m.uid));
  });

  /** Grava o adiamento; erro sobe para o diálogo e a mensagem fica (R6). */
  async function snooze(at: number) {
    if (!snoozing) return;
    const { message: m, folder: path, gen } = snoozing;
    const owner = scopeOf(service);
    const known = snoozedIn(board, path, gen).find((s) => s.data.origin.uid === m.uid);
    const peer = m.from[0]?.email || null;
    const data: Follow = {
      kind: "follow",
      origin: { kind: "mail", folder: path, uid: m.uid, validity: gen, messageId: m.messageId || null, peer },
      title: cleanLabel(m.subject).slice(0, 240) || t("(sem assunto)"),
      person: cleanLabel(m.from[0] ? who(m.from[0]) : "").slice(0, 124),
      labels: known?.data.labels ?? [],
      state: "snoozed",
      due: at,
      created: known?.data.created ?? Date.now(),
    };
    const key = known?.key ?? snoozeKey(crypto.randomUUID());
    const rows = await api.centralChange(service, known ? { ...known, data } : createItem(data, key));
    snoozing = null;
    if (!matchesScope(service, owner)) return;
    boardSeq++;
    clock = Date.now();
    board = rows;
    picked = picked.filter((u) => u !== m.uid);
    if (folder === path && selected === m.uid && !searching) closeMessage();
    ontoast(t("Adiado até {quando}", { quando: whenLabel(at / 1000) }), {
      label: t("Desfazer"),
      run: () => {
        const row = board.find((r) => r.key === key);
        if (row && matchesScope(service, owner)) void endSnooze(row);
      },
    });
  }
  async function endSnooze(s: Item) {
    const owner = scopeOf(service);
    try {
      const rows = await api.centralChange(service, s, true);
      if (!matchesScope(service, owner)) return;
      boardSeq++;
      board = rows;
    } catch (err) {
      ontoast(errorMessage(err));
      void loadBoard();
    }
  }
  /** As que saíram da pasta não têm mais o que esperar nela. */
  async function endSnoozed(path: string, gen: MailValidity, gone: Set<number>) {
    for (const s of snoozedIn(board, path, gen ?? null)) if (gone.has(s.data.origin.uid)) await endSnooze(s);
  }
  function rulesApplied(run?: MailRuleRun) {
    const inbox = folders.find((f) => f.role === "inbox")?.path;
    if (run?.gone.length && inbox) void endSnoozed(inbox, run.validity, new Set(run.gone));
    void loadList().then(() => loadCounts());
  }
  /** Abre uma adiada; a que já voltou se conclui ao abrir (R3). */
  async function openSnoozed(s: Snoozed, returned: boolean) {
    picked = [];
    const result = await openMessage(s.data.origin.uid, s.data.origin.validity);
    if (result === "ok" && returned) await endSnooze(s);
  }

  // ---- Regras (spec 71): a rodada em segundo plano mexeu na caixa.
  $effect(() => {
    void editorOwner;
    if (paused || unset || noPassword) return;
    const id = untrack(() => service.id);
    let stop: (() => void) | undefined;
    let gone = false;
    void onMailRules((changed) => {
      if (changed !== id || searching) return;
      void loadList(true);
      void loadCounts();
    }).then((u) => {
      if (gone) u();
      else stop = u;
    });
    return () => {
      gone = true;
      stop?.();
    };
  });

  // ---- Conversas (spec 40)

  /** Agrupada só na lista de uma pasta, sem busca nem filtro (R9, R15). */
  const threads = $derived<MailThread[] | null>(mailThreads && !searching && filter === "all"
    ? group(listed, validity, [service.mail?.user ?? "", ...(service.mail?.aliases ?? [])]) : null);
  /** Expandidas: por geração e UID (outra geração nunca reaproveita, R18). */
  let expandedSet = $state(new Set<string>());
  const expKey = (uid: number) => `${validity ?? ""}:${uid}`;
  const isExpanded = (th: MailThread) => th.uids.some((u) => expandedSet.has(expKey(u)));
  function setExpanded(th: MailThread, on: boolean) {
    const next = new Set(expandedSet);
    for (const u of th.uids) {
      if (on) next.add(expKey(u));
      else next.delete(expKey(u));
    }
    expandedSet = next;
  }
  /** Conversa escolhida: as escolhidas são exatamente as mensagens dela. */
  const threadOn = $derived.by(() => {
    if (!threads || picked.length < 2) return null;
    const set = new Set(picked);
    return threads.find((th) => th.uids.length === set.size && th.uids.every((u) => set.has(u)))?.key ?? null;
  });
  /** A seleção pega mais de uma mensagem e alguma é de uma conversa (uma
   * ou várias conversas): excluir pede o segundo clique (R13). */
  const pickedThreads = $derived.by(() => {
    if (!threads || picked.length < 2) return false;
    const set = new Set(picked);
    return threads.some((th) => th.uids.length > 1 && th.uids.some((u) => set.has(u)));
  });
  /** Linhas na ordem da tela, para o teclado. */
  const rows = $derived.by(() => {
    if (!threads) return null;
    const out: ({ uid: number; thread?: undefined } | { thread: MailThread; uid?: undefined })[] = [];
    for (const th of threads) {
      if (th.messages.length === 1) out.push({ uid: th.latest.uid });
      else {
        out.push({ thread: th });
        if (isExpanded(th)) for (const m of th.messages) out.push({ uid: m.uid });
      }
    }
    return out;
  });
  /** Clique numa conversa: expande ou recolhe e escolhe todas as mensagens
   * dela para as ações (R12, R13). */
  function clickThread(e: MouseEvent, th: MailThread) {
    if (e.metaKey || e.ctrlKey || e.shiftKey) {
      const base = picked.length ? picked : selected !== null ? [selected] : [];
      const set = new Set(base);
      const all = th.uids.every((u) => set.has(u));
      picked = all ? base.filter((u) => !th.uids.includes(u)) : [...new Set([...base, ...th.uids])];
      return;
    }
    selectThread(th);
    setExpanded(th, !isExpanded(th));
  }
  function selectThread(th: MailThread) {
    picked = [...th.uids];
    anchor = cursor = th.latest.uid;
  }
  function toggleThreads() {
    if (onthreads) onthreads(!mailThreads);
    else api.setPreferences({ mailThreads: !mailThreads }).catch((err) => ontoast(errorMessage(err)));
  }
  /** Ligou o agrupamento: a lista nova traz os cabeçalhos de conversa (R16). */
  // svelte-ignore state_referenced_locally
  let threadsWere = mailThreads;
  $effect(() => {
    if (mailThreads === threadsWere) return;
    threadsWere = mailThreads;
    picked = [];
    expandedSet = new Set();
    if (mailThreads && !unset && !noPassword) void loadList(true);
  });

  // ---- Envio agendado (spec 41)

  let scheduledList = $state<MailScheduled[]>([]);
  /** Pasta virtual "Agendados" à vista. */
  let showScheduled = $state(false);
  let schedBusy = $state("");
  const schedWarn = $derived(!autostart || scheduledList.some((s) => s.state !== "waiting" && s.state !== "sending"));
  let schedSeq = 0;
  async function loadScheduled() {
    if (paused) return;
    const owner = scopeOf(service);
    const seq = ++schedSeq;
    const list = await api.mailScheduled(service).catch(() => null);
    if (!list || paused || seq !== schedSeq || !matchesScope(service, owner)) return;
    scheduledList = list;
    if (!list.length) showScheduled = false;
  }
  $effect(() => {
    if (paused || unset || noPassword) return;
    const id = service.id;
    void loadScheduled();
    let stop: (() => void) | undefined;
    let gone = false;
    void onMailScheduled((changed) => {
      if (changed === id) void loadScheduled();
    }).then((u) => {
      if (gone) u();
      else stop = u;
    });
    return () => {
      gone = true;
      stop?.();
    };
  });
  function whenLabel(at: number) {
    return new Date(at * 1000).toLocaleString(locale(), { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
  }
  function scheduledDone(key: number, at: number) {
    dropDraft(key);
    ontoast(t("Agendado para {quando}", { quando: whenLabel(at) }));
    void loadScheduled();
  }
  async function schedAction(s: MailScheduled, kind: "now" | "edit" | "cancel") {
    if (schedBusy) return;
    schedBusy = s.schedId;
    try {
      if (kind === "cancel") {
        await api.mailScheduleCancel(service, s.schedId);
        ontoast(t("Agendamento cancelado."));
      } else if (kind === "now") {
        const hold = await api.mailScheduleNow(service, s.schedId);
        await trackHold(service.id, s.subject, hold);
      } else {
        const d = await api.mailScheduleEdit(service, s.schedId);
        showScheduled = false;
        // Mesmo token do rascunho no servidor: agendar de novo não cria
        // outro rascunho (R16).
        openEditor({
          owner:d.owner,
          to: d.to.join(", "),
          cc: d.cc.join(", "),
          bcc: d.bcc.join(", "),
          subject: d.subject,
          body: d.body,
          bodyHtml: d.bodyHtml ?? null,
          inReplyTo: d.inReplyTo ?? null,
          references: d.references ?? [],
          replyFolder: d.replyFolder ?? null,
          replyUid: d.replyUid ?? null,
          replyValidity: d.replyValidity ?? null,
          attachments: d.attachments,
          draftToken: d.draftToken ?? null,
          replaces: d.replaces ?? null,
          receipt: d.receipt ?? false,
          delivery: d.delivery ?? false,
          from: d.from ?? null,
          remindDays: d.remindDays ?? null,
          unsaved: true,
        });
      }
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      schedBusy = "";
      void loadScheduled();
    }
  }

  // Mais novas de cada pasta já vista (do disco ao abrir, spec 27, e de
  // cada resposta do servidor): trocar de pasta mostra na hora e atualiza.
  let recent = new Map<string, MailCache["lists"][number]>();

  /** Mostra o guardado de `path`, se houver, enquanto o servidor responde. */
  function showRecent(path: string) {
    const kept = filter === "all" && !searching ? recent.get(path) : undefined;
    messages = kept ? kept.messages : [];
    total = kept ? kept.total : 0;
    // Lista guardada antes da geração: `null`, e o servidor recusa agir
    // por ela até a lista nova chegar.
    validity = kept?.validity ?? null;
  }

  /** A pasta `path` mudou no servidor (UIDVALIDITY): esquece o guardado
   * dela (lista, mensagens, seleção) e recarrega; a ação não é repetida. */
  function invalidate(path: string, err: unknown) {
    recent.delete(path);
    for (const k of [...cache.keys()]) if (k.startsWith(`${path}\u0000`)) cache.delete(k);
    if (path === folder) {
      picked = [];
      closeMessage();
      validity = null;
      void loadList();
    }
    ontoast(errorMessage(err));
  }

  /** Erro de uma ação em `path`: lista antiga invalida e recarrega. */
  function failed(path: string, err: unknown) {
    if (isStaleMail(err)) invalidate(path, err);
    else ontoast(errorMessage(err));
  }

  /** `true` se esta resposta ainda é a atual (não trocaram de pasta). */
  async function loadList(quiet = false): Promise<boolean> {
    if (paused) return false;
    const seq = ++listSeq;
    // Geração nova: uma leva pendente da anterior não segura a paginação
    // (ela sai sem limpar `more`, porque a sequência mudou).
    more = false;
    if (!quiet) loading = true;
    error = "";
    moreError = "";
    // Pasta e filtros deste pedido (a resposta é guardada sob eles).
    const path = folder;
    const plain = !searching && filter === "all";
    try {
      const result = await api.mailList(service, path, 0, searched, filter, null, false, terms);
      if (seq !== listSeq) return false;
      const fresh = result.messages;
      // Atualização sozinha com mais levas na tela: troca só as mais novas e
      // mantém as antigas já carregadas (a lista vem por UID decrescente).
      const oldest = fresh.length ? fresh[fresh.length - 1].uid : Infinity;
      const tail = quiet && fresh.length >= PAGE ? messages.filter((m) => m.uid < oldest) : [];
      // Outra geração: as levas antigas não são da mesma pasta.
      const gen = result.validity ?? null;
      const same = gen === validity;
      // Geração trocada (pasta recriada no servidor, ou lista guardada sem
      // geração): as escolhidas e a mensagem aberta são UIDs de outra
      // geração e nunca podem ser usadas com a nova.
      if (!same) picked = [];
      if (selected !== null && messageGen !== gen) closeMessage();
      messages = same ? [...fresh, ...tail] : fresh;
      validity = gen;
      total = result.total;
      if (plain) recent.set(path, { path, total: result.total, messages: fresh, validity: gen });
      offline = false;
      void loadStored();
      if (plain && current?.role === "inbox") prefetchInbox();
      return true;
    } catch (err) {
      if (seq === listSeq && isOfflineMail(err)) {
        // Sem rede: a lista guardada continua, com o aviso e os ícones (R9).
        offline = true;
        void loadStored();
      }
      if (seq === listSeq && !quiet) error = errorMessage(err);
    } finally {
      if (seq === listSeq) loading = false;
    }
    return false;
  }

  /** Próxima leva ao rolar até perto do fim (spec 27). */
  async function loadMore() {
    if (more || loading || error || messages.length >= total) return;
    const seq = listSeq;
    const path = folder;
    more = true;
    moreError = "";
    try {
      const result = await api.mailList(service, path, messages.length, searched, filter, validity, false, terms);
      if (seq !== listSeq) return;
      // Mensagem nova no meio empurra as outras: a repetida não entra.
      const have = new Set(messages.map((m) => m.uid));
      const added = result.messages.filter((m) => !have.has(m.uid));
      messages = [...messages, ...added];
      // Nada novo: o total mudou no servidor; para de pedir.
      total = added.length ? result.total : messages.length;
    } catch (err) {
      if (seq !== listSeq) return;
      if (isStaleMail(err)) invalidate(path, err);
      else moreError = errorMessage(err);
    } finally {
      if (seq === listSeq) more = false;
    }
  }

  // Conta trocada: começa de novo, do guardado no disco se houver.
  let loadedFor = "";
  $effect(() => {
    const id = service.id;
    if (unset || noPassword || id === loadedFor) return;
    loadedFor = id;
    folders = [];
    folder = "INBOX";
    messages = [];
    validity = null;
    total = 0;
    recent = new Map();
    resetSearch();
    filter = "all";
    picked = [];
    closeMessage();
    void (async () => {
      const stored = await api.mailCached(service).catch(() => null);
      if (loadedFor !== id) return;
      if (stored?.folders.length && !folders.length) {
        folders = stored.folders;
        // Pedido da busca global ainda abrindo: fica na pasta dele.
        folder = stored.folders.some((f) => f.path === revealFolder)
          ? revealFolder!
          : (stored.folders.find((f) => f.role === "inbox")?.path ?? stored.folders[0].path);
      }
      for (const l of stored?.lists ?? []) recent.set(l.path, l);
      if (!messages.length && !searching) showRecent(folder);
      await loadFolders();
      if (loadedFor === id) await loadList();
      if (loadedFor === id) await loadCounts();
    })();
  });

  // Envios em espera (spec 16): e-mails devolvidos voltam ao editor. Ao abrir
  // o leitor da conta, busca os guardados no disco (falhas fora da vista,
  // sobras de uma sessão anterior); repetidos são ignorados pelo id.
  let unsentFor = "";
  $effect(() => {
    const id = service.id;
    if (unset || id === unsentFor) return;
    unsentFor = id;
    void startOutbox();
    loadUnsent(id).catch(() => {});
  });
  $effect(() => {
    if (paused || drafts.length >= MAX_DRAFTS || !outbox.returned.some((r) => r.id === service.id)) return;
    const r = takeReturned(service.id,x=>!x.draft.owner||matchesScope(service,x.draft.owner));
    if (!r) return;
    const d = r.draft;
    // Devolvido (desfeito, falhou): sempre numa aba daqui (spec 38, R4).
    openEditor({
      owner:d.owner,
      to: d.to.join(", "),
      cc: d.cc.join(", "),
      bcc: d.bcc.join(", "),
      subject: d.subject,
      body: d.body,
      bodyHtml: d.bodyHtml ?? null,
      inReplyTo: d.inReplyTo ?? null,
      references: d.references ?? [],
      replyFolder: d.replyFolder ?? null,
      replyUid: d.replyUid ?? null,
      replyValidity: d.replyValidity ?? null,
      attachments: d.attachments,
      draftToken: d.draftToken ?? null,
      replaces: d.replaces ?? null,
      receipt: d.receipt ?? false,
      delivery: d.delivery ?? false,
      from: d.from ?? null,
      remindDays: d.remindDays ?? null,
      unsaved: true,
      notice: r.notice,
      noticeError: r.error,
    }, true);
    releaseReturned(r);
  });
  let sentSeen = outbox.sent?.n ?? 0;
  $effect(() => {
    const done = outbox.sent;
    if (paused || !done || done.n === sentSeen) return;
    sentSeen = done.n;
    if (done.id !== service.id) return;
    ontoast(t("E-mail enviado."));
    if (current?.role === "sent") void loadList(true);
  });
  const waiting = $derived(outbox.pending.filter((p) => p.id === service.id));
  let now = $state(Date.now());
  $effect(() => {
    if (paused || !waiting.length) return;
    now = Date.now();
    const t = setInterval(() => (now = Date.now()), 250);
    return () => clearInterval(t);
  });
  let undoing = $state("");
  async function undo(holdId: string) {
    if (undoing) return;
    undoing = holdId;
    try {
      if (!(await undoSend(holdId))) ontoast(t("O e-mail já foi enviado."));
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      undoing = "";
    }
  }

  // O servidor avisou de mudança (contador mudou): atualiza a lista sem
  // piscar, se o usuário está vendo a primeira página da caixa.
  let lastUnread: number | null = null;
  let refreshTimer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    if (paused) {
      clearTimeout(refreshTimer);
      return;
    }
    const unread = service.unread;
    if (lastUnread !== null && unread !== lastUnread && !searching) {
      clearTimeout(refreshTimer);
      refreshTimer = setTimeout(() => loadList(true), 800);
    }
    lastUnread = unread;
  });
  $effect(() => () => clearTimeout(refreshTimer));

  // Clique num aviso: procura o assunto na Caixa de Entrada e abre se achar.
  // Da busca global (spec 47 R13) vem também a pasta (Caixa de Entrada ou
  // Enviados) em que a mensagem foi achada.
  let revealed = 0;
  /** Pasta do último pedido (não reativa): a primeira carga não a troca. */
  let revealFolder: string | null = null;
  $effect(() => {
    if (paused || !reveal || reveal.n === revealed || noPassword || unset) return;
    revealed = reveal.n;
    const owner = reveal.owner;
    if (owner && !matchesScope(service, owner)) return;
    const inbox = reveal.folder || (folders.find((f) => f.role === "inbox")?.path ?? "INBOX");
    revealFolder = reveal.folder || null;
    const subject = reveal.query;
    const uid = reveal.uid;
    folder = inbox;
    filter = "all";
    resetSearch();
    picked = [];
    shown = null;
    const bySubject = () => {
      // Uma pendência aponta para um UID específico. Se a geração mudou,
      // jamais ler outra mensagem só porque o assunto é igual.
      if (owner) {
        if (matchesScope(service, owner)) error = t("A mensagem mudou ou saiu da pasta. Atualize a central e escolha a mensagem novamente.");
        return;
      }
      query = searched = subject;
      void loadList().then((current) => {
        if (current && messages[0]) void openMessage(messages[0].uid);
      });
    };
    // Aviso de e-mail novo: abre a mensagem certa direto (spec 28), pelo UID
    // e pela geração da Caixa de Entrada em que o vigia a viu. A lista
    // atual vem antes: só com a mesma geração o UID vale; outra geração (ou
    // a mensagem já fora da caixa) procura pelo assunto.
    if (uid) {
      const gen = reveal.validity ?? null;
      const n = reveal.n;
      closeMessage();
      showRecent(inbox);
      void (async () => {
        // Outra leitura (a da troca de conta, a do contador) pode passar na
        // frente desta: então espera a dela com mais uma leitura.
        if (!(await loadList()) && revealed === n) await loadList();
        if (revealed !== n || folder !== inbox || searching || filter !== "all") return;
        if (owner && !matchesScope(service,owner)) return;
        if (validity !== gen) return bySubject();
        const result = await openMessage(uid, gen);
        if (revealed === n && (result === "error" || result === "stale")) bySubject();
      })();
    } else bySubject();
  });

  function chooseFolder(path: string) {
    showScheduled = false;
    if (path === folder && !searching) return void loadList();
    folder = path;
    resetSearch();
    filter = "all";
    picked = [];
    closeMessage();
    showRecent(path);
    void loadList().then((ok) => {
      if (ok) void loadCounts();
    });
  }

  function search(e?: SubmitEvent) {
    e?.preventDefault();
    searched = query.trim();
    terms = filled();
    picked = [];
    closeMessage();
    void loadList();
  }

  /** A mesma busca em outra pasta (spec 66, R3). */
  function searchIn(path: string) {
    folder = path;
    // As linhas da pasta anterior não valem nesta (os UIDs são de lá).
    messages = [];
    total = 0;
    validity = null;
    search();
  }

  function clearSearch() {
    resetSearch();
    picked = [];
    showRecent(folder);
    void loadList();
  }

  function chooseFilter(next: MailFilter) {
    if (next === filter) return;
    filter = next;
    picked = [];
    closeMessage();
    showRecent(folder);
    void loadList();
  }

  async function markAllRead() {
    const path = folder;
    try {
      await api.mailMarkAllRead(service, path);
      if (path === folder) messages = messages.map((m) => ({ ...m, seen: true }));
      bump(path, -(folders.find((f) => f.path === path)?.unseen ?? 0));
      ontoast(t("Todas marcadas como lidas."));
    } catch (err) {
      ontoast(errorMessage(err));
    }
  }

  function closeMessage() {
    pop = null;
    openSeq++;
    selected = null;
    message = null;
    messageGen = null;
    openError = "";
    openNeedsNet = false;
    confirmDelete = false;
  }

  // Mensagens já baixadas (abrir de novo ou a próxima da lista é na hora).
  const CACHE_MAX = 40;
  const PREFETCH_MAX = 400 * 1024;
  // Chave: pasta, geração da lista e UID (a mesma pasta recriada no
  // servidor não reaproveita o corpo de outra mensagem com o mesmo UID).
  const cache = new Map<string, MailMessage>();
  const keyOf = (path: string, gen: MailValidity, uid: number) => `${path}\u0000${gen ?? ""}\u0000${uid}`;
  const key = (uid: number) => keyOf(folder, validity, uid);
  function remember(view: MailMessage, k: string) {
    cache.delete(k);
    cache.set(k, view);
    // Conta os corpos sem serializar novamente todas as mensagens a cada abertura.
    trimCache(cache, CACHE_MAX, 16 * 1024 * 1024, (item) => stringBytes(item.text) + stringBytes(item.html ?? ""));
  }
  let prefetching = false;
  // Adiantamento em curso: abrir a mesma mensagem espera por ele em vez de
  // pedir de novo (a conexão faz um pedido por vez).
  const inflight = new Map<string, Promise<MailMessage>>();

  /** Baixa a próxima da lista sem marcar como lida, enquanto o usuário lê. */
  async function prefetchAfter(uid: number) {
    if (prefetching) return;
    const index = messages.findIndex((m) => m.uid === uid);
    const next = messages[index + 1];
    if (!next || next.size > PREFETCH_MAX || cache.has(key(next.uid))) return;
    const path = folder;
    const gen = validity;
    prefetching = true;
    const k = key(next.uid);
    const request = api.mailOpen(service, path, next.uid, gen, true, next.size);
    inflight.set(k, request);
    try {
      remember(await request, k);
    } catch {
      // Só adiantamento: abre normalmente depois.
    } finally {
      inflight.delete(k);
      prefetching = false;
    }
  }

  /** Rascunho da pasta Rascunhos: abre no editor para continuar (spec 18). */
  async function openDraft(uid: number) {
    const seq = ++openSeq;
    selected = uid;
    // Geração do pedido: a lista trocar de geração no meio o cancela.
    const gen = validity;
    messageGen = gen;
    openError = "";
    message = null;
    shown = null;
    // Rascunho de outro programa que já está numa aba: mostra a aba.
    const open = drafts.find((x) => x.start.replaces?.folder === folder && x.start.replaces?.uid === uid);
    if (open) {
      shown = open.key;
      return;
    }
    opening = true;
    const path = folder;
    try {
      const d = await api.mailOpenDraft(service, path, uid, gen);
      if (seq !== openSeq) return;
      // Rascunho do Papeo que já está numa aba (mesmo token): mostra a aba.
      const same = d.draftToken ? drafts.find((x) => x.token === d.draftToken) : undefined;
      if (same) {
        shown = same.key;
        return;
      }
      openEditor({
        to: d.to.join(", "),
        cc: d.cc.join(", "),
        bcc: d.bcc.join(", "),
        subject: d.subject,
        body: d.body,
        bodyHtml: d.bodyHtml,
        inReplyTo: d.inReplyTo,
        references: d.references,
        attachments: d.attachments,
        draftToken: d.draftToken,
        replaces: d.replaces,
        receipt: d.receipt ?? false,
        delivery: d.delivery ?? false,
        from: d.from ?? null,
        remindDays: d.remindDays ?? null,
      });
    } catch (err) {
      if (seq !== openSeq) return;
      if (isStaleMail(err)) invalidate(path, err);
      else openError = errorMessage(err);
    } finally {
      if (seq === openSeq) opening = false;
    }
  }

  /** Abre `uid` da pasta atual, na geração `gen` (a da lista, se não
   * vier). Diz como terminou: `cancel` se outra abertura/pasta passou na
   * frente. */
  async function openMessage(
    uid: number,
    gen: MailValidity = validity,
  ): Promise<"ok" | "stale" | "error" | "cancel"> {
    if (current?.role === "drafts") {
      await openDraft(uid);
      return "ok";
    }
    const seq = ++openSeq;
    // Pasta deste pedido: trocar de pasta enquanto ele corre não grava o
    // corpo sob a chave de outra pasta.
    const path = folder;
    const k = keyOf(path, gen, uid);
    // O resumo da lista só vale se ela é da mesma geração.
    const sameList = gen === validity;
    shown = null;
    selected = uid;
    // A geração vale já durante o pedido: uma lista de outra geração que
    // chegue no meio fecha (e cancela) esta abertura.
    messageGen = gen;
    openError = "";
    openNeedsNet = false;
    confirmDelete = false;
    const summary = sameList ? messages.find((m) => m.uid === uid) : undefined;
    // Imagens de fora: decide pela mensagem aberta (o mesmo remetente que o
    // aviso mostra), não pelo resumo da lista.
    showImages = false;
    const pending = inflight.get(k);
    if (pending) {
      message = null;
      opening = true;
      await pending.catch(() => {});
      if (seq !== openSeq) return "cancel";
    }
    const cached = cache.get(k);
    if (cached) {
      message = { ...cached, flagged: summary?.flagged ?? cached.flagged, seen: true };
      showImages = trusted(cached.from[0]?.email);
      opening = false;
      // Sem rede, a marca de lida não vai depois em segredo (R15).
      if (summary && !summary.seen && !offline) {
        messages = messages.map((m) => (m.uid === uid ? { ...m, seen: true } : m));
        bump(path, -1);
        api.mailSetFlag(service, path, [uid], "seen", true, gen).catch((err) => {
          if (isStaleMail(err)) invalidate(path, err);
        });
      }
      if (sameList) void prefetchAfter(uid);
      return "ok";
    }
    message = null;
    opening = true;
    try {
      const view = await api.mailOpen(service, path, uid, gen, false, summary?.size);
      // Cópia guardada (sem rede, R7): não fica no adiantamento da tela nem
      // marca como lida (R15).
      if (!view.offline) remember(view, k);
      if (seq !== openSeq || folder !== path) return "cancel";
      message = view;
      offline = !!view.offline;
      showImages = !view.offline && trusted(view.from[0]?.email);
      if (view.offline) return "ok";
      if (validity === gen) {
        if (summary && !summary.seen) bump(path, -1);
        messages = messages.map((m) => (m.uid === uid ? { ...m, seen: true } : m));
        void prefetchAfter(uid);
      }
      return "ok";
    } catch (err) {
      if (seq !== openSeq) return "cancel";
      if (isStaleMail(err)) {
        invalidate(path, err);
        return "stale";
      }
      if (isOfflineMail(err)) {
        // Não guardada: precisa de conexão (R8); a lista fica.
        offline = true;
        openNeedsNet = true;
        openError = t("Esta mensagem precisa de conexão para abrir.");
        return "error";
      }
      openError = errorMessage(err);
      return "error";
    } finally {
      if (seq === openSeq) opening = false;
    }
  }

  /** Caminho da pasta de um papel, como o backend escolhe. */
  function rolePath(target: string): string | undefined {
    const by = (r: MailRole) => folders.find((f) => f.role === r)?.path;
    if (target === "role:archive") return by("archive") ?? by("all");
    if (target === "role:junk") return by("junk");
    if (target === "role:inbox") return by("inbox");
    if (target === "role:trash") return by("trash");
    return target;
  }

  // Ação em mensagens: tira da lista na hora e abre a seguinte. Se o
  // servidor diz os UIDs novos no destino, o aviso oferece desfazer.
  // `action` recebe a geração da lista de onde as mensagens saíram.
  async function removeFromList(
    uids: number[],
    action: (gen: MailValidity) => Promise<MailMoved>,
    done: string,
    target?: string,
    gen: MailValidity = genOf(uids),
  ) {
    const gone = new Set(uids);
    const path = folder;
    uids.forEach((u) => cache.delete(keyOf(path, gen, u)));
    // Só mexe na lista se ela é da geração dos UIDs (senão os mesmos
    // números são outras mensagens).
    const inList = gen === validity;
    const before = messages;
    const index = inList ? listed.findIndex((m) => gone.has(m.uid)) : -1;
    // Não lidas que saem desta pasta e entram no destino (spec 40, R4).
    const unread = inList ? before.filter((m) => gone.has(m.uid) && !m.seen).length : 0;
    bump(path, -unread);
    bump(target && rolePath(target), unread);
    if (inList) messages = messages.filter((m) => !gone.has(m.uid));
    total = Math.max(0, total - (before.length - messages.length));
    picked = [];
    if (selected !== null && gone.has(selected)) {
      const next = inList ? listed[Math.min(index, listed.length - 1)] : undefined;
      if (next && uids.length === 1) void openMessage(next.uid);
      else closeMessage();
    }
    try {
      const moved = await action(gen);
      void endSnoozed(path, gen, gone);
      const back = target && rolePath(target);
      // Desfazer age nos UIDs do destino, com a geração dele (COPYUID).
      if (back && moved.uids.length === uids.length) {
        ontoast(done, {
          label: t("Desfazer"),
          run: () => {
            api
              .mailMove(service, back, moved.uids, path, moved.validity ?? null)
              .then(() => {
                if (folder === path) void loadList(true);
              })
              .catch((err) => failed(back, err));
          },
        });
      } else ontoast(done);
    } catch (err) {
      if (isStaleMail(err)) return invalidate(path, err);
      // Volta só as que saíram (outras mudanças no meio tempo ficam).
      if (inList && folder === path && validity === gen) {
        const removed = before.filter((m) => gone.has(m.uid) && !messages.some((x) => x.uid === m.uid));
        messages = [...messages, ...removed].sort((a, b) => b.uid - a.uid);
        total += removed.length;
      }
      ontoast(errorMessage(err));
    }
  }

  /** Geração dos UIDs de uma ação: a da mensagem aberta, se é só ela (pode
   * ter vindo de um aviso); senão a da lista (escolhidas, linhas). */
  function genOf(uids: number[]): MailValidity {
    return !picked.length && uids.length === 1 && uids[0] === selected ? messageGen : validity;
  }

  /** Alvo das ações: as escolhidas, senão a aberta. */
  function targets(uid?: number): number[] {
    if (uid === undefined && picked.length) return [...picked];
    if (uid !== undefined) return [uid];
    return selected !== null ? [selected] : [];
  }

  function remove(uid?: number) {
    const uids = targets(uid);
    if (!uids.length) return;
    // Excluir de vez, ou conversas (uma ou várias, spec 40, R13): confirma.
    if ((permanent || (uid === undefined && pickedThreads)) && !confirmDelete) {
      confirmDelete = true;
      return;
    }
    confirmDelete = false;
    const n = uids.length;
    const path = folder;
    void removeFromList(
      uids,
      (gen) => api.mailDelete(service, path, uids, gen),
      permanent
        ? n > 1 ? t("{n} excluídas de vez.", { n }) : t("Excluída de vez.")
        : n > 1 ? t("{n} movidas para a Lixeira.", { n }) : t("Movida para a Lixeira."),
      permanent ? undefined : "role:trash",
    );
  }

  function moveTo(uid: number | undefined, target: string, done: string) {
    const uids = targets(uid);
    if (!uids.length) return;
    const path = folder;
    void removeFromList(uids, (gen) => api.mailMove(service, path, uids, target, gen), done, target);
  }

  /** "Mover para…": menu com as outras pastas. */
  function chooseMove(e: MouseEvent, uid?: number) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    moveMenu = {
      x: r.left,
      y: r.bottom + 4,
      items: folders
        .filter((f) => f.path !== folder)
        .map((f) => ({
          label: "\u2003".repeat(Math.min(f.depth, 4)) + folderName(f),
          icon: f.role ? ROLE_ICON[f.role] : Folder,
          run: () => moveTo(uid, f.path, t("Movida para {pasta}.", { pasta: folderName(f) })),
        })),
    };
  }

  // ---- Seleção de várias (spec 28)

  /** Ponto de partida do Shift (a última clicada sem Shift). */
  let anchor: number | null = null;
  /** Ponta móvel do Shift com as setas. */
  let cursor: number | null = null;

  // Exclusão definitiva armada vale só para o que estava escolhido.
  $effect(() => {
    void picked;
    void selected;
    confirmDelete = false;
  });

  function pick(e: MouseEvent, uid: number): boolean {
    if (e.shiftKey) {
      const from = anchor ?? selected;
      const a = listed.findIndex((m) => m.uid === from);
      const b = listed.findIndex((m) => m.uid === uid);
      if (a < 0 || b < 0) return false;
      picked = listed.slice(Math.min(a, b), Math.max(a, b) + 1).map((m) => m.uid);
      cursor = uid;
      return true;
    }
    if (e.metaKey || e.ctrlKey) {
      const base = picked.length ? picked : selected !== null ? [selected] : [];
      picked = base.includes(uid) ? base.filter((u) => u !== uid) : [...base, uid];
      anchor = cursor = uid;
      return true;
    }
    anchor = cursor = uid;
    return false;
  }

  /** Shift+seta: estende a seleção sem abrir (abrir marcaria como lida). */
  function extend(step: 1 | -1) {
    const from = cursor ?? selected;
    const at = listed.findIndex((m) => m.uid === from);
    const next = listed[at + step];
    if (!next) return;
    if (anchor === null) anchor = from;
    pick(new MouseEvent("click", { shiftKey: true }), next.uid);
  }

  function clickItem(e: MouseEvent, uid: number) {
    pop = null;
    if (pick(e, uid)) return;
    picked = [];
    void openMessage(uid);
  }

  async function markPicked(flag: "seen" | "flagged", on: boolean) {
    const uids = [...picked];
    const set = new Set(uids);
    const path = folder;
    const gen = validity;
    // O valor de antes de cada uma, para desfazer só esta marcação.
    const was = new Map(messages.filter((m) => set.has(m.uid)).map((m) => [m.uid, m[flag]]));
    messages = messages.map((m) => (set.has(m.uid) ? { ...m, [flag]: on } : m));
    if (flag === "seen") {
      const changed = [...was.values()].filter((v) => v !== on).length;
      bump(path, on ? -changed : changed);
    }
    try {
      await api.mailSetFlag(service, path, uids, flag, on, gen);
    } catch (err) {
      if (isStaleMail(err)) return invalidate(path, err);
      // Volta só a marca destas (o que chegou ou mudou no meio tempo fica).
      if (folder === path && validity === gen) {
        messages = messages.map((m) =>
          was.has(m.uid) && m[flag] === on ? { ...m, [flag]: was.get(m.uid)! } : m,
        );
      }
      ontoast(errorMessage(err));
    }
  }

  // ---- Arrastar para uma pasta (spec 28)

  const DRAG_TYPE = "application/x-papeo-mail";
  let dropOn = $state<string | null>(null);

  function dragStart(e: DragEvent, uid: number) {
    const uids = picked.includes(uid) ? [...picked] : [uid];
    e.dataTransfer?.setData(DRAG_TYPE, JSON.stringify({ id: service.id, folder, uids, validity }));
    if (e.dataTransfer) e.dataTransfer.effectAllowed = "move";
  }

  function dragOver(e: DragEvent, path: string) {
    if (path === folder || !e.dataTransfer?.types.includes(DRAG_TYPE)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "move";
    dropOn = path;
  }

  function drop(e: DragEvent, f: MailFolder) {
    dropOn = null;
    const raw = e.dataTransfer?.getData(DRAG_TYPE);
    if (!raw) return;
    e.preventDefault();
    try {
      const data = JSON.parse(raw) as { id: string; folder: string; uids: number[]; validity?: MailValidity };
      if (data.id !== service.id || data.folder !== folder || f.path === folder) return;
      // Arrastado de uma lista de outra geração: não vale mais.
      if ((data.validity ?? null) !== validity) return;
      const uids = data.uids.filter((u) => messages.some((m) => m.uid === u));
      if (!uids.length) return;
      const path = folder;
      void removeFromList(
        uids,
        (gen) => api.mailMove(service, path, uids, f.path, gen),
        t("Movida para {pasta}.", { pasta: folderName(f) }),
        f.path,
        validity,
      );
    } catch {
      // Arrasto de outra coisa: ignora.
    }
  }

  // ---- Imagens de remetentes confiáveis (spec 28), só neste computador

  const TRUST_KEY = "papeo.mail.trustedImages";
  const TRUST_MAX = 500;
  function trustList(): string[] {
    try {
      const all = JSON.parse(localStorage.getItem(TRUST_KEY) ?? "{}") as Record<string, string[]>;
      return Array.isArray(all[service.id]) ? all[service.id] : [];
    } catch {
      return [];
    }
  }
  // svelte-ignore state_referenced_locally
  let trustedList = $state<string[]>(trustList());
  $effect(() => {
    void service.id;
    trustedList = trustList();
  });
  function trusted(email: string | undefined): boolean {
    return !!email && trustedList.includes(email.toLowerCase());
  }
  function setTrust(email: string, on: boolean) {
    const e = email.toLowerCase();
    const next = trustedList.filter((x) => x !== e);
    if (on) next.unshift(e);
    trustedList = next.slice(0, TRUST_MAX);
    try {
      const all = JSON.parse(localStorage.getItem(TRUST_KEY) ?? "{}") as Record<string, string[]>;
      all[service.id] = trustedList;
      localStorage.setItem(TRUST_KEY, JSON.stringify(all));
    } catch {
      // Sem armazenamento: vale só nesta sessão.
    }
    showImages = on;
  }

  // ---- Confirmação de leitura (spec 56)

  let receiptBusy = $state(false);

  /** Envia (ou não) a confirmação pedida pela mensagem aberta; nos dois
   * casos o aviso some e o servidor guarda que foi respondido. */
  async function answerReceipt(send: boolean) {
    const m = message;
    if (!m?.receiptTo || receiptBusy) return;
    const path = folder;
    const gen = messageGen;
    const k = keyOf(path, gen, m.uid);
    receiptBusy = true;
    try {
      const notice = await api.mailReceipt(scopeOf(service), path, m.uid, gen, send);
      const kept = cache.get(k);
      if (kept) cache.set(k, { ...kept, receiptTo: null });
      if (message?.uid === m.uid && messageGen === gen && folder === path) message = { ...message, receiptTo: null };
      // Com texto: já estava respondida, ou pode ter saído sem resposta
      // do servidor. O aviso some nos dois casos.
      if (notice) ontoast(notice);
      else if (send) ontoast(t("Confirmação de leitura enviada."));
    } catch (err) {
      if (isStaleMail(err)) return invalidate(path, err);
      ontoast(errorMessage(err));
    } finally {
      receiptBusy = false;
    }
  }

  // ---- Convite de reunião (spec 69)

  let inviteBusy = $state(false);
  async function answerInvite(answer: InvitationAnswer) {
    const m = message;
    if (!m?.invitation?.reply || inviteBusy) return;
    const path = folder;
    const gen = messageGen;
    const k = keyOf(path, gen, m.uid);
    const owner = scopeOf(service);
    inviteBusy = true;
    try {
      const notice = await api.mailInvitationReply(service, path, m.uid, gen, answer);
      if (!matchesScope(service, owner)) return;
      // Em dúvida não marca: a pessoa decide se responde de novo.
      if (!notice) {
        const mark = (v: MailMessage): MailMessage => ({
          ...v,
          invitation: v.invitation?.reply
            ? { ...v.invitation, reply: { ...v.invitation.reply, status: answer.toUpperCase() } }
            : v.invitation,
        });
        const kept = cache.get(k);
        if (kept) cache.set(k, mark(kept));
        if (message?.uid === m.uid && messageGen === gen && folder === path) message = mark(message);
      }
      ontoast(notice ?? t("Resposta enviada a quem convidou."));
    } catch (err) {
      if (isStaleMail(err)) return invalidate(path, err);
      ontoast(errorMessage(err));
    } finally {
      inviteBusy = false;
    }
  }

  // ---- Convite na agenda e nas tarefas (spec 74)

  let calendarBusy = $state(false);
  async function toCalendar() {
    const m = message;
    if (!m || calendarBusy) return;
    const path = folder;
    calendarBusy = true;
    try {
      const opened = await api.mailInvitationCalendar(service, path, m.uid, messageGen);
      ontoast(opened ? t("Confirme no programa de calendário que abriu.") : t("Nenhum programa abriu o evento. O arquivo está em Downloads."));
    } catch (err) {
      if (isStaleMail(err)) return invalidate(path, err);
      ontoast(errorMessage(err));
    } finally {
      calendarBusy = false;
    }
  }
  async function rememberEvent() {
    const inv = message?.invitation;
    const task = inv && eventTask(inv, t("(sem título)"));
    if (!task) return;
    try {
      await api.saveTask(null, task);
      ontoast(t("Lembrete criado em Tarefas."));
    } catch (err) {
      ontoast(errorMessage(err));
    }
  }

  // ---- Descadastrar (List-Unsubscribe, spec 28)

  function unsubscribe(target: string) {
    if (/^https?:/i.test(target)) {
      void api.openUrl(target);
      return;
    }
    openEditor(mailtoStart(target));
  }

  async function toggle(m: MailSummary, flag: "seen" | "flagged", gen: MailValidity = genOf([m.uid])) {
    const on = !m[flag];
    const path = folder;
    const inList = gen === validity;
    if (inList) messages = messages.map((x) => (x.uid === m.uid ? { ...x, [flag]: on } : x));
    if (inList && flag === "seen") bump(path, on ? -1 : 1);
    if (message?.uid === m.uid && messageGen === gen && flag === "flagged") message = { ...message, flagged: on };
    try {
      await api.mailSetFlag(service, path, [m.uid], flag, on, gen);
    } catch (err) {
      if (isStaleMail(err)) return invalidate(path, err);
      if (inList && folder === path && validity === gen) {
        messages = messages.map((x) => (x.uid === m.uid ? { ...x, [flag]: !on } : x));
      }
      ontoast(errorMessage(err));
    }
  }

  function markUnread() {
    if (picked.length) return void markPicked("seen", false);
    const m = messages.find((x) => x.uid === selected);
    if (!m) return;
    // Geração da mensagem aberta, capturada antes de fechá-la.
    void toggle({ ...m, seen: true }, "seen", messageGen);
    closeMessage();
  }

  // Tipos que a janela de anexos mostra (`attachment_view` no núcleo): só
  // para o atalho de espaço escolher qual abrir; quem decide é o backend.
  const VIEWABLE = /\.(pdf|png|jpe?g|gif|webp|bmp|mp4|mp3|m4a|wav|txt|docx?|xls[xm]?|pptx?|od[tsp]|rtf|csv|pages|numbers|key|heic|heif|tiff?|mov)$/i;
  let viewing = $state<number | null>(null);

  /** Abre o anexo na janela de visualização; tipo sem visualização é salvo. */
  /** Transcreve o anexo de áudio da mensagem aberta (spec 59). */
  function transcribeAttachment(index: number, ticket: number): Promise<string> {
    if (!message) return Promise.reject(t("Mensagem não encontrada."));
    return api.mailTranscribe(scopeOf(service), folder, message.uid, index, messageGen, ticket);
  }

  async function openAttachment(index: number) {
    if (!message || viewing !== null) return;
    viewing = index;
    const path = folder;
    try {
      const shown = await api.mailPreviewAttachment(scopeOf(service), path, message.uid, index, messageGen);
      if (!shown) await saveAttachment(index);
    } catch (err) {
      failed(path, err);
    } finally {
      viewing = null;
    }
  }

  /** Espaço com a mensagem aberta: o primeiro anexo que dá para ver. */
  function spaceKey(e: KeyboardEvent) {
    if (e.key !== " " || e.repeat || e.metaKey || e.ctrlKey || e.altKey || e.defaultPrevented) return;
    if (!message || composing) return;
    const el = e.target as HTMLElement | null;
    if (el?.closest("input, textarea, select, button, a, [contenteditable], [role='dialog'], dialog")) return;
    if (document.querySelector("[role='dialog'], dialog[open]")) return;
    const first = message.attachments.find((a) => VIEWABLE.test(a.name));
    if (!first) return;
    e.preventDefault();
    void openAttachment(first.index);
  }

  async function saveAttachment(index: number) {
    if (!message) return;
    const from = folder;
    try {
      const path = await api.mailSaveAttachment(scopeOf(service), from, message.uid, index, messageGen);
      const name = path.split(/[\\/]/).pop() ?? path;
      ontoast(t("Anexo salvo: {nome}", { nome: name }), { label: t("Mostrar na pasta"), run: () => void api.mailRevealFile(path) });
    } catch (err) {
      failed(from, err);
    }
  }

  let savingAll = $state(false);

  /** Todos os anexos numa pasta em Downloads (spec 24). */
  async function saveAll() {
    if (!message || savingAll) return;
    savingAll = true;
    const from = folder;
    try {
      const m = message;
      const indices = m.attachments.map((a) => a.index);
      const dir = await api.mailSaveAttachments(scopeOf(service), from, m.uid, indices, m.subject, messageGen);
      const name = dir.split(/[\\/]/).pop() ?? dir;
      ontoast(t("{n} anexos salvos em {pasta}", { n: m.attachments.length, pasta: name }), {
        label: t("Mostrar na pasta"),
        run: () => void api.mailRevealFile(dir),
      });
    } catch (err) {
      failed(from, err);
    } finally {
      savingAll = false;
    }
  }

  function copied(email: string) {
    ontoast(t("Endereço copiado: {endereco}", { endereco: email }));
  }

  // ---- Escrever

  const me = $derived((service.mail?.user ?? "").toLowerCase());
  // Assinatura acima do texto citado (spec 16, R10).
  const signature = $derived(service.mail?.signature ? `\n\n-- \n${service.mail.signature}` : "");

  function reply(all: boolean, suggestion = "") {
    if (!message) return;
    const start=replyStart(message, all, { me, aliases: service.mail?.aliases, signature, folder, gen: messageGen });
    if(suggestion)start.body=suggestion+(start.body??"");
    openEditor(start);
  }

  let forwarding = $state(false);

  /** Encaminha com os anexos da original (spec 42, R27–R29): os guardados
   * valem sem rede; os que não vierem aparecem no editor com a razão. */
  async function forward() {
    if (!message || forwarding) return;
    const m = message;
    if (!m.attachments.length) {
      openEditor(forwardStart(m, signature));
      return;
    }
    if (composeMode === "tab" && drafts.length >= MAX_DRAFTS) {
      ontoast(t("Feche um dos e-mails em edição antes de abrir outro."));
      return;
    }
    forwarding = true;
    // A conta pode mudar durante a busca (a mesma tela serve a outra conta):
    // o resultado da anterior é descartado.
    const owner = scopeOf(service);
    try {
      // Pelo tamanho conhecido: o que passaria de 25 MB nem é pedido.
      const { indices, tooBig } = forwardPick(m.attachments, FORWARD_MAX_BYTES);
      const got = indices.length ? await api.mailForwardAttachments(owner, folder, m.uid, indices, messageGen) : [];
      if (!matchesScope(service, owner)) return;
      const big = t("Os anexos passam de 25 MB.");
      const all = [...got, ...tooBig.map((index) => ({ index, name: null, data: null, missing: big }))];
      openEditor({ ...forwardStart(m, signature, forwardFiles(m.attachments, all, errorMessage, t("Anexo não encontrado."))), owner });
    } catch (err) {
      if (!matchesScope(service, owner)) return;
      const reason = errorMessage(err);
      openEditor(forwardStart(m, signature, { unavailable: m.attachments.map((a) => ({ name: a.name, reason })) }));
    } finally {
      forwarding = false;
    }
  }

  function compose(to = "") {
    openEditor({ to, body: signature });
  }

  function sent(key: number, queued: boolean) {
    dropDraft(key);
    if (queued) return; // A barra de espera mostra; o aviso vem no fim.
    ontoast(t("E-mail enviado."));
    if (current?.role === "sent") void loadList(true);
  }

  /** Teclado na lista agrupada (spec 40, R12): setas passam pelas linhas,
   * Enter expande ou recolhe a conversa, `Esc` recolhe. */
  function threadKey(e: KeyboardEvent): boolean {
    if (!rows || !threads || e.shiftKey) return false;
    const at = rows.findIndex((r) => (r.thread ? r.thread.key === threadOn : !threadOn && r.uid === selected));
    const owner = (uid: number | null) => (uid === null ? undefined : threads!.find((th) => th.messages.length > 1 && th.uids.includes(uid)));
    const go = (r: (typeof rows)[number] | undefined) => {
      if (!r) return;
      if (r.thread) {
        selectThread(r.thread);
      } else {
        anchor = cursor = r.uid;
        picked = [];
        void openMessage(r.uid);
      }
    };
    if (e.key === "ArrowDown" || e.key === "j") {
      e.preventDefault();
      go(rows[at + 1] ?? rows[0]);
      return true;
    }
    if (e.key === "ArrowUp" || e.key === "k") {
      e.preventDefault();
      go(rows[at - 1]);
      return true;
    }
    if (e.key === "Enter" || e.key === "ArrowRight" || e.key === "ArrowLeft") {
      const th = threadOn ? threads.find((x) => x.key === threadOn) : undefined;
      if (!th) return false;
      e.preventDefault();
      setExpanded(th, e.key === "Enter" ? !isExpanded(th) : e.key === "ArrowRight");
      return true;
    }
    if (e.key === "Escape") {
      const th = threadOn ? threads.find((x) => x.key === threadOn) : owner(selected);
      if (!th || !isExpanded(th)) return false;
      e.preventDefault();
      setExpanded(th, false);
      closeMessage();
      selectThread(th);
      return true;
    }
    return false;
  }

  function listKey(e: KeyboardEvent) {
    if (composing || (e.target as HTMLElement).closest("input, textarea")) return;
    if (threadKey(e)) return;
    const index = listed.findIndex((m) => m.uid === selected);
    if (e.key === "ArrowDown" || e.key === "j") {
      e.preventDefault();
      if (e.shiftKey) return extend(1);
      const next = listed[index + 1] ?? listed[0];
      if (next) {
        anchor = cursor = next.uid;
        picked = [];
        void openMessage(next.uid);
      }
    } else if (e.key === "ArrowUp" || e.key === "k") {
      e.preventDefault();
      if (e.shiftKey) return extend(-1);
      const prev = listed[index - 1];
      if (prev) {
        anchor = cursor = prev.uid;
        picked = [];
        void openMessage(prev.uid);
      }
    } else if ((e.key === "Delete" || e.key === "Backspace") && (selected !== null || picked.length)) {
      e.preventDefault();
      remove();
    } else if (e.key === "a" && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      picked = listed.map((m) => m.uid);
    }
  }

  // ---- Mensagem em outra janela e impressão (spec 55)

  /** Abre a mensagem aberta numa janela própria; com `print`, já imprimindo. */
  async function openWindow(print: boolean) {
    if (!message) return;
    try {
      await api.mailViewWindow(scopeOf(service), { folder, gen: messageGen, message, showImages, print });
    } catch (err) {
      ontoast(errorMessage(err));
    }
  }

  function popItem(e: MouseEvent, uid: number) {
    // Ctrl ou Shift + clique escolhem mensagens; rascunho continua no editor.
    if (e.metaKey || e.ctrlKey || e.shiftKey || current?.role === "drafts") return;
    if (message?.uid === uid && selected === uid) {
      pop = null;
      void openWindow(false);
      return;
    }
    // Ainda chegando (o clique já pediu): abre quando esse pedido terminar.
    pop = selected === uid && opening ? { uid, seq: openSeq } : null;
  }
  $effect(() => {
    const uid = message?.uid;
    if (uid == null || !pop) return;
    const wanted = pop;
    pop = null;
    if (wanted.uid === uid && wanted.seq === openSeq) void openWindow(false);
  });

  /** Ctrl+P (⌘P): imprime a mensagem aberta, não a tela do Papeo (R4). Com
   * a mensagem à vista, a tecla nunca chega à impressão do navegador. */
  function printKey(e: KeyboardEvent): boolean {
    if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || e.key.toLowerCase() !== "p") return false;
    if (!message || composing || e.defaultPrevented) return false;
    if (document.querySelector("[role='dialog'], dialog[open]")) return false;
    e.preventDefault();
    if (!e.repeat) void openWindow(true);
    return true;
  }

  /** Lista de atalhos (spec 75). */
  let keysOpen = $state(false);
  /** Atalhos de teclado do leitor (spec 28). */
  function shortcut(e: KeyboardEvent) {
    if (printKey(e)) return;
    if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey || e.repeat) return;
    if (composing || unset || noPassword || moveMenu || folderMenu) return;
    const el = e.target as HTMLElement | null;
    if (el?.closest?.("input, textarea, select, [contenteditable]")) return;
    if (document.querySelector("[role='dialog'], dialog[open]")) return;
    const act = (run: () => void) => {
      e.preventDefault();
      run();
    };
    const any = picked.length > 0 || selected !== null;
    switch (e.key) {
      case "/":
        return act(() => searchInput?.focus());
      case "?":
        return act(() => (keysOpen = true));
      case "e":
        if (offline) return;
        if (any && hasArchive && current?.role !== "archive" && current?.role !== "all")
          act(() => moveTo(undefined, "role:archive", t("Arquivada.")));
        return;
      case "#":
        if (any && !offline) act(() => remove());
        return;
      case "r":
        if (message && !picked.length) act(() => reply(false));
        return;
      case "a":
        if (message && !picked.length) act(() => reply(true));
        return;
      case "f":
        if (message && !picked.length) act(forward);
        return;
      case "s":
        if (offline) return;
        if (picked.length) act(() => markPicked("flagged", true));
        else if (message) {
          const m = messages.find((x) => x.uid === message!.uid);
          if (m) act(() => toggle(m, "flagged"));
        }
        return;
      case "u":
        if (any && !offline) act(markUnread);
        return;
      case "Escape":
        if (picked.length) act(() => (picked = []));
        return;
    }
  }

  function windowKey(e: KeyboardEvent) {
    if (!focused) return;
    spaceKey(e);
    shortcut(e);
  }
</script>

<svelte:window onkeydown={windowKey} />

{#snippet draftTabs()}
  <MailDraftTabs {drafts} {shown} onback={() => (shown = null)} onshow={showDraft} />
{/snippet}

<div class="reader">
  {#if unset}
    <div class="notice">
      <Mail size={26} />
      <p>
        <strong>{service.name}</strong>
        {t("pode abrir direto no leitor do Papeo, pelo IMAP: mais leve que o site, que só carrega quando você pedir.")}
      </p>
      <div class="actions">
        <button class="btn btn-primary" onclick={onconfigure}>
          {service.kind === "outlook" ? t("Entrar com a Microsoft") : t("Configurar e-mail")}
        </button>
        <button class="btn" onclick={onsite}><Globe size={15} /> {t("Usar o site")}</button>
      </div>
    </div>
  {:else if noPassword}
    <div class="notice">
      <CircleAlert size={22} />
      <p>{t("A senha do e-mail de")} <strong>{service.name}</strong> {t("não está salva neste computador.")}</p>
      <div class="actions">
        <button class="btn btn-primary" onclick={onconfigure}>{t("Configurar e-mail")}</button>
        <button class="btn" onclick={onsite}><Globe size={15} /> {t("Abrir no site")}</button>
      </div>
    </div>
  {:else}
    <MailFolderBar
      {folders}
      {folder}
      unread={service.unread}
      mailStatus={service.mailStatus}
      bind:dropOn
      oncompose={() => compose()}
      onchoose={chooseFolder}
      ondragover={dragOver}
      ondrop={drop}
      onsignature={() => (signing = true)}
      onaliases={() => (aliasing = true)}
      onrules={() => (ruling = true)}
      {onsite}
      scheduled={scheduledList.length}
      scheduledOn={showScheduled}
      scheduledWarn={schedWarn}
      canManage={!offline}
      onmenu={(at, f) => (folderMenu = { ...at, folder: f })}
      onscheduled={() => {
        showScheduled = true;
        closeMessage();
      }}
    />

    {#if showScheduled && scheduledList.length}
      <MailScheduledList
        items={scheduledList}
        {autostart}
        busy={schedBusy}
        onback={() => chooseFolder(folders.find((f) => f.role === "inbox")?.path ?? "INBOX")}
        onsendnow={(s) => schedAction(s, "now")}
        onedit={(s) => schedAction(s, "edit")}
        oncancel={(s) => schedAction(s, "cancel")}
      />
    {:else}
    <MailList
      onfoldermenu={offline || !current ? undefined : (at) => (folderMenu = { ...at, folder: current ?? null })}
      {folders}
      {folder}
      {current}
      messages={listed}
      total={total - (messages.length - listed.length)}
      hidden={messages.length - listed.length}
      {selected}
      {loading}
      {error}
      {more}
      {moreError}
      {searching}
      {filter}
      {hasArchive}
      {hasJunk}
      {permanent}
      {confirmDelete}
      wholeThread={threadOn !== null}
      bind:query
      bind:picked
      bind:searchInput
      bind:advanced
      oncompose={() => compose()}
      onsignature={() => (signing = true)}
      onaliases={() => (aliasing = true)}
      onrules={() => (ruling = true)}
      {onsite}
      onchoosefolder={chooseFolder}
      onsearch={search}
      onclearsearch={clearSearch}
      onmarkallread={markAllRead}
      onrefresh={() => loadFolders(true).then(() => loadList())}
      onchoosefilter={chooseFilter}
      onmove={(target, done) => moveTo(undefined, target, done)}
      onremove={() => remove()}
      onchoosemove={(e) => chooseMove(e)}
      onmarkpicked={markPicked}
      onkeydown={listKey}
      onretry={() => loadList()}
      {offline}
      stored={(uid) => storedKeys.has(`${folder}\u0000${validity ?? ""}\u0000${uid}`)}
      onloadmore={loadMore}
      ondragstart={dragStart}
      ondragend={() => (dropOn = null)}
      onclickitem={clickItem}
      onpopitem={popItem}
      ontoggleflag={(m) => toggle(m, "flagged")}
      {threads}
      expanded={isExpanded}
      {threadOn}
      grouping={mailThreads}
      account={service.mail?.user ?? service.name}
      accountUnread={service.unread}
      onclickthread={clickThread}
      ontogglethreads={toggleThreads}
    >
      {#snippet searchPanel()}
        <MailSearch
          {service}
          {folders}
          {folder}
          {query}
          {filter}
          {offline}
          bind:terms={asking}
          onsearch={() => search()}
          onclear={clearSearch}
          onfolder={searchIn}
        />
      {/snippet}
      {#snippet snoozedPanel()}
        <MailSnoozed back={naps.back} asleep={naps.waiting} {selected} onopen={openSnoozed} onend={endSnooze} />
      {/snippet}
      {#if drafts.length}{@render draftTabs()}{/if}
    </MailList>
    {/if}

    <section class="view" aria-label={t("Mensagem")}>
      <!-- Editores em abas (spec 38): todos montados, só o da vez à vista;
           ler outra mensagem não fecha nem salva às pressas. -->
      {#each drafts as d (d.key)}
        <div class="draft" hidden={shown !== d.key}>
          <MailComposer
            {service}
            start={d.start}
            {undoSecs}
            onclose={() => dropDraft(d.key)}
            onsent={(queued) => sent(d.key, queued)}
            onpopout={(next) => popOutDraft(d.key, next)}
            onmeta={(m) => draftMeta(d.key, m)}
            onscheduled={(at) => scheduledDone(d.key, at)}
            ondraftsaved={() => {
              if (current?.role === "drafts") void loadList(true);
            }}
          />
        </div>
      {/each}
      {#if composing}
        <!-- O editor à vista ocupa a área. -->
      {:else if opening}
        {@const s = messages.find((x) => x.uid === selected)}
        {#if s}
          <div class="scroll">
            <header class="head">
              <h2>{s.subject || t("(sem assunto)")}</h2>
              <div class="meta">
                <span class="from"><strong>{who(s.from)}</strong></span>
                <span class="date">{new Date(s.date * 1000).toLocaleString(locale(), { dateStyle: "medium", timeStyle: "short" })}</span>
              </div>
            </header>
            <div class="placeholder"><LoaderCircle size={18} class="spin" /></div>
          </div>
        {:else}
          <div class="placeholder"><LoaderCircle size={20} class="spin" /></div>
        {/if}
      {:else if openError}
        <div class="placeholder error" class:offline={openNeedsNet} role="alert">
          {openError}
          {#if openNeedsNet && selected !== null}
            {@const uid = selected}
            <button class="btn" onclick={() => void loadList(true).then(() => openMessage(uid))}>{t("Tentar de novo")}</button>
          {/if}
        </div>
      {:else if message}
        {@const m = message}
        <MailMessageView
          message={m}
          account={service}
          follow={messageGen ? {service, folder, validity: messageGen} : undefined}
          role={current?.role}
          {hasArchive}
          {hasJunk}
          {permanent}
          {confirmDelete}
          hasPicked={picked.length > 0}
          {viewing}
          {savingAll}
          {forwarding}
          bind:showImages
          {trusted}
          onclose={closeMessage}
          onreply={reply}
          onforward={forward}
          onmove={moveTo}
          onremove={remove}
          onchoosemove={chooseMove}
          onmarkunread={markUnread}
          ontoggleflag={(uid) => {
            const s = messages.find((x) => x.uid === uid);
            if (s) void toggle(s, "flagged");
          }}
          oncompose={compose}
          oncopied={copied}
          onunsubscribe={unsubscribe}
          onsaveall={saveAll}
          onopenattachment={openAttachment}
          onsaveattachment={saveAttachment}
          ontranscribe={transcribeAttachment}
          ontrust={setTrust}
          onshortcut={shortcut}
          onwindow={() => openWindow(false)}
          onprint={() => openWindow(true)}
          {receiptBusy}
          onreceipt={answerReceipt}
          {inviteBusy}
          oninvite={answerInvite}
          {calendarBusy}
          oncalendar={toCalendar}
          onremember={rememberEvent}
          onsnooze={current?.role === "inbox" && messageGen !== null
            ? () => (snoozing = { message: m, folder, gen: messageGen! })
            : undefined}
          {offline}
          onretry={() => {
            const uid = message?.uid;
            if (uid != null) void loadList(true).then(() => openMessage(uid));
          }}
        />
      {:else}
        <div class="placeholder">
          <Mail size={28} />
          <span>{total ? (total === 1 ? t("{n} mensagem", { n: total }) : t("{n} mensagens", { n: total })) : ""}</span>
        </div>
      {/if}
      {#if drafts.length}{@render draftTabs()}{/if}
    </section>
  {/if}
  {#if waiting.length}
    <MailSending {waiting} {now} {undoing} onundo={undo} />
  {/if}
</div>

{#if moveMenu}
  <ContextMenu x={moveMenu.x} y={moveMenu.y} items={moveMenu.items} maxX={window.innerWidth} onclose={() => (moveMenu = null)} />
{/if}
{#if folderMenu}
  <MailFolderMenu {service} at={folderMenu} {ontoast} onchanged={(c) => void folderChanged(c)} onclose={() => (folderMenu = null)} />
{/if}
{#if keysOpen}
  <ShortcutsDialog lock modes onclose={() => (keysOpen = false)} />
{/if}
{#if snoozing}
  <MailSnooze subject={snoozing.message.subject || t("(sem assunto)")} onsnooze={snooze} onclose={() => (snoozing = null)} />
{/if}
{#if ruling}
  <MailRulesDialog
    {service}
    {folders}
    {offline}
    ontoast={(text) => ontoast(text)}
    onapplied={rulesApplied}
    onclose={() => (ruling = false)}
  />
{/if}
{#if signing}<SignatureDialog {service} onclose={() => (signing = false)} />{/if}
{#if aliasing}<MailAliasesDialog {service} onclose={() => (aliasing = false)} />{/if}
<style>
  .reader {
    position: absolute;
    inset: 0;
    display: grid;
    grid-template-columns: 200px minmax(260px, 360px) 1fr;
    background: var(--bg);
    color: var(--text);
    min-height: 0;
  }
  .notice {
    grid-column: 1 / -1;
    align-self: center;
    justify-self: center;
    max-width: 420px;
    text-align: center;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    color: var(--text-muted);
  }
  .notice .actions {
    display: flex;
    gap: 8px;
  }
  .error {
    color: var(--danger);
  }
  .error.offline {
    color: var(--warn-text);
  }
  .view {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  /* Editores em abas (spec 38). */
  .draft {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .draft[hidden] {
    display: none;
  }
  .placeholder {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    color: var(--text-faint);
    font-size: 13px;
    padding: 20px;
    text-align: center;
  }
  /* Cabeçalho do resumo enquanto a mensagem abre (o da mensagem aberta é de
     `mail/MailMessage.svelte`). */
  .scroll {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow-y: auto;
  }
  .head {
    padding: 16px 20px 10px;
  }
  .head h2 {
    margin: 0 0 10px;
    font-size: 18px;
    line-height: 1.3;
    overflow-wrap: anywhere;
  }
  .meta {
    display: flex;
    gap: 10px;
    justify-content: space-between;
    align-items: baseline;
    flex-wrap: wrap;
    font-size: 13.5px;
  }
  .head .from {
    min-width: 0;
  }
  .date {
    font-size: 12px;
    color: var(--text-faint);
    white-space: nowrap;
  }
  .reader :global(.spin) {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .reader :global(.spin) {
      animation: none;
    }
  }
  /* Janela estreita: pastas somem; lista ou mensagem ocupam a tela. */
  @container reader (max-width: 980px) {
    .reader {
      grid-template-columns: minmax(240px, 320px) 1fr;
    }
  }
  @container reader (max-width: 700px) {
    .reader {
      grid-template-columns: 1fr;
    }
    /* `>`: a barra de formatação do editor escondido também é `.toolbar`. */
    .reader:has(.view > :global(.toolbar)) > :global(.list),
    .reader:has(.view .draft:not([hidden])) > :global(.list) {
      display: none;
    }
    .reader:not(:has(.view > :global(.toolbar))):not(:has(.view .draft:not([hidden]))) .view {
      display: none;
    }
  }
</style>
