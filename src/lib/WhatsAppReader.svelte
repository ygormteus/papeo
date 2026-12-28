<script lang="ts" module>
  /** Conversas em que o celular já disse que não há mais antigas (spec 54,
   *  R4): não pergunta de novo enquanto o app estiver aberto. */
  const phoneExhausted = new Set<string>();
</script>

<script lang="ts">
  import { matchesScope, type AccountScope } from "./communication/records";
  import AssistButton from "./communication/AssistButton.svelte";
  import FollowButton from "./communication/FollowButton.svelte";
  import {
    AlarmClock,
    Archive,
    ArrowLeft,
    AudioLines,
    Ban,
    Bell,
    BellOff,
    Check,
    CheckCheck,
    CircleAlert,
    CircleDashed,
    Clock,
    Contact,
    Copy,
    Download,
    Ellipsis,
    EllipsisVertical,
    Eraser,
    EyeOff,
    FileText,
    Forward,
    Globe,
    Info,
    Link as LinkIcon,
    ListChecks,
    LoaderCircle,
    Lock,
    LockOpen,
    Mail,
    MapPin,
    Megaphone,
    MessageCircle,
    MessageSquarePlus,
    Mic,
    Paperclip,
    Pencil,
    Phone,
    Pin,
    PinOff,
    Play,
    QrCode,
    Reply,
    Search,
    Send,
    Smartphone,
    Smile,
    SmilePlus,
    Star,
    StarOff,
    Tag,
    Timer,
    Trash,
    Trash2,
    TriangleAlert,
    Unlink,
    Upload,
    User,
    UserRound,
    Users,
    UsersRound,
    Video,
    X,
  } from "@lucide/svelte";
  import ChannelFeed from "./whatsapp/ChannelFeed.svelte";
  import ChannelsPanel from "./whatsapp/ChannelsPanel.svelte";
  import ChatInfo from "./whatsapp/ChatInfo.svelte";
  import CommunitiesPanel from "./whatsapp/CommunitiesPanel.svelte";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import EmojiPicker from "./whatsapp/EmojiPicker.svelte";
  import JoinGroup from "./whatsapp/JoinGroup.svelte";
  import LabelDialog from "./whatsapp/LabelDialog.svelte";
  import LabelsPanel from "./whatsapp/LabelsPanel.svelte";
  import NewGroup from "./whatsapp/NewGroup.svelte";
  import PhotoViewer from "./whatsapp/PhotoViewer.svelte";
  import PollCreate from "./whatsapp/PollCreate.svelte";
  import Profile from "./whatsapp/Profile.svelte";
  import StatusPanel from "./whatsapp/StatusPanel.svelte";
  import ContextMenu from "./ContextMenu.svelte";
  import Modal from "./Modal.svelte";
  import PendingFiles from "./PendingFiles.svelte";
  import { PENDING_MAX, addPending, filesOf, pasteIsHere, pastedFiles, sendName } from "./pendingFiles";
  import { canLabel, canTranscribe, labelNames, labelsOf } from "./whatsapp/labels";
  import { quickTimes } from "./tasks";
  import { onDestroy, tick, untrack } from "svelte";
  import { open as pickFile } from "@tauri-apps/plugin-dialog";
  import { locale, t, tk } from "./i18n.svelte";
  import HistoryMode from "./HistoryMode.svelte";
  import HistoryRow from "./HistoryRow.svelte";
  let fullHistory = $state(false);
  import { deferBubble } from "./deferBubble";
  import { mediaBlob, observeMedia, photoPreview, stringBytes, trimCache } from "./mediaCache";
  import { pieces, size, when } from "./mail/format";
  import { callLabel, chatTitle, duration, ephemeralLabel, kindLabel, phoneOf, preview, summary, withMentions } from "./whatsapp/format";
  import {
    api,
    errorMessage,
    holdUpdate,
    onWaChats,
    onWaCleared,
    onWaGroup,
    onWaLabels,
    onWaMessage,
    onWaOlder,
    onWaPresence,
    onWaRemoved,
    onWaState,
    onWaTranscribe,
    type MenuItem,
    type ServiceView,
    type WaChat,
    type WaChatAction,
    type WaChatChange,
    type WaChannel,
    type WaChatInfo,
    type WaFound,
    type WaGeo,
    type WaGroupPreview,
    type WaLabel,
    type WaLink,
    type WaLocked,
    type WaMemberAction,
    type WaMemberFailure,
    type WaMsg,
    type WaMsgAction,
    type WaParticipant,
    type WaPresence,
    type WaProfile,
    type WaProfileChange,
  } from "./api";

  // WhatsApp pelo leitor do Papeo (spec 52): vincular como aparelho
  // conectado, conversas guardadas neste computador, texto, arquivos,
  // citações, reações e fotos. Chamadas abrem o site.
  let {
    service,
    reveal,
    onsite,
    oncall,
    ontoast,
  }: {
    service: ServiceView;
    /** Conversa a abrir (clique num aviso); muda a cada pedido. */
    reveal: { chat: string; message?: string | null; owner?: AccountScope; n: number } | null;
    onsite: () => void;
    /** Ligação de voz pelo leitor (spec 53); sem ela (janela separada), o
     * botão abre o site. */
    oncall?: (chat: string) => void;
    ontoast: (text: string, action?: { label: string; run: () => void }) => void;
  } = $props();

  /** Mensagens por pedido (o mesmo `PAGE` do backend). */
  const PAGE = 50;
  const QUICK = ["👍", "❤️", "😂", "😮", "😢", "🙏"];

  // ---- Vincular (R8, R9)

  let link = $state<WaLink>({ phase: "unlinked", expired: false, loggedOut: false });
  let linkReady = $state(false);
  const paired = $derived(link.phase === "connecting" || link.phase === "connected" || link.phase === "offline");
  /** Aviso de cliente não oficial lido nesta tela (R8). */
  let accepted = $state(false);
  let byPhone = $state(false);
  let phone = $state("");
  let linkError = $state("");
  let linkBusy = $state(false);

  $effect(() => {
    const id = service.id;
    let gone = false;
    let heard = false;
    let stop: (() => void) | undefined;
    void onWaState((r) => {
      if (r.id !== id) return;
      heard = true;
      link = r.link;
      linkReady = true;
    }).then((un) => (gone ? un() : (stop = un)));
    api
      .waState(id)
      .then((l) => {
        // Um evento que chegou antes da resposta é mais novo que ela.
        if (!gone && !heard) link = l;
      })
      .catch((err) => {
        if (!gone) linkError = errorMessage(err);
      })
      .finally(() => {
        if (!gone) linkReady = true;
      });
    return () => {
      gone = true;
      stop?.();
    };
  });

  async function startLink() {
    linkError = "";
    const verify = link.phase === "interrupted";
    const number = !verify && byPhone ? phone.trim() : "";
    if (!verify && byPhone && !number) {
      linkError = t("Informe o número do celular com o código do país.");
      return;
    }
    linkBusy = true;
    try {
      await api.waLink(service.id, number || undefined, verify);
    } catch (err) {
      linkError = errorMessage(err);
    } finally {
      linkBusy = false;
    }
  }

  function cancelLink() {
    api.waLinkCancel(service.id).catch((err) => ontoast(errorMessage(err)));
  }

  function useSite() {
    api.waUseSite(service.id).catch((err) => ontoast(errorMessage(err)));
  }

  // "Desvincular" pede confirmação na própria tela (apaga as conversas).
  let confirmUnlink = $state(false);
  let unlinking = $state(false);
  async function unlink() {
    unlinking = true;
    try {
      await api.waUnlink(service.id);
      confirmUnlink = false;
      accepted = false;
      ontoast(t("WhatsApp desvinculado deste computador."));
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      unlinking = false;
    }
  }

  // ---- Abas: conversas, status, canais e comunidades (R60–R66)

  type Tab = "chats" | "status" | "channels" | "communities";
  const TABS = [
    { id: "chats", label: tk("Conversas"), icon: MessageCircle },
    { id: "status", label: tk("Status"), icon: CircleDashed },
    { id: "channels", label: tk("Canais"), icon: Megaphone },
    { id: "communities", label: tk("Comunidades"), icon: UsersRound },
  ] as const;
  let tab = $state<Tab>("chats");
  let channels = $state<WaChannel[]>([]);
  let channelPictures = $state<Record<string, string>>({});
  let channelId = $state<string | null>(null);
  let channelsPanel = $state<ChannelsPanel>();
  const channel = $derived(channels.find((c) => c.jid === channelId) ?? null);

  function selectTab(next: Tab) {
    if (next === tab) return;
    // A conversa aberta não fica escondida atrás de outra aba.
    if (next !== "chats" && chatId) closeChat();
    if (next !== "channels") channelId = null;
    tab = next;
  }
  function tabKeys(e: KeyboardEvent) {
    const at = TABS.findIndex((x) => x.id === tab);
    const to = e.key === "ArrowRight" ? at + 1 : e.key === "ArrowLeft" ? at - 1 : e.key === "Home" ? 0 : e.key === "End" ? TABS.length - 1 : -1;
    if (to < 0) return;
    e.preventDefault();
    selectTab(TABS[(to + TABS.length) % TABS.length].id);
    void tick().then(() => document.getElementById(`wa-tab-${tab}`)?.focus());
  }
  /** "Abrir" de um grupo da comunidade: volta à aba Conversas e abre a conversa. */
  async function openFromCommunity(target: string) {
    selectTab("chats");
    view = "chats";
    filter = "";
    if (!chats.some((c) => c.id === target)) await loadChats();
    await openChat(target);
  }

  // ---- Conversas (R11)

  let chats = $state<WaChat[]>([]);
  let chatsError = $state("");
  let filter = $state("");
  /** Lista à mostra: conversas, "Arquivadas" (R26) ou "Trancadas" (R28). */
  let view = $state<"chats" | "archived" | "locked">("chats");
  const shown = $derived.by(() => {
    const q = filter.trim().toLowerCase();
    // A busca vê também as arquivadas; trancadas só dentro de "Trancadas".
    const base = chats.filter((c) =>
      view === "locked" ? c.locked : !c.locked && (q ? true : c.archived === (view === "archived")),
    );
    if (q) {
      const digits = q.replace(/\D/g, "");
      return base.filter(
        (c) => chatTitle(c).toLowerCase().includes(q) || (digits.length >= 3 && (c.phone ?? "").includes(digits)),
      );
    }
    if (view !== "chats") return base;
    // Fixadas no topo, na ordem em que foram fixadas (R27).
    return [...base].sort((a, b) => (a.pinned ?? Infinity) - (b.pinned ?? Infinity));
  });
  const archivedCount = $derived(chats.filter((c) => c.archived && !c.locked).length);
  const archivedUnread = $derived(chats.some((c) => c.archived && !c.locked && (c.unread > 0 || c.markedUnread)));

  let linkGeneration = 0;
  async function loadChats() {
    if (!paired) return;
    const generation = linkGeneration;
    try {
      const list = await api.waChats(service.id);
      if (generation !== linkGeneration || !paired) return;
      // A conversa aberta sumiu da lista (juntada à do número quando o
      // WhatsApp revela o LID, ou apagada): volta à lista em vez de ficar
      // numa conversa que não recebe mais nada.
      const vanished = !!chatId && chats.some((c) => c.id === chatId) && !list.some((c) => c.id === chatId);
      chats = list;
      chatsError = "";
      if (vanished) closeChat();
      void loadLocked();
      // Chegou mensagem com a conversa aberta e a janela sem foco (ou
      // noutra janela): lida agora, se a pessoa está olhando.
      if (chatId && list.some((c) => c.id === chatId && c.unread > 0)) markRead();
    } catch (err) {
      if (generation === linkGeneration && paired) chatsError = errorMessage(err);
    }
  }

  // O histórico chega em lotes: um pedido só por rajada de avisos.
  let chatsTimer: ReturnType<typeof setTimeout> | undefined;
  function reloadChats() {
    clearTimeout(chatsTimer);
    chatsTimer = setTimeout(() => void loadChats(), 150);
  }

  let loadedFor = "";
  $effect(() => {
    const key = `${service.id}\u0000${paired}`;
    if (key === loadedFor) return;
    loadedFor = key;
    linkGeneration++;
    if (paired) {
      void loadChats();
    } else {
      clearTimeout(chatsTimer);
      clearTimeout(lockedTimer);
      chats = [];
      chatsError = "";
      locked = { count: 0, unread: 0, open: false, method: "none" };
      view = "chats";
      menu = confirming = forwarding = labelEdit = profile = null;
      labelsOpen = newChatOpen = pollOpen = profileOpen = groupOpen = joinOpen = unlockAsk = false;
      unlockPin = "";
      people = {};
      avatarAsked.clear();
      avatars = {};
      channelPictures = {};
      closeChat();
      channelId = null;
      channels = [];
      tab = "chats";
    }
  });

  $effect(() => {
    const id = service.id;
    let gone = false;
    const offs: (() => void)[] = [];
    const keep = (p: Promise<() => void>) => void p.then((un) => (gone ? un() : offs.push(un)));
    keep(
      onWaChats((r) => {
        if (r.id === id && paired) reloadChats();
      }),
    );
    keep(
      onWaMessage((r) => {
        if (r.id === id && r.chat === chatId) receive(r.msg);
      }),
    );
    keep(
      onWaRemoved((r) => {
        if (r.id !== id || r.chat !== chatId) return;
        messages = messages.filter((m) => m.id !== r.msg);
        if (editing?.id === r.msg) cancelEdit();
        if (replyTo?.id === r.msg) replyTo = null;
      }),
    );
    keep(
      onWaCleared((r) => {
        if (r.id === id && r.chat === chatId) void refreshMessages();
      }),
    );
    keep(
      onWaLabels((r) => {
        if (r.id === id && paired) reloadLabels();
      }),
    );
    keep(
      onWaTranscribe((r) => {
        if (r.id !== id) return;
        // O andamento vale também para a transcrição pedida em outra janela
        // desta conta; o fim libera a tela, qualquer que seja o desfecho.
        hearing = r.end ? null : { chat: r.chat, msg: r.msg, done: r.done, total: r.total };
      }),
    );
    keep(
      onWaPresence((r) => {
        if (r.id === id) onPresence(r);
      }),
    );
    keep(
      onWaOlder((r) => {
        if (r.id === id) phoneAnswered(r);
      }),
    );
    // Outra pessoa mudou o grupo aberto (R59): os dados abertos recarregam.
    keep(
      onWaGroup((r) => {
        if (r.id === id && r.chat === chatId && infoOpen && !infoBusy) void loadInfo();
      }),
    );
    return () => {
      gone = true;
      clearTimeout(chatsTimer);
      clearTimeout(labelsTimer);
      offs.forEach((f) => f());
    };
  });

  function initials(name: string) {
    const parts = name
      .replace(/[^\p{L}\p{N}\s]/gu, "")
      .trim()
      .split(/\s+/)
      .filter(Boolean);
    return ((parts[0]?.[0] ?? "") + (parts.length > 1 ? (parts.at(-1)?.[0] ?? "") : "")).toUpperCase() || "#";
  }

  // Fotos dos contatos e grupos (R24), pedidas quando aparecem na tela.
  let avatars = $state<Record<string, string>>({});
  const avatarAsked = new Set<string>();
  const avatarVisible = new Set<string>();
  function askAvatar(chat: string) {
    if (avatars[chat] || avatarAsked.has(chat) || link.phase !== "connected") return;
    avatarAsked.add(chat);
    const generation = linkGeneration;
    api
      .waAvatar(service.id, chat)
      .then((data) => {
        if (generation === linkGeneration && paired && data) avatars = { ...avatars, [chat]: data };
      })
      .catch(() => {})
      // Sem foto (ou sem conexão): pode pedir de novo quando voltar à tela;
      // o backend guarda a resposta por uma hora.
      .finally(() => { if (generation === linkGeneration) avatarAsked.delete(chat); });
  }
  function avatarOf(node: HTMLElement, chat: string) {
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting)) {
        avatarVisible.add(chat);
        askAvatar(chat);
      } else {
        avatarVisible.delete(chat);
      }
    });
    observer.observe(node);
    return {
      destroy: () => {
        observer.disconnect();
        avatarVisible.delete(chat);
      },
    };
  }
  // Conectou com a lista já na tela: pede as fotos visíveis.
  $effect(() => {
    if (link.phase === "connected") untrack(() => avatarVisible.forEach(askAvatar));
    else if (link.phase === "unlinked") untrack(() => (avatars = {}));
  });

  // ---- Conversa aberta (R12, R14)

  let chatId = $state<string | null>(null);
  const chat = $derived(chats.find((c) => c.id === chatId) ?? null);
  let messages = $state<WaMsg[]>([]);
  let loadingChat = $state(false);
  let chatError = $state("");
  let more = $state(false);
  let olderBusy = $state(false);
  let chatSeq = 0;
  let scroller: HTMLDivElement | undefined = $state();

  // Mensagens antigas do celular (spec 54, R1 a R4), acima das guardadas.
  const PHONE_WAIT = 30_000;
  let phoneAsk = $state<"idle" | "asking" | "silent" | "none" | "error">("idle");
  let phoneError = $state("");
  let phoneTimer: ReturnType<typeof setTimeout> | undefined;
  // Foto aberta por cima da conversa (R10 a R13); `from` recebe o foco ao fechar.
  let viewing = $state<{ photos: WaMsg[]; start: number; from: string } | null>(null);

  function closeChat() {
    clearTimeout(readTimer);
    stopComposing();
    chatSeq++;
    if (chatId) api.waOpen(service.id, null).catch(() => {});
    chatId = null;
    messages = [];
    chatError = "";
    draft = "";
    resetChatExtras();
  }

  /** Citação, edição, seletor de reação e mídia carregada da conversa anterior. */
  function resetChatExtras() {
    replyTo = null;
    pending = [];
    editing = null;
    savedDraft = "";
    starredOnly = false;
    picking = null;
    audio = {};
    videos = {};
    visuals = {};
    typingNow = null;
    online = null;
    clearTimeout(typingTimer);
    closeSearch();
    closeInfo();
    clearTimeout(phoneTimer);
    phoneAsk = chatId && phoneExhausted.has(phoneKey(chatId)) ? "none" : "idle";
    phoneError = "";
    viewing = null;
    emojiOpen = false;
    mentionQuery = null;
    picked = [];
    stopRecording(false);
  }

  function atBottom() {
    if (!scroller) return true;
    return scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 80;
  }

  function toBottom() {
    requestAnimationFrame(() => {
      if (scroller) scroller.scrollTop = scroller.scrollHeight;
    });
  }

  async function openChat(next: string) {
    if (next === chatId) return;
    clearTimeout(readTimer);
    stopComposing();
    const seq = ++chatSeq;
    chatId = next;
    messages = [];
    chatError = "";
    draft = "";
    resetChatExtras();
    more = false;
    loadingChat = true;
    // O backend não conta como não lida o que chega nesta conversa à vista.
    api.waOpen(service.id, next).catch(() => {});
    try {
      const list = await api.waMessages(service.id, next);
      if (seq !== chatSeq) return;
      // Mensagens que chegaram durante o pedido ficam.
      const have = new Set(list.map((m) => m.id));
      messages = [...list, ...messages.filter((m) => !have.has(m.id))];
      more = list.length >= PAGE;
      toBottom();
      markRead();
    } catch (err) {
      if (seq === chatSeq) chatError = errorMessage(err);
    } finally {
      if (seq === chatSeq) loadingChat = false;
    }
  }

  /** Mensagem nova ou alterada (reação, edição, apagada) da conversa aberta. */
  function receive(msg: WaMsg) {
    const at = messages.findIndex((m) => m.id === msg.id);
    if (at >= 0) {
      messages = messages.map((m, i) => (i === at ? msg : m));
      return;
    }
    const stick = atBottom() || msg.fromMe;
    messages = [...messages, msg];
    if (stick) toBottom();
  }

  /** Anteriores ao rolar até o topo (mantém a posição). */
  let olderTask: Promise<boolean> | null = null;
  /** Carrega a página anterior; `false` se falhou. */
  function loadOlder(): Promise<boolean> {
    if (!chatId || !more || !messages.length) return Promise.resolve(true);
    olderTask ??= fetchOlder(chatId, messages[0].id).finally(() => (olderTask = null));
    return olderTask;
  }

  async function fetchOlder(current: string, before: string): Promise<boolean> {
    const seq = chatSeq;
    olderBusy = true;
    try {
      const list = await api.waMessages(service.id, current, before);
      if (seq !== chatSeq) return false;
      const height = scroller?.scrollHeight ?? 0;
      const have = new Set(messages.map((m) => m.id));
      messages = [...list.filter((m) => !have.has(m.id)), ...messages];
      more = list.length >= PAGE;
      requestAnimationFrame(() => {
        if (scroller) scroller.scrollTop += scroller.scrollHeight - height;
      });
      return true;
    } catch (err) {
      ontoast(errorMessage(err));
      return false;
    } finally {
      olderBusy = false;
    }
  }

  function nearTop(node: HTMLElement) {
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) void loadOlder();
      },
      { root: node.closest(".messages"), rootMargin: "300px 0px 0px 0px" },
    );
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }

  function phoneKey(chat: string) {
    return `${service.id}\u0000${chat}`;
  }

  /** Pede ao celular as 50 anteriores à mais antiga guardada (R1); a
   *  resposta chega por `onWaOlder`. Sem resposta em 30 s, não repete (R3). */
  async function askPhone() {
    const current = chatId;
    if (!current || phoneAsk === "asking" || more || olderTask || starredOnly || searchOpen || !messages.length) return;
    if (phoneExhausted.has(phoneKey(current))) return void (phoneAsk = "none");
    const seq = chatSeq;
    phoneAsk = "asking";
    phoneError = "";
    clearTimeout(phoneTimer);
    phoneTimer = setTimeout(() => {
      if (seq === chatSeq && phoneAsk === "asking") phoneAsk = "silent";
    }, PHONE_WAIT);
    try {
      await api.waOlder(service.id, current);
    } catch (err) {
      if (seq !== chatSeq) return;
      clearTimeout(phoneTimer);
      phoneAsk = "error";
      phoneError = errorMessage(err);
    }
  }

  /** O celular respondeu (R1, R4): as que entraram vêm da loja como as
   *  guardadas, mantendo o trecho que a pessoa lê. */
  function phoneAnswered(r: { chat: string; added: number; received: number; noMore: boolean }) {
    const key = phoneKey(r.chat);
    // Lote só de repetidas (dois pedidos com a mesma âncora) não é o fim.
    if (r.noMore || r.received === 0) phoneExhausted.add(key);
    if (r.chat !== chatId) return;
    clearTimeout(phoneTimer);
    const seq = chatSeq;
    const settle = () => {
      if (seq === chatSeq) phoneAsk = phoneExhausted.has(key) ? "none" : "idle";
    };
    if (r.added > 0 && messages.length) {
      // O topo segue "carregando" até a página entrar: a troca da área pela
      // página acontece de uma vez, e `fetchOlder` mantém o trecho lido.
      phoneAsk = "asking";
      olderTask ??= fetchOlder(r.chat, messages[0].id).finally(() => (olderTask = null));
      void olderTask.finally(settle);
    } else settle();
  }

  /** Perto do topo, sem mais guardadas: pergunta ao celular (só parado). */
  function phoneNear(node: HTMLElement) {
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting) && phoneAsk === "idle") void askPhone();
      },
      { root: node.closest(".messages"), rootMargin: "300px 0px 0px 0px" },
    );
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }

  // Clicar na citação leva à mensagem citada, carregando as anteriores até
  // ela (no máximo 10 blocos) quando ainda não está na tela.
  let flashId = $state<string | null>(null);
  let flashTimer: ReturnType<typeof setTimeout> | undefined;
  let jumping = false;
  async function jumpTo(id: string, quiet = false, pages = 10): Promise<boolean> {
    if (jumping) return false;
    const seq = chatSeq;
    jumping = true;
    try {
      for (let n = 0; n < pages && more && !messages.some((m) => m.id === id); n++) {
        const before = messages.length;
        await loadOlder();
        if (seq !== chatSeq || messages.length === before) break;
      }
      if (seq !== chatSeq) return false;
      if (messages.some((m) => m.id === id)) flashId = id;
      await tick();
      await new Promise((r) => requestAnimationFrame(r));
      const el = [...(scroller?.querySelectorAll<HTMLElement>("[data-msg]") ?? [])].find((e) => e.dataset.msg === id);
      if (!el) {
        if (!quiet) ontoast(t("A mensagem citada não está guardada neste computador."));
        return false;
      }
      el.scrollIntoView({ block: "center", behavior: "smooth" });
      flashId = id;
      clearTimeout(flashTimer);
      flashTimer = setTimeout(() => (flashId = null), 2500);
      return true;
    } finally {
      jumping = false;
    }
  }

  let readTimer: ReturnType<typeof setTimeout> | undefined;
  /** Zera as não lidas da conversa aberta (só com a janela em foco). */
  function markRead() {
    clearTimeout(readTimer);
    const current = chatId;
    if (!current) return;
    readTimer = setTimeout(() => {
      if (current !== chatId || !document.hasFocus()) return;
      if (!chats.some((c) => c.id === current && c.unread > 0)) return;
      chats = chats.map((c) => (c.id === current ? { ...c, unread: 0 } : c));
      api.waRead(service.id, current).catch(() => {});
    }, 600);
  }
  $effect(() => () => {
    clearTimeout(readTimer);
    clearTimeout(flashTimer);
    clearTimeout(phoneTimer);
    stopComposing();
    stopRecording(false);
    chatSeq++;
    // Conversa fechada junto com o leitor: o que chegar volta a contar.
    api.waOpen(service.id, null).catch(() => {});
  });
  // Mensagens que chegaram com a janela sem foco: lidas quando ela volta.
  // A lista que falhou (app bloqueado numa janela separada) volta também.
  $effect(() => {
    const back = () => {
      markRead();
      if (chatsError && paired) void loadChats();
    };
    window.addEventListener("focus", back);
    return () => window.removeEventListener("focus", back);
  });

  // Clique num aviso: abre a conversa.
  let revealed = 0;
  $effect(() => {
    if (!reveal || reveal.n === revealed || !paired) return;
    revealed = reveal.n;
    if (reveal.owner && !matchesScope(service, reveal.owner)) return;
    const jump = reveal.message;
    const central = !!reveal.owner;
    const target = reveal.chat;
    void untrack(async () => {
      // Fora da lista com trancadas fechadas: pede "Trancadas" primeiro
      // (com a lista e a situação atuais).
      if (!chats.some((c) => c.id === target)) {
        await loadChats();
        await loadLocked();
      }
      if (central && !chats.some((c) => c.id === target && !c.locked)) return;
      if (!chats.some((c) => c.id === target) && locked.count && !locked.open) {
        pendingLocked = target;
        await openLocked();
        return;
      }
      await openChat(target);
      if (jump && chatId === target) void jumpTo(jump);
    });
  });

  // ---- Escrever

  let draft = $state("");
  let sending = $state(false);
  let field: HTMLTextAreaElement | undefined = $state();

  let replyTo = $state<WaMsg | null>(null);

  async function sendDraft() {
    if (editing) return void saveEdit();
    if (pending.length) return void sendPending();
    if (!chatId || sending || !draft.trim()) return;
    const text = draft;
    const current = chatId;
    const reply = replyTo;
    const mentioned = picked;
    const cited = resolveMentions(text);
    sending = true;
    // O texto sai do campo já: o que for digitado durante o envio é o
    // próximo rascunho.
    draft = "";
    replyTo = null;
    picked = [];
    mentionQuery = null;
    typingSent = 0;
    clearTimeout(idleTimer);
    autosize();
    // "Enviando" (R41) até o WhatsApp aceitar.
    const temp: WaMsg = {
      id: `pending-${Date.now()}`,
      fromMe: true,
      ts: Math.floor(Date.now() / 1000),
      kind: "text",
      text: text.trim(),
      pending: true,
      quote: reply ? { id: reply.id, sender: reply.sender, text: reply.text ?? "", kind: reply.kind } : null,
    };
    messages = [...messages, temp];
    toBottom();
    try {
      const sent = await api.waSend(service.id, current, cited.text, reply?.id ?? null, cited.mentions);
      if (current !== chatId) return;
      messages = messages.filter((m) => m.id !== temp.id);
      receive(sent);
      toBottom();
    } catch (err) {
      if (current === chatId) messages = messages.filter((m) => m.id !== temp.id);
      // Não enviou: o texto volta (antes do que já foi digitado depois).
      if (current === chatId) {
        draft = draft.trim() ? `${text}\n${draft}` : text;
        replyTo ??= reply;
        // As menções voltam com o texto.
        picked = [...mentioned.filter((x) => !picked.some((y) => y.jid === x.jid)), ...picked];
        void tick().then(autosize);
        ontoast(errorMessage(err));
      } else {
        // Já noutra conversa: o texto não volta ao campo, mas não se perde.
        ontoast(errorMessage(err), {
          label: t("Copiar o texto"),
          run: () =>
            void navigator.clipboard.writeText(text).then(
              () => ontoast(t("Copiado")),
              // Sem a área de transferência: o texto aparece no aviso.
              () => ontoast(text),
            ),
        });
      }
    } finally {
      sending = false;
      field?.focus();
    }
  }

  function keydown(e: KeyboardEvent) {
    // Sugestões de "@" (R43): setas, Enter ou Tab escolhem, Esc fecha.
    if (mentionQuery !== null && suggestions.length) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const step = e.key === "ArrowDown" ? 1 : suggestions.length - 1;
        mentionIndex = (mentionIndex + step) % suggestions.length;
        return;
      }
      if ((e.key === "Enter" || e.key === "Tab") && !e.isComposing) {
        e.preventDefault();
        pickMention(suggestions[mentionIndex] ?? suggestions[0]);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        mentionQuery = null;
        return;
      }
    }
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      void sendDraft();
    } else if (e.key === "Escape" && editing) {
      cancelEdit();
    } else if (e.key === "Escape" && pending.length && !uploading) {
      pending = [];
    } else if (e.key === "Escape" && replyTo) {
      replyTo = null;
    }
  }

  function startReply(m: WaMsg) {
    if (editing) cancelEdit();
    replyTo = m;
    picking = null;
    field?.focus();
  }

  // Enviar arquivo (R20): foto (o texto escrito vira a legenda) ou documento.
  let uploading = $state(false);
  async function attach() {
    if (!chatId || uploading) return;
    // A conversa de quando a pessoa pediu: trocar de conversa com o seletor
    // aberto não manda o arquivo para a outra.
    const current = chatId;
    const chosen = await pickFile({ multiple: true, directory: false }).catch(() => null);
    const paths = (Array.isArray(chosen) ? chosen : typeof chosen === "string" ? [chosen] : []).slice(0, PENDING_MAX);
    if (!paths.length || current !== chatId || uploading) return;
    // Legenda só numa foto sozinha.
    const photo = paths.length === 1 && /\.(jpe?g|png|webp)$/i.test(paths[0]);
    const caption = photo ? draft.trim() : "";
    const reply = replyTo;
    uploading = true;
    try {
      for (const [i, path] of paths.entries()) {
        const sent = await api.waUpload(service.id, current, path, i === 0 ? caption || null : null, i === 0 ? (reply?.id ?? null) : null);
        if (current !== chatId) return;
        receive(sent);
        toBottom();
      }
      if (caption) {
        draft = "";
        void tick().then(autosize);
      }
      if (replyTo === reply) replyTo = null;
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      uploading = false;
    }
  }

  /** Arquivos arrastados ou colados (R47): esperam na prévia até a pessoa
   * confirmar; trocar de conversa esvazia a espera. */
  let pending = $state<File[]>([]);
  function queueFiles(files: File[]) {
    if (!chatId || !files.length || editing || recording || link.phase !== "connected") return;
    const r = addPending(pending, files);
    pending = r.kept;
    if (r.tooBig) ontoast(t("Arquivo grande demais (o limite é 100 MB)."));
    if (r.overflow) ontoast(t("Dá para enviar até {n} arquivos de uma vez.", { n: PENDING_MAX }));
    field?.focus();
  }

  /** Envia os da espera, um depois do outro; devolve os que não foram (o
   * que falhou e os seguintes), para a pessoa tentar de novo. */
  async function sendFiles(files: File[]): Promise<File[]> {
    if (!chatId || !files.length) return files;
    if (uploading) {
      ontoast(t("Espere o envio em andamento terminar."));
      return files;
    }
    if (link.phase !== "connected") {
      ontoast(t("Sem conexão com o WhatsApp; os arquivos continuam aqui."));
      return files;
    }
    const current = chatId;
    const photo = files.length === 1 && /^image\/(jpeg|png|webp)$/.test(files[0].type);
    const caption = photo ? draft.trim() : "";
    const reply = replyTo;
    uploading = true;
    let done = 0;
    try {
      for (const f of files) {
        const name = sendName(f, t("Imagem colada"), new Date());
        const bytes = new Uint8Array(await f.arrayBuffer());
        const sent = await api.waUploadBytes(service.id, current, name, bytes, {
          caption: done === 0 ? caption || null : null,
          quote: done === 0 ? (reply?.id ?? null) : null,
        });
        done++;
        // Trocou de conversa no meio: o resto segue para a conversa onde
        // os arquivos foram postos, sem mexer na tela da nova.
        if (current !== chatId) continue;
        receive(sent);
        toBottom();
      }
      if (current !== chatId) return [];
      if (caption) {
        draft = "";
        void tick().then(autosize);
      }
      if (replyTo === reply) replyTo = null;
      return [];
    } catch (err) {
      const left = files.slice(done);
      if (current !== chatId) {
        // A prévia daquela conversa já saiu da tela: diz o que faltou.
        ontoast(t("{n} arquivos não foram enviados: {erro}", { n: left.length, erro: errorMessage(err) }));
        return [];
      }
      ontoast(errorMessage(err));
      // O primeiro já saiu com a citação: a nova tentativa não repete.
      if (done > 0 && replyTo === reply) replyTo = null;
      return left;
    } finally {
      uploading = false;
    }
  }

  /** "Enviar" da prévia (ou Enter): os arquivos e, se sobrou texto que não
   * virou legenda, a mensagem escrita em seguida. */
  async function sendPending() {
    if (!pending.length || editing) return;
    const list = pending;
    const current = chatId;
    const left = new Set(await sendFiles(list));
    if (current !== chatId) return;
    // Só o que saiu deixa a espera: o que entrou durante o envio fica.
    pending = pending.filter((f) => !list.includes(f) || left.has(f));
    if (!pending.length && draft.trim()) await sendDraft();
  }

  let dropping = $state(false);
  let dragDepth = 0;
  function hasFiles(e: DragEvent) {
    return !!chatId && [...(e.dataTransfer?.types ?? [])].includes("Files");
  }
  function dragEnter(e: DragEvent) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    dragDepth++;
    dropping = true;
  }
  function dragOver(e: DragEvent) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "copy";
  }
  function dragLeave(e: DragEvent) {
    if (!hasFiles(e)) return;
    dragDepth = Math.max(0, dragDepth - 1);
    if (!dragDepth) dropping = false;
  }
  function drop(e: DragEvent) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    dragDepth = 0;
    dropping = false;
    queueFiles(filesOf(e.dataTransfer));
  }
  function paste(e: ClipboardEvent) {
    const files = pastedFiles(e.clipboardData);
    // Editando uma mensagem, o colar segue como texto (nada de arquivo).
    if (!files.length || editing) return;
    e.preventDefault();
    queueFiles(files);
  }
  // Colar com a conversa à vista e sem campo em foco (a pessoa clicou na
  // conversa, ou voltou do recorte de tela): vale como colar na mensagem.
  let root: HTMLElement | undefined = $state();
  let lastClickInside = false;
  function documentPaste(e: ClipboardEvent) {
    const target = e.target instanceof Element ? e.target : null;
    const here = pasteIsHere({
      handled: e.defaultPrevented,
      target,
      field,
      inside: !!target && !!root?.contains(target) && target !== document.body,
      lastClickInside,
      dialogOpen: !!document.querySelector("dialog[open]"),
      visible: !!root && root.getClientRects().length > 0,
    });
    if (here) paste(e);
  }

  // Emoji no editor (R47).
  let emojiOpen = $state(false);
  function insertEmoji(emoji: string) {
    const el = field;
    const start = el?.selectionStart ?? draft.length;
    const end = el?.selectionEnd ?? start;
    draft = draft.slice(0, start) + emoji + draft.slice(end);
    const pos = start + emoji.length;
    void tick().then(() => {
      el?.setSelectionRange(pos, pos);
      autosize();
    });
  }
  function closeEmoji() {
    emojiOpen = false;
    field?.focus();
  }

  // Mensagem de voz (R48): WebM/Opus do microfone; o backend passa para
  // Ogg. Sem esse formato na janela, o botão não aparece.
  const VOICE_TYPE = "audio/webm;codecs=opus";
  const VOICE_MAX = 15 * 60;
  const canRecord =
    typeof MediaRecorder !== "undefined" &&
    typeof MediaRecorder.isTypeSupported === "function" &&
    MediaRecorder.isTypeSupported(VOICE_TYPE) &&
    !!navigator.mediaDevices?.getUserMedia;
  let recording = $state<{ started: number; chat: string } | null>(null);
  let recordSecs = $state(0);
  let recorder: MediaRecorder | null = null;
  let recordTimer: ReturnType<typeof setInterval> | undefined;
  let recordSend = false;
  async function startRecording() {
    if (!chatId || recording || uploading || link.phase !== "connected") return;
    const current = chatId;
    const seq = chatSeq;
    let stream: MediaStream;
    try {
      stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    } catch {
      ontoast(t("Sem acesso ao microfone."));
      return;
    }
    // Leitor fechado ou outra conversa enquanto a permissão estava aberta.
    if (seq !== chatSeq || current !== chatId || recording) {
      stream.getTracks().forEach((tr) => tr.stop());
      return;
    }
    const chunks: Blob[] = [];
    recordSend = false;
    let rec: MediaRecorder;
    try {
      rec = new MediaRecorder(stream, { mimeType: VOICE_TYPE });
    } catch {
      stream.getTracks().forEach((tr) => tr.stop());
      ontoast(t("Sem acesso ao microfone."));
      return;
    }
    rec.ondataavailable = (e) => {
      if (e.data.size) chunks.push(e.data);
    };
    rec.onstop = () => {
      stream.getTracks().forEach((tr) => tr.stop());
      clearInterval(recordTimer);
      recording = null;
      recorder = null;
      api.waTyping(service.id, current, "idle").catch(() => {});
      if (recordSend && current === chatId) void sendVoice(current, new Blob(chunks, { type: VOICE_TYPE }));
    };
    recorder = rec;
    rec.start(1000);
    recording = { started: Date.now(), chat: current };
    recordSecs = 0;
    recordTimer = setInterval(() => {
      recordSecs = Math.floor((Date.now() - (recording?.started ?? Date.now())) / 1000);
      if (recordSecs >= VOICE_MAX && rec.state === "recording") {
        // No limite, pausa e deixa a pessoa decidir (nada sai sozinho).
        rec.pause();
        clearInterval(recordTimer);
        api.waTyping(service.id, current, "idle").catch(() => {});
        ontoast(t("A gravação chegou a 15 min: envie ou cancele."));
      }
    }, 500);
    api.waTyping(service.id, current, "recording").catch(() => {});
  }
  function stopRecording(send: boolean) {
    if (!recorder) return;
    recordSend = send;
    if (recorder.state !== "inactive") recorder.stop();
  }
  async function sendVoice(current: string, blob: Blob) {
    if (blob.size < 500) return void ontoast(t("Mensagem de voz curta demais."));
    const reply = replyTo;
    uploading = true;
    try {
      const bytes = new Uint8Array(await blob.arrayBuffer());
      const sent = await api.waUploadBytes(service.id, current, "voz.webm", bytes, { voice: true, quote: reply?.id ?? null });
      if (current !== chatId) return;
      receive(sent);
      toBottom();
      if (replyTo === reply) replyTo = null;
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      uploading = false;
    }
  }

  // ---- Digitando (R42): avisa o outro lado, no máximo a cada 8 s.
  let typingSent = 0;
  let idleTimer: ReturnType<typeof setTimeout> | undefined;
  function composing() {
    if (!chatId || editing || link.phase !== "connected" || !draft.trim()) return;
    const current = chatId;
    if (Date.now() - typingSent > 8000) {
      typingSent = Date.now();
      api.waTyping(service.id, current, "typing").catch(() => {});
    }
    clearTimeout(idleTimer);
    idleTimer = setTimeout(() => stopComposing(current), 6000);
  }
  function stopComposing(current: string | null = chatId) {
    clearTimeout(idleTimer);
    if (!typingSent || !current) return;
    typingSent = 0;
    api.waTyping(service.id, current, "idle").catch(() => {});
  }

  // Disponível só com uma conversa aberta e a janela à vista e em foco
  // (R2): fora disso, o celular continua avisando.
  let activeSent = false;
  let activeTimer: ReturnType<typeof setTimeout> | undefined;
  function syncActive() {
    clearTimeout(activeTimer);
    activeTimer = setTimeout(() => {
      const want = !!chatId && link.phase === "connected" && document.visibilityState === "visible" && document.hasFocus();
      if (want === activeSent) return;
      activeSent = want;
      api.waActive(service.id, want).catch(() => (activeSent = !want));
    }, 400);
  }
  $effect(() => {
    void chatId;
    void link.phase;
    syncActive();
  });
  $effect(() => {
    const on = () => syncActive();
    window.addEventListener("focus", on);
    window.addEventListener("blur", on);
    document.addEventListener("visibilitychange", on);
    return () => {
      window.removeEventListener("focus", on);
      window.removeEventListener("blur", on);
      document.removeEventListener("visibilitychange", on);
      clearTimeout(activeTimer);
      if (activeSent) {
        activeSent = false;
        api.waActive(service.id, false).catch(() => {});
      }
    };
  });

  // ---- Presença do outro lado (R42).
  let typingNow = $state<{ state: "typing" | "recording"; who: string } | null>(null);
  let online = $state<{ online: boolean; lastSeen: number | null } | null>(null);
  let typingTimer: ReturnType<typeof setTimeout> | undefined;
  function onPresence(r: WaPresence) {
    if (r.chat !== chatId) return;
    if (r.typing) {
      clearTimeout(typingTimer);
      if (r.typing === "idle") {
        typingNow = null;
      } else {
        typingNow = { state: r.typing, who: chat?.group ? r.senderName?.trim() || phoneOf(r.sender) : "" };
        // Sem o "parou" (perdido na rede), some sozinho.
        typingTimer = setTimeout(() => (typingNow = null), 25_000);
      }
    }
    if (typeof r.online === "boolean") {
      online = { online: r.online, lastSeen: r.lastSeen ?? online?.lastSeen ?? null };
    }
  }
  function seenAt(secs: number) {
    const d = new Date(secs * 1000);
    const now = new Date();
    const hour = d.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
    if (d.toDateString() === now.toDateString()) return t("hoje às {hora}", { hora: hour });
    const yesterday = new Date(now);
    yesterday.setDate(now.getDate() - 1);
    if (d.toDateString() === yesterday.toDateString()) return t("ontem às {hora}", { hora: hour });
    return when(secs);
  }
  const presenceLine = $derived.by(() => {
    if (typingNow) {
      const what = typingNow.state === "recording" ? t("gravando áudio…") : t("digitando…");
      return typingNow.who ? `${typingNow.who}: ${what}` : what;
    }
    if (!chat || chat.group || !online) return "";
    if (online.online) return t("online");
    return online.lastSeen ? t("visto por último {quando}", { quando: seenAt(online.lastSeen) }) : "";
  });

  // ---- Menções (R43): "@" num grupo sugere os participantes.
  let people = $state<Record<string, WaParticipant[]>>({});
  let mentionQuery = $state<string | null>(null);
  let mentionIndex = $state(0);
  let mentionAt = 0;
  let picked: { jid: string; label: string }[] = [];
  const suggestions = $derived.by(() => {
    if (mentionQuery === null || !chatId) return [];
    const q = mentionQuery.toLowerCase();
    const digits = q.replace(/\D/g, "");
    return (people[chatId] ?? [])
      .filter((p) => !q || (p.name ?? "").toLowerCase().includes(q) || (!!digits && (p.phone ?? "").includes(digits)))
      .slice(0, 8);
  });
  async function loadPeople(current: string) {
    if (people[current]) return;
    people = { ...people, [current]: [] };
    try {
      const got = await api.waChatInfo(service.id, current);
      people = { ...people, [current]: got.participants };
    } catch {
      // Sem a lista agora: tenta de novo no próximo "@".
      const rest = { ...people };
      delete rest[current];
      people = rest;
    }
  }
  function mentionInput() {
    if (!chat?.group || !field || !chatId) {
      mentionQuery = null;
      return;
    }
    const upTo = draft.slice(0, field.selectionStart ?? draft.length);
    const m = /(^|\s)@([^\s@]{0,30})$/.exec(upTo);
    if (!m) {
      mentionQuery = null;
      return;
    }
    mentionAt = upTo.length - m[2].length - 1;
    mentionQuery = m[2];
    mentionIndex = 0;
    void loadPeople(chatId);
  }
  function personName(p: WaParticipant) {
    return p.name?.trim() || p.phone || p.jid.split("@")[0];
  }
  function pickMention(p: WaParticipant | undefined) {
    if (!p || !field) return;
    const label = `@${personName(p).replace(/\s+/g, " ")}`;
    const caret = field.selectionStart ?? draft.length;
    draft = `${draft.slice(0, mentionAt)}${label} ${draft.slice(caret)}`;
    picked = [...picked.filter((x) => x.jid !== p.jid), { jid: p.jid, label }];
    mentionQuery = null;
    const pos = mentionAt + label.length + 1;
    void tick().then(() => {
      field?.setSelectionRange(pos, pos);
      field?.focus();
      autosize();
    });
  }
  /** Troca "@Nome" pelo "@número" que o WhatsApp entende. */
  function resolveMentions(text: string) {
    let out = text;
    const mentions: string[] = [];
    // Rótulo mais longo primeiro: "@Ana Souza" antes de "@Ana".
    for (const p of [...picked].sort((a, b) => b.label.length - a.label.length)) {
      if (!out.includes(p.label)) continue;
      out = out.split(p.label).join(`@${p.jid.split("@")[0]}`);
      mentions.push(p.jid);
    }
    return { text: out, mentions };
  }

  // ---- Enquetes (R44).
  let voting = $state<string | null>(null);
  function myVote(m: WaMsg) {
    return m.poll?.votes?.find((v) => v.voter === "")?.options ?? [];
  }
  function pollCount(m: WaMsg, option: string) {
    return m.poll?.votes?.filter((v) => v.options.includes(option)).length ?? 0;
  }
  async function vote(m: WaMsg, option: string) {
    if (!chatId || !m.poll || voting) return;
    const mine = myVote(m);
    let next: string[];
    if (mine.includes(option)) next = mine.filter((o) => o !== option);
    else if (m.poll.selectable === 1) next = [option];
    else next = [...mine, option];
    if (m.poll.selectable > 1 && next.length > m.poll.selectable) {
      ontoast(t("Escolha no máximo {n} opções.", { n: m.poll.selectable }));
      return;
    }
    const current = chatId;
    voting = m.id;
    try {
      const updated = await api.waPollVote(service.id, current, m.id, next);
      if (current === chatId) receive(updated);
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      voting = null;
    }
  }

  // ---- Localização e contato (R45).
  function mapUrl(g: WaGeo) {
    return `https://www.google.com/maps/search/?api=1&query=${g.lat},${g.lng}`;
  }
  async function chatWith(digits: string) {
    try {
      const jid = await api.waNewChat(service.id, `+${digits.replace(/\D/g, "")}`);
      view = "chats";
      filter = "";
      await loadChats();
      void openChat(jid);
    } catch (err) {
      ontoast(errorMessage(err));
    }
  }
  function host(url: string) {
    try {
      return new URL(url).host;
    } catch {
      return "";
    }
  }

  // ---- Busca na conversa (R46).
  let searchOpen = $state(false);
  let searchQuery = $state("");
  let searchResults = $state<WaFound[]>([]);
  let searchBusy = $state(false);
  let searchTimer: ReturnType<typeof setTimeout> | undefined;
  let searchSeq = 0;
  function runSearch() {
    clearTimeout(searchTimer);
    const q = searchQuery.trim();
    const current = chatId;
    if (!q || !current) {
      searchResults = [];
      searchBusy = false;
      return;
    }
    searchBusy = true;
    searchTimer = setTimeout(async () => {
      const seq = ++searchSeq;
      try {
        const found = await api.waSearch(service.id, current, q);
        if (seq === searchSeq && current === chatId) searchResults = found;
      } catch (err) {
        if (seq === searchSeq) ontoast(errorMessage(err));
      } finally {
        if (seq === searchSeq) searchBusy = false;
      }
    }, 250);
  }
  function closeSearch() {
    clearTimeout(searchTimer);
    searchSeq++;
    searchOpen = false;
    searchQuery = "";
    searchResults = [];
    searchBusy = false;
  }
  function goToFound(f: WaFound) {
    closeSearch();
    starredOnly = false;
    void jumpTo(f.id);
  }

  // ---- Dados da conversa (R49).
  let infoOpen = $state(false);
  let info = $state<WaChatInfo | null>(null);
  let infoLoading = $state(false);
  let infoError = $state("");
  let infoBusy = $state(false);
  async function loadInfo() {
    const current = chatId;
    if (!current) return;
    infoLoading = true;
    infoError = "";
    try {
      const got = await api.waChatInfo(service.id, current);
      if (current !== chatId) return;
      info = got;
      if (got.participants.length) people = { ...people, [current]: got.participants };
    } catch (err) {
      if (current === chatId) infoError = errorMessage(err);
    } finally {
      if (current === chatId) infoLoading = false;
    }
  }
  function openInfo() {
    infoOpen = true;
    info = null;
    void loadInfo();
  }
  function closeInfo() {
    infoOpen = false;
    info = null;
    infoError = "";
    infoLoading = false;
  }
  async function runInfo(op: () => Promise<void>) {
    infoBusy = true;
    try {
      await op();
      await loadInfo();
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      infoBusy = false;
    }
  }
  function askBlock(on: boolean) {
    const current = chatId;
    if (!current || !chat) return;
    const nome = chatTitle(chat);
    confirming = {
      title: on ? t("Bloquear {nome}?", { nome }) : t("Desbloquear {nome}?", { nome }),
      message: on
        ? t("Contatos bloqueados não podem ligar nem mandar mensagens para você.")
        : t("O contato volta a poder ligar e mandar mensagens para você."),
      label: on ? t("Bloquear") : t("Desbloquear"),
      run: () => void runInfo(() => api.waBlock(service.id, current, on)),
    };
  }
  /** Guardar até 10.000 mensagens (R7); desligar pergunta antes (R8). */
  function askKeepMore(on: boolean) {
    const current = chatId;
    if (!current || !chat) return;
    const run = async () => {
      infoBusy = true;
      try {
        await api.waKeepMore(service.id, current, on);
        chats = chats.map((c) => (c.id === current ? { ...c, keepMore: on || undefined } : c));
      } catch (err) {
        ontoast(errorMessage(err));
      } finally {
        infoBusy = false;
      }
    };
    if (on) return void run();
    confirming = {
      title: t("Guardar só as 500 mais recentes?"),
      message: t("As mensagens desta conversa além das 500 mais recentes saem deste computador. Elas continuam no celular."),
      label: t("Desligar"),
      run: () => void run(),
    };
  }
  function askLeave() {
    const current = chatId;
    if (!current || !chat) return;
    confirming = {
      title: t("Sair de {nome}?", { nome: chatTitle(chat) }),
      message: t("Você deixa de receber as mensagens do grupo; a conversa continua aqui para ler."),
      label: t("Sair do grupo"),
      run: () => void runInfo(() => api.waLeaveGroup(service.id, current)),
    };
  }
  /** Quem ficou de fora num pedido de grupo (R54, R56), com o motivo. */
  function failedText(list: WaMemberFailure[]) {
    return list
      .slice(0, 5)
      .map((f) => {
        const who = f.name?.trim() || f.phone || f.jid.split("@")[0];
        const why =
          f.code === "403"
            ? t("privacidade")
            : f.code === "409"
              ? t("já participa")
              : f.code === "408"
                ? t("saiu há pouco")
                : t("recusado");
        return `${who} (${why})`;
      })
      .join(", ")
      .concat(list.length > 5 ? "…" : "");
  }
  function infoChange(change: WaChatChange) {
    const current = chatId;
    if (!current) return;
    void runInfo(() => api.waChatSet(service.id, current, change));
  }
  function infoPhoto(target: string, jpeg: Uint8Array) {
    const current = chatId;
    // Trocou de conversa enquanto a foto era preparada: não vale para esta.
    if (!current || current !== target) return;
    void runInfo(async () => {
      await api.waPhotoBytes(service.id, current, jpeg);
      refreshAvatar(current);
    });
  }
  function infoMembers(action: WaMemberAction, members: string[]) {
    const current = chatId;
    if (!current || !members.length) return;
    void runInfo(async () => {
      const failed = await api.waGroupMembers(service.id, current, action, members);
      if (failed.length) {
        const lista = failedText(failed);
        ontoast(
          action === "add" || action === "approve"
            ? t("Ficaram de fora: {lista}", { lista })
            : t("Não deu para mudar: {lista}", { lista }),
        );
      }
    });
  }
  function infoInvite(reset: boolean) {
    const current = chatId;
    if (!current) return Promise.resolve("");
    return api.waGroupInvite(service.id, current, reset);
  }
  function infoRequests() {
    const current = chatId;
    if (!current) return Promise.resolve([]);
    return api.waGroupRequests(service.id, current);
  }
  /** Foto trocada ou tirada: pede de novo. */
  function refreshAvatar(chat: string) {
    const next = { ...avatars };
    delete next[chat];
    avatars = next;
    avatarAsked.delete(chat);
    askAvatar(chat);
  }
  /** Conversas individuais para escolher participantes (R54, R56). */
  const contacts = $derived(
    chats
      .filter((c) => !c.group && !c.locked)
      .map((c) => ({ jid: c.id, name: chatTitle(c), phone: c.phone ?? null })),
  );

  function infoJump(id: string) {
    if (window.innerWidth < 760) closeInfo();
    starredOnly = false;
    void jumpTo(id);
  }

  // ---- Reações (R21)

  let picking = $state<string | null>(null);

  async function react(m: WaMsg, emoji: string) {
    if (!chatId) return;
    picking = null;
    const current = chatId;
    // A mesma reação de novo tira.
    const mine = m.reactions?.find((r) => r.sender === "");
    try {
      const updated = await api.waReact(service.id, current, m.id, mine?.emoji === emoji ? "" : emoji);
      if (current === chatId) receive(updated);
    } catch (err) {
      ontoast(errorMessage(err));
    }
  }

  // ---- Mídia (R19)

  let fileBusy = $state<string | null>(null);

  /** Abre na visualização do Papeo (ou salva em Downloads) ou só salva. */
  async function openMedia(m: WaMsg, mode: "view" | "save") {
    if (!chatId || fileBusy || !m.hasMedia) return;
    const current = chatId;
    fileBusy = m.id;
    try {
      const path = await api.waMedia(service.id, current, m.id, mode);
      if (path) {
        const name = path.split(/[\\/]/).pop() ?? path;
        ontoast(t("Anexo salvo: {nome}", { nome: name }), { label: t("Mostrar na pasta"), run: () => void api.mailRevealFile(path) });
      }
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      fileBusy = null;
    }
  }

  /** Abre a foto por cima da conversa, entre as fotos carregadas (R10, R11). */
  function viewPhoto(m: WaMsg) {
    if (!chatId || !m.hasMedia) return;
    const photos = visible.filter((x) => x.kind === "image" && x.hasMedia && !x.viewOnce && !x.revoked);
    const start = photos.findIndex((x) => x.id === m.id);
    if (start >= 0) viewing = { photos, start, from: m.id };
  }
  /** Foto em tamanho cheio: a da conversa, se já veio, ou do aparelho. */
  async function loadPhoto(m: WaMsg): Promise<string> {
    const current = chatId;
    const cached = visuals[m.id];
    if (cached && !cached.startsWith("blob:")) return cached;
    if (!current) throw t("A conversa foi fechada.");
    const data = await api.waMedia(service.id, current, m.id, "data");
    return data;
  }
  // As fotos do visualizador, sem as apagadas (para todos ou só aqui) desde
  // que abriu; a mostrada que sai fecha o visualizador.
  const viewerPhotos = $derived.by(() => {
    if (!viewing) return [];
    const live = new Map(messages.map((m) => [m.id, m]));
    return viewing.photos.filter((p) => {
      const m = live.get(p.id);
      return m && !m.revoked;
    });
  });
  /** Ao fechar, o foco volta à foto clicada (R10). */
  function closePhoto() {
    const from = viewing?.from;
    viewing = null;
    void tick().then(() => {
      const row = [...(scroller?.querySelectorAll<HTMLElement>("[data-msg]") ?? [])].find((e) => e.dataset.msg === from);
      row?.querySelector<HTMLElement>("button.photo")?.focus({ preventScroll: true });
    });
  }

  async function inlineMedia(current: string, id: string): Promise<Blob | string> {
    const bytes = await api.waMediaBytes(service.id, current, id);
    if (import.meta.env.DEV && typeof bytes === "string") return bytes;
    return mediaBlob(bytes);
  }
  // Os URLs existem somente na conversa. Ao trocar ou desmontar, libera
  // também os objetos que tenham ficado tocando fora da área visível.
  const playerBytes = new Map<string, number>();
  let destroyed = false;
  function releasePlayers(keep: Set<string>) {
    for (const url of playerBytes.keys()) {
      if (keep.has(url)) continue;
      URL.revokeObjectURL(url);
      playerBytes.delete(url);
    }
  }
  function playUrl(data: Blob | string) {
    if (typeof data === "string") return data;
    const url = URL.createObjectURL(data);
    playerBytes.set(url, data.size);
    return url;
  }
  $effect(() => releasePlayers(new Set([...Object.values(audio), ...Object.values(videos)])));
  onDestroy(() => {
    destroyed = true;
    releasePlayers(new Set());
  });
  function boundedPlayers(values: Record<string, string>, keep?: string) {
    const protectedIds = new Set<string>(keep ? [keep] : []);
    scroller?.querySelectorAll<HTMLMediaElement>("audio[data-media-id], video[data-media-id]").forEach((el) => {
      if (!el.paused && !el.ended && el.dataset.mediaId) protectedIds.add(el.dataset.mediaId);
    });
    const entries = new Map(Object.entries(values));
    trimCache(entries, 8, 48 * 1024 * 1024, (url) => playerBytes.get(url) ?? stringBytes(url), protectedIds);
    return Object.fromEntries(entries);
  }
  function prunePlayers() {
    audio = boundedPlayers(audio);
    videos = boundedPlayers(videos);
  }
  let audio = $state<Record<string, string>>({});
  async function playAudio(m: WaMsg) {
    if (!chatId || fileBusy || !m.hasMedia) return;
    const current = chatId;
    const seq = chatSeq;
    fileBusy = m.id;
    try {
      const data = await inlineMedia(current, m.id);
      if (!destroyed && seq === chatSeq && current === chatId) audio = boundedPlayers({ ...audio, [m.id]: playUrl(data) }, m.id);
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      fileBusy = null;
    }
  }

  // Transcrição local do áudio (spec 58): um por vez no app; o texto fica
  // guardado com a mensagem e chega também pelo aviso de mensagem alterada.
  let hearing = $state<{ chat: string; msg: string; done: number; total: number } | null>(null);
  let hearingCancelled = false;
  /** Há áudio para transcrever: o arquivo da mensagem ou a cópia da etiqueta. */
  function transcribable(m: WaMsg) {
    return canTranscribe(m) && (!!m.hasMedia || !!chatLabels.get(m.id)?.audio);
  }
  /** Transcreve o áudio da mensagem `msg` da conversa `at`; a falha vem
   *  como exceção, menos a de quem cancelou. */
  async function hear(at: string, msg: string) {
    if (hearing) throw t("Já há uma transcrição em andamento. Espere ela terminar.");
    hearing = { chat: at, msg, done: 0, total: 0 };
    hearingCancelled = false;
    try {
      const text = await api.waTranscribe(service.id, at, msg);
      if (at === chatId) messages = messages.map((x) => (x.id === msg ? { ...x, transcript: text } : x));
    } catch (err) {
      if (!hearingCancelled) throw err;
    } finally {
      if (hearing?.chat === at && hearing.msg === msg) hearing = null;
    }
  }
  function transcribe(m: WaMsg) {
    if (chatId) hear(chatId, m.id).catch((err) => ontoast(errorMessage(err)));
  }
  function cancelTranscribe() {
    hearingCancelled = true;
    void api.waTranscribeCancel();
  }
  function hearingLine(h: { done: number; total: number }) {
    return h.total > 1
      ? t("Transcrevendo neste computador: trecho {feito} de {total}", { feito: Math.min(h.done + 1, h.total), total: h.total })
      : t("Transcrevendo neste computador…");
  }

  // Vídeo toca no leitor (R40), até 16 MB; maior abre fora.
  let videos = $state<Record<string, string>>({});
  async function playVideo(m: WaMsg) {
    if (!chatId || fileBusy || !m.hasMedia) return;
    if (m.size && m.size > 16 * 1024 * 1024) return void openMedia(m, "view");
    const current = chatId;
    const seq = chatSeq;
    fileBusy = m.id;
    try {
      const data = await inlineMedia(current, m.id);
      if (!destroyed && seq === chatSeq && current === chatId) videos = boundedPlayers({ ...videos, [m.id]: playUrl(data) }, m.id);
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      fileBusy = null;
    }
  }
  function videoFailed(m: WaMsg) {
    const rest = { ...videos };
    delete rest[m.id];
    videos = rest;
    ontoast(t("Este vídeo não toca aqui."), { label: t("Salvar em Downloads"), run: () => void openMedia(m, "save") });
  }

  /** A janela não toca este formato: oferece salvar. */
  function audioFailed(m: WaMsg) {
    const rest = { ...audio };
    delete rest[m.id];
    audio = rest;
    ontoast(t("Este áudio não toca aqui."), { label: t("Salvar em Downloads"), run: () => void openMedia(m, "save") });
  }

  // Fotos e figurinhas aparecem na imagem de verdade quando entram na tela
  // (R39): a miniatura embutida pode faltar ou ser pequena demais. O backend
  // guarda o que baixou e pede de novo ao celular o que expirou.
  let visuals = $state<Record<string, string>>({});
  function visualOf(node: HTMLElement, m: WaMsg) {
    const current = chatId;
    const seq = chatSeq;
    if (!current || !m.hasMedia) return;
    return observeMedia(node, async () => {
      const original = await inlineMedia(current, m.id);
      if (seq !== chatSeq || current !== chatId) return null;
      return m.kind === "image" && m.width && m.height
        ? photoPreview(original, m.width, m.height) : typeof original === "string" ? original : URL.createObjectURL(original);
    }, (data) => {
      if (seq !== chatSeq || current !== chatId) return;
      if (data) visuals[m.id] = data;
      else delete visuals[m.id];
    }, "200px 0px");
  }

  /** Proporção da foto para reservar o espaço enquanto baixa. */
  function ratio(m: WaMsg) {
    if (!m.width || !m.height) return "4 / 3";
    const r = Math.min(Math.max(m.width / m.height, 0.5), 2);
    return `${r}`;
  }

  function autosize() {
    if (!field) return;
    field.style.height = "auto";
    field.style.height = `${Math.min(field.scrollHeight, 160)}px`;
  }

  // ---- Formatação

  function time(secs: number) {
    return new Date(secs * 1000).toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
  }

  function day(secs: number) {
    const d = new Date(secs * 1000);
    const now = new Date();
    if (d.toDateString() === now.toDateString()) return t("Hoje");
    const y = new Date(now);
    y.setDate(now.getDate() - 1);
    if (d.toDateString() === y.toDateString()) return t("Ontem");
    return d.toLocaleDateString(locale(), {
      day: "numeric",
      month: "long",
      year: d.getFullYear() === now.getFullYear() ? undefined : "numeric",
    });
  }

  function author(m: WaMsg) {
    return m.senderName?.trim() || phoneOf(m.sender) || t("Participante");
  }

  /** Mostra a data e, em grupo, quem enviou só quando mudam. */
  function head(i: number) {
    const m = visible[i];
    const prev = visible[i - 1];
    return {
      day: !prev || day(prev.ts) !== day(m.ts),
      author:
        !!chat?.group &&
        !m.fromMe &&
        (!prev || prev.fromMe || prev.sender !== m.sender || m.ts - prev.ts > 300),
      first: !prev || prev.fromMe !== m.fromMe || prev.sender !== m.sender,
    };
  }

  /** Reações agrupadas por emoji; `mine`: a própria está entre elas. */
  function reactions(m: WaMsg) {
    const groups = new Map<string, { count: number; mine: boolean }>();
    for (const r of m.reactions ?? []) {
      const g = groups.get(r.emoji) ?? { count: 0, mine: false };
      g.count++;
      if (r.sender === "") g.mine = true;
      groups.set(r.emoji, g);
    }
    return [...groups].map(([emoji, g]) => ({ emoji, ...g }));
  }

  /** Quem enviou a mensagem citada ou respondida. */
  function quoteAuthor(m: WaMsg) {
    if (m.fromMe) return t("Você");
    return chat?.group ? author(m) : chat ? chatTitle(chat) : "";
  }

  // ---- Etapa 4: organizar, minhas mensagens e do Papeo (R26–R38)

  let locked = $state<WaLocked>({ count: 0, unread: 0, open: false, method: "none" });
  async function loadLocked() {
    const generation = linkGeneration;
    try {
      const status = await api.waLocked(service.id);
      if (generation !== linkGeneration || !paired) return;
      locked = status;
      if (view === "locked" && !locked.open) view = "chats";
      // Fecha na hora certa mesmo aberta noutra janela ou antes desta tela.
      clearTimeout(lockedTimer);
      if (locked.open && locked.openSecs) lockedTimer = setTimeout(() => void loadChats(), locked.openSecs * 1000 + 500);
    } catch {
      // Sem a situação: "Trancadas" só não aparece.
    }
  }

  /** Menu de contexto aberto; `at` fica para os submenus. */
  let menu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);
  let menuAt = { x: 0, y: 0 };
  function openMenu(e: MouseEvent, items: MenuItem[]) {
    e.preventDefault();
    e.stopPropagation();
    if (!items.length) return;
    let { clientX: x, clientY: y } = e;
    // Pelo teclado (sem ponteiro): abaixo do botão.
    if (!x && !y && e.currentTarget instanceof HTMLElement) {
      const r = e.currentTarget.getBoundingClientRect();
      x = r.left;
      y = r.bottom;
    }
    menuAt = { x, y };
    menu = { x, y, items };
  }
  function submenu(items: MenuItem[]) {
    menu = { ...menuAt, items };
  }

  /** Pergunta antes de apagar ou limpar (R31, R33). */
  let confirming = $state<{ title: string; message: string; label: string; run: () => void } | null>(null);

  function chatMenu(c: WaChat): MenuItem[] {
    const act = (action: WaChatAction) => () => void chatAction(c, action);
    const items: MenuItem[] = [];
    const online = link.phase === "connected";
    if (online) {
      items.push(
        c.archived
          ? { label: tk("Desarquivar"), icon: Archive, run: act({ op: "archive", on: false }) }
          : { label: tk("Arquivar"), icon: Archive, run: act({ op: "archive", on: true }) },
      );
      if (!c.archived) {
        items.push(
          c.pinned
            ? { label: tk("Desafixar"), icon: PinOff, run: act({ op: "pin", on: false }) }
            : { label: tk("Fixar no topo"), icon: Pin, run: act({ op: "pin", on: true }) },
        );
      }
      const unread = c.unread > 0 || c.markedUnread;
      items.push({
        label: unread ? tk("Marcar como lida") : tk("Marcar como não lida"),
        icon: unread ? CheckCheck : Mail,
        run: act({ op: "read", read: unread }),
      });
      items.push(
        c.muted
          ? { label: tk("Reativar o som"), icon: Bell, run: act({ op: "unmute" }) }
          : {
              label: tk("Silenciar…"),
              icon: BellOff,
              run: () =>
                submenu([
                  { label: tk("Por 8 horas"), icon: BellOff, run: act({ op: "mute", hours: 8 }) },
                  { label: tk("Por 1 semana"), icon: BellOff, run: act({ op: "mute", hours: 24 * 7 }) },
                  { label: tk("Sempre"), icon: BellOff, run: act({ op: "mute", hours: null }) },
                ]),
            },
      );
    }
    items.push({
      label: c.remindAt ? tk("Trocar o lembrete…") : tk("Lembrar depois…"),
      icon: AlarmClock,
      run: () =>
        submenu([
          ...quickTimes(new Date()).map((q) => ({ label: q.label, icon: AlarmClock, run: act({ op: "remind", at: q.at }) })),
          ...(c.remindAt ? [{ label: tk("Cancelar o lembrete"), icon: X, run: act({ op: "remind", at: null }) }] : []),
        ]),
    });
    if (online) {
      items.push(
        c.locked
          ? { label: tk("Destrancar"), icon: LockOpen, run: act({ op: "lock", on: false }) }
          : { label: tk("Trancar"), icon: Lock, run: act({ op: "lock", on: true }) },
      );
      items.push({
        label: tk("Limpar a conversa"),
        icon: Eraser,
        danger: true,
        run: () =>
          (confirming = {
            title: t("Limpar a conversa?"),
            message: t("As mensagens saem deste computador e do celular; as favoritas ficam. A conversa continua na lista."),
            label: t("Limpar"),
            run: act({ op: "clear" }),
          }),
      });
      items.push({
        label: tk("Apagar a conversa"),
        icon: Trash2,
        danger: true,
        run: () =>
          (confirming = {
            title: t("Apagar a conversa?"),
            message: t("A conversa e as mensagens saem deste computador e do celular."),
            label: t("Apagar"),
            run: act({ op: "delete" }),
          }),
      });
    }
    return items;
  }

  async function chatAction(c: WaChat, action: WaChatAction) {
    try {
      await api.waChatAction(service.id, c.id, action);
      if (action.op === "delete" && c.id === chatId) closeChat();
      else if (action.op === "clear" && c.id === chatId) reloadMessages();
      else if (action.op === "remind" && action.at) ontoast(t("Lembrete marcado: {quando}.", { quando: when(action.at) }));
      else if (action.op === "lock" && action.on && c.id === chatId && !locked.open) closeChat();
      await loadChats();
    } catch (err) {
      ontoast(errorMessage(err));
    }
  }

  /** Recarrega a conversa aberta (limpa aqui). */
  function reloadMessages() {
    const current = chatId;
    if (!current) return;
    chatId = null;
    void openChat(current);
  }

  /** Relê as mensagens da conversa aberta sem mexer no rascunho (limpa
   * noutro aparelho). */
  async function refreshMessages() {
    const current = chatId;
    if (!current) return;
    try {
      const list = await api.waMessages(service.id, current);
      if (current !== chatId) return;
      messages = list;
      more = list.length >= PAGE;
      if (editing && !list.some((m) => m.id === editing!.id)) cancelEdit();
      if (replyTo && !list.some((m) => m.id === replyTo!.id)) replyTo = null;
    } catch (err) {
      ontoast(errorMessage(err));
    }
  }

  // "Trancadas" (R28): abre com o PIN do Papeo ou a autenticação do sistema.
  let unlockAsk = $state(false);
  let unlockPin = $state("");
  let unlockBusy = $state(false);
  let unlockError = $state("");
  let lockedTimer: ReturnType<typeof setTimeout> | undefined;
  /** Conversa trancada pedida por um aviso, a abrir depois de "Trancadas". */
  let pendingLocked: string | null = null;
  function cancelUnlock() {
    unlockAsk = false;
    pendingLocked = null;
  }
  async function openLocked(e?: SubmitEvent) {
    e?.preventDefault();
    // O método pode ter mudado (PIN criado nas Configurações).
    if (!unlockAsk) await loadLocked();
    if (locked.open) {
      view = "locked";
      const next = pendingLocked;
      pendingLocked = null;
      if (next && chats.some((c) => c.id === next)) void openChat(next);
      return;
    }
    if (locked.method === "pin" && !unlockAsk) {
      unlockAsk = true;
      unlockPin = "";
      unlockError = "";
      return;
    }
    if (unlockBusy) return;
    unlockBusy = true;
    unlockError = "";
    try {
      await api.waLockedOpen(service.id, true, locked.method === "pin" ? unlockPin : null);
      unlockAsk = false;
      unlockPin = "";
      view = "locked";
      filter = "";
      await loadChats();
      // Aberta pelo aviso de uma conversa trancada: abre a conversa.
      const next = pendingLocked;
      pendingLocked = null;
      if (next && chats.some((c) => c.id === next)) void openChat(next);
    } catch (err) {
      // No PIN dá para tentar de novo; fora dele, a conversa pedida cai.
      if (unlockAsk) unlockError = errorMessage(err);
      else {
        pendingLocked = null;
        ontoast(errorMessage(err));
      }
    } finally {
      unlockBusy = false;
    }
  }
  async function closeLocked() {
    view = "chats";
    clearTimeout(lockedTimer);
    if (chat?.locked) closeChat();
    await api.waLockedOpen(service.id, false).catch(() => {});
    await loadChats();
  }
  $effect(() => () => clearTimeout(lockedTimer));

  // Minhas mensagens (R32–R35).
  let starredOnly = $state(false);
  let starredBusy = $state(false);
  async function toggleStarred() {
    if (starredOnly) return void (starredOnly = false);
    if (starredBusy) return;
    const current = chatId;
    starredBusy = true;
    try {
      // Todas as guardadas (até 500), não só as já carregadas.
      for (let i = 0; i < 12 && more && current === chatId; i++) if (!(await loadOlder())) return;
      if (current === chatId) starredOnly = true;
    } finally {
      starredBusy = false;
    }
  }
  const visible = $derived(starredOnly ? messages.filter((m) => m.starred) : messages);

  // Etiquetas em mensagens (spec 57): a lista da conta vem inteira e as
  // marcas da conversa aberta saem dela.
  let labels = $state<WaLabel[]>([]);
  const chatLabels = $derived(labelsOf(labels, chatId));
  const usedNames = $derived(labelNames(labels));
  let labelsSeq = 0;
  let labelsTimer: ReturnType<typeof setTimeout> | undefined;
  async function loadLabels() {
    const seq = ++labelsSeq;
    try {
      const list = await api.waLabels(service.id);
      if (seq === labelsSeq) labels = list;
    } catch {
      // Bloqueado ou conta fora do leitor: sem etiquetas na tela.
      if (seq === labelsSeq) labels = [];
    }
  }
  function reloadLabels() {
    clearTimeout(labelsTimer);
    labelsTimer = setTimeout(() => void loadLabels(), 150);
  }
  // Conta vinculada e "Trancadas" aberta ou fechada (R9) mudam a lista.
  $effect(() => {
    void service.id;
    void locked.open;
    if (paired) untrack(() => void loadLabels());
    else {
      labelsSeq++;
      labels = [];
      labelsOpen = false;
      labelEdit = null;
    }
  });
  // "Trancadas" fechou (R9): as etiquetas das trancadas saem da tela na
  // hora, sem esperar a lista nova.
  $effect(() => {
    if (!locked.open && untrack(() => labels.some((l) => l.locked))) labels = untrack(() => labels.filter((l) => !l.locked));
  });
  // A etiqueta em edição saiu da lista (tirada noutra janela, conversa
  // trancada que fechou) ou a conversa da mensagem fechou: o diálogo fecha.
  $effect(() => {
    const e = labelEdit;
    if (!e || labelBusy) return;
    const key = e.label?.key;
    if (key ? !labels.some((l) => l.key === key) : e.chat !== chatId) labelEdit = null;
  });

  let labelEdit = $state<{ chat: string; msg: WaMsg; label: WaLabel | null } | null>(null);
  let labelBusy = $state(false);
  let labelError = $state("");
  function startLabel(m: WaMsg) {
    if (!chatId) return;
    labelError = "";
    labelEdit = { chat: chatId, msg: m, label: chatLabels.get(m.id) ?? null };
  }
  function editLabel(l: WaLabel) {
    labelError = "";
    labelEdit = { chat: l.chat, msg: l.msg, label: l };
  }
  async function saveLabel(name: string, note: string) {
    const target = labelEdit;
    if (!target || labelBusy) return;
    labelBusy = true;
    labelError = "";
    try {
      const saved = await api.waLabelSet(service.id, target.chat, target.msg.id, name, note);
      labels = [saved, ...labels.filter((l) => l.key !== saved.key)];
      labelEdit = null;
      if (!target.label) ontoast(t("Mensagem etiquetada: {nome}", { nome: saved.name }));
    } catch (err) {
      labelError = errorMessage(err);
    } finally {
      labelBusy = false;
    }
  }
  async function removeLabel() {
    const target = labelEdit;
    if (!target?.label || labelBusy) return;
    labelBusy = true;
    labelError = "";
    try {
      await api.waLabelRemove(service.id, target.chat, target.msg.id);
      const key = target.label.key;
      labels = labels.filter((l) => l.key !== key);
      if (labelsFocus?.key === key) labelsFocus = null;
      labelEdit = null;
    } catch (err) {
      labelError = errorMessage(err);
    } finally {
      labelBusy = false;
    }
  }

  let labelsOpen = $state(false);
  /** Etiqueta mostrada inteira na lista (`missing`: a mensagem saiu da conversa). */
  let labelsFocus = $state<{ key: string; missing: boolean } | null>(null);
  function openLabels() {
    labelsFocus = null;
    labelsOpen = true;
  }
  /** Clique na lista (R4): a conversa na mensagem; sem ela, a cópia. */
  let labelOpening = false;
  async function openLabel(l: WaLabel) {
    if (labelOpening) return;
    labelOpening = true;
    try {
      // O backend diz se a mensagem ainda está guardada: sem ela, nada de
      // carregar a conversa inteira à procura.
      let stored: boolean;
      try {
        stored = await api.waLabelStored(service.id, l.chat, l.msg.id);
      } catch (err) {
        ontoast(errorMessage(err));
        return;
      }
      if (!stored || !chats.some((c) => c.id === l.chat)) {
        labelsFocus = { key: l.key, missing: true };
        labelsOpen = true;
        return;
      }
      labelsOpen = false;
      labelsFocus = null;
      if (tab !== "chats") selectTab("chats");
      if (chatId !== l.chat) await openChat(l.chat);
      else {
        starredOnly = false;
        closeSearch();
      }
      if (chatId !== l.chat) return;
      // Ela está guardada: carrega as anteriores até chegar nela (10.000
      // com "guardar mais").
      if (chatError || !(await jumpTo(l.msg.id, true, 200))) {
        if (chatId === l.chat) ontoast(t("Não deu para chegar à mensagem na conversa. Tente de novo."));
      }
    } finally {
      labelOpening = false;
    }
  }
  function labelDay(secs: number) {
    return new Date(secs * 1000).toLocaleDateString(locale(), { day: "2-digit", month: "2-digit", year: "numeric" });
  }
  function labelStamp(secs: number) {
    return new Date(secs * 1000).toLocaleString(locale(), { day: "2-digit", month: "2-digit", year: "numeric", hour: "2-digit", minute: "2-digit" });
  }

  function msgMenu(m: WaMsg): MenuItem[] {
    const items: MenuItem[] = [];
    // A etiqueta fica neste computador: vale também sem conexão.
    if (chatLabels.has(m.id)) items.push({ label: tk("Mudar a etiqueta…"), icon: Tag, run: () => startLabel(m) });
    else if (canLabel(m)) items.push({ label: tk("Etiquetar…"), icon: Tag, run: () => startLabel(m) });
    // A transcrição é feita aqui: com o áudio já baixado, vale sem conexão.
    if (transcribable(m)) items.push({ label: m.transcript ? tk("Transcrever de novo") : tk("Transcrever"), icon: AudioLines, run: () => transcribe(m) });
    if (m.transcript && !m.revoked) items.push({ label: tk("Copiar a transcrição"), icon: Copy, run: () => void copyText(m.transcript ?? "") });
    if (link.phase !== "connected") return items;
    const act = (action: WaMsgAction) => () => void msgAction(m, action);
    const age = Date.now() / 1000 - m.ts;
    if (!m.revoked) {
      items.push(
        m.starred
          ? { label: tk("Desfavoritar"), icon: StarOff, run: act({ op: "star", on: false }) }
          : { label: tk("Favoritar"), icon: Star, run: act({ op: "star", on: true }) },
      );
      if (m.kind === "text" || m.hasMedia) items.push({ label: tk("Encaminhar…"), icon: Forward, run: () => startForward(m) });
      if (m.text) items.push({ label: tk("Copiar o texto"), icon: Copy, run: () => void copyText(m.text ?? "") });
      if (m.fromMe && m.kind === "text" && age <= 15 * 60) items.push({ label: tk("Editar"), icon: Pencil, run: () => startEdit(m) });
      if (m.fromMe && age <= 2 * 86400) {
        items.push({
          label: tk("Apagar para todos"),
          icon: Trash2,
          danger: true,
          run: () =>
            (confirming = {
              title: t("Apagar para todos?"),
              message: t("A mensagem some para todos na conversa; no lugar dela fica um aviso de que foi apagada."),
              label: t("Apagar para todos"),
              run: act({ op: "revoke" }),
            }),
        });
      }
    }
    items.push({
      label: tk("Apagar para mim"),
      icon: Trash,
      danger: true,
      run: () =>
        (confirming = {
          title: t("Apagar para você?"),
          message: t("A mensagem sai deste computador e dos seus aparelhos; quem está na conversa continua vendo."),
          label: t("Apagar para mim"),
          run: act({ op: "delete" }),
        }),
    });
    return items;
  }

  async function msgAction(m: WaMsg, action: WaMsgAction) {
    const current = chatId;
    if (!current) return;
    try {
      const updated = await api.waMsgAction(service.id, current, m.id, action);
      if (current !== chatId) return;
      if (updated) receive(updated);
      else messages = messages.filter((x) => x.id !== m.id);
    } catch (err) {
      ontoast(errorMessage(err));
    }
  }

  async function copyText(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      ontoast(t("Copiado"));
    } catch {
      ontoast(text);
    }
  }

  // Editar (R32): o texto vai ao campo; Enter salva, Esc cancela.
  let editing = $state<WaMsg | null>(null);
  let savedDraft = "";
  function startEdit(m: WaMsg) {
    // Com arquivos na prévia, o texto do campo é a legenda deles.
    if (pending.length) {
      ontoast(t("Envie ou cancele os arquivos antes de editar uma mensagem."));
      return;
    }
    if (!editing) savedDraft = draft;
    editing = m;
    replyTo = null;
    draft = m.text ?? "";
    void tick().then(() => {
      autosize();
      field?.focus();
    });
  }
  function cancelEdit() {
    editing = null;
    draft = savedDraft;
    savedDraft = "";
    void tick().then(autosize);
  }
  async function saveEdit() {
    const m = editing;
    const current = chatId;
    const text = draft.trim();
    if (!m || !current || sending || !text) return;
    if (text === (m.text ?? "").trim()) return cancelEdit();
    sending = true;
    try {
      const updated = await api.waMsgAction(service.id, current, m.id, { op: "edit", text });
      if (current === chatId && updated) receive(updated);
      if (editing === m) cancelEdit();
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      sending = false;
      field?.focus();
    }
  }

  // Encaminhar (R34): até 5 conversas.
  const FORWARD_MAX = 5;
  let forwarding = $state<WaMsg | null>(null);
  let forwardTo = $state<string[]>([]);
  let forwardFilter = $state("");
  let forwardBusy = $state(false);
  const forwardList = $derived.by(() => {
    const q = forwardFilter.trim().toLowerCase();
    const list = chats.filter((c) => !c.locked || locked.open);
    return q ? list.filter((c) => chatTitle(c).toLowerCase().includes(q) || (c.phone ?? "").includes(q.replace(/\D/g, "") || "\u0000")) : list;
  });
  function startForward(m: WaMsg) {
    forwarding = m;
    forwardTo = [];
    forwardFilter = "";
  }
  function toggleForward(id: string) {
    if (forwardTo.includes(id)) forwardTo = forwardTo.filter((x) => x !== id);
    else if (forwardTo.length < FORWARD_MAX) forwardTo = [...forwardTo, id];
  }
  async function sendForward() {
    const m = forwarding;
    const current = chatId;
    if (!m || !current || !forwardTo.length || forwardBusy) return;
    forwardBusy = true;
    try {
      const n = await api.waForward(service.id, current, m.id, forwardTo);
      forwarding = null;
      ontoast(n === 1 ? t("Mensagem encaminhada.") : t("Mensagem encaminhada para {n} conversas.", { n }));
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      forwardBusy = false;
    }
  }

  // Conversa nova pelo número (R38).
  let newChatOpen = $state(false);
  let newPhone = $state("");
  let newBusy = $state(false);
  let newError = $state("");
  // Enquete nova (R51).
  let pollOpen = $state(false);
  let pollBusy = $state(false);
  let pollError = $state("");
  async function createPoll(question: string, options: string[], multi: boolean) {
    const current = chatId;
    if (!current || pollBusy) return;
    pollBusy = true;
    pollError = "";
    try {
      const sent = await api.waPollCreate(service.id, current, question, options, multi);
      pollOpen = false;
      if (current !== chatId) return;
      receive(sent);
      toBottom();
    } catch (err) {
      pollError = errorMessage(err);
    } finally {
      pollBusy = false;
    }
  }

  // Meu perfil (R53).
  let profileOpen = $state(false);
  let profile = $state<WaProfile | null>(null);
  let profileLoading = $state(false);
  let profileError = $state("");
  let profileBusy = $state(false);
  async function loadProfile() {
    profileLoading = true;
    profileError = "";
    try {
      profile = await api.waProfile(service.id);
    } catch (err) {
      profileError = errorMessage(err);
    } finally {
      profileLoading = false;
    }
  }
  function openProfile() {
    profileOpen = true;
    profile = null;
    void loadProfile();
  }
  async function runProfile(op: () => Promise<void>) {
    profileBusy = true;
    profileError = "";
    try {
      await op();
      await loadProfile();
    } catch (err) {
      profileError = errorMessage(err);
    } finally {
      profileBusy = false;
    }
  }
  function saveProfile(change: WaProfileChange) {
    void runProfile(() => api.waProfileSet(service.id, change));
  }
  function profilePhoto(jpeg: Uint8Array) {
    void runProfile(() => api.waPhotoBytes(service.id, null, jpeg));
  }

  // Grupo novo (R54) e entrar por link (R57).
  let groupOpen = $state(false);
  let groupBusy = $state(false);
  let groupError = $state("");
  async function createGroup(name: string, members: string[]) {
    if (groupBusy) return;
    groupBusy = true;
    groupError = "";
    try {
      const made = await api.waGroupCreate(service.id, name, members);
      groupOpen = false;
      if (made.failed.length) ontoast(t("Ficaram de fora: {lista}", { lista: failedText(made.failed) }));
      view = "chats";
      filter = "";
      await loadChats();
      void openChat(made.chat);
    } catch (err) {
      groupError = errorMessage(err);
    } finally {
      groupBusy = false;
    }
  }
  let joinOpen = $state(false);
  let joinBusy = $state(false);
  let joinError = $state("");
  let joinPreview = $state<WaGroupPreview | null>(null);
  async function previewJoin(link: string) {
    if (joinBusy) return;
    joinBusy = true;
    joinError = "";
    joinPreview = null;
    try {
      joinPreview = (await api.waGroupJoin(service.id, link, false)).preview ?? null;
    } catch (err) {
      joinError = errorMessage(err);
    } finally {
      joinBusy = false;
    }
  }
  async function joinGroup(link: string) {
    if (joinBusy) return;
    joinBusy = true;
    joinError = "";
    try {
      const r = await api.waGroupJoin(service.id, link, true);
      joinOpen = false;
      joinPreview = null;
      if (r.pending) {
        ontoast(t("Pedido enviado: um administrador precisa aprovar."));
        return;
      }
      view = "chats";
      filter = "";
      await loadChats();
      if (r.chat) void openChat(r.chat);
    } catch (err) {
      joinError = errorMessage(err);
    } finally {
      joinBusy = false;
    }
  }
  function newMenu(e: MouseEvent) {
    openMenu(e, [
      {
        label: t("Conversa pelo número"),
        icon: MessageSquarePlus,
        run: () => {
          newChatOpen = true;
          newPhone = "";
          newError = "";
        },
      },
      {
        label: t("Grupo novo"),
        icon: UsersRound,
        run: () => {
          groupOpen = true;
          groupError = "";
        },
      },
      {
        label: t("Entrar num grupo por link"),
        icon: LinkIcon,
        run: () => {
          joinOpen = true;
          joinError = "";
          joinPreview = null;
        },
      },
    ]);
  }

  async function startNewChat(e: SubmitEvent) {
    e.preventDefault();
    if (newBusy || !newPhone.trim()) return;
    newBusy = true;
    newError = "";
    try {
      const jid = await api.waNewChat(service.id, newPhone);
      newChatOpen = false;
      newPhone = "";
      view = "chats";
      filter = "";
      await loadChats();
      void openChat(jid);
    } catch (err) {
      newError = errorMessage(err);
    } finally {
      newBusy = false;
    }
  }

  function mediaLine(m: WaMsg) {
    const parts = [kindLabel(m.kind, m.fileName)];
    if (m.seconds) parts.push(duration(m.seconds));
    if (m.size) parts.push(size(m.size));
    return parts.filter(Boolean).join(" · ");
  }


  // Texto, arquivo ou gravação por enviar, ou um diálogo com texto digitado
  // (enquete, grupo novo, perfil): o Papeo não se atualiza sozinho no meio
  // (spec 10, R11). A limpeza solta a chave ao trocar de conta e ao fechar.
  const unsent = $derived(
    !!draft.trim() || pending.length > 0 || uploading || sending || !!recording || !!editing || pollOpen || groupOpen || profileOpen,
  );
  const holdKey = $derived(`wa:${service.id}`);
  $effect(() => {
    const key = holdKey;
    holdUpdate(key, unsent);
    return () => holdUpdate(key, false);
  });
</script>

<svelte:document
  onpaste={documentPaste}
  onpointerdown={(e) => (lastClickInside = e.target instanceof Node && !!root?.contains(e.target))}
  onfocusin={(e) => {
    // Foco levado para fora do leitor (teclado): o colar deixa de ser dele.
    if (e.target instanceof Node && !root?.contains(e.target)) lastClickInside = false;
  }}
/>

<div class="wa" bind:this={root}>
  {#if !linkReady}
    <div class="notice"><LoaderCircle size={22} class="spin" /></div>
  {:else if !paired}
    <div class="notice">
      {#if link.phase === "verifying"}
        <LoaderCircle size={22} class="spin" />
        <p role="status">{t("Confirmando o vínculo com o WhatsApp…")}</p>
        <button class="btn" onclick={cancelLink}>{t("Cancelar")}</button>
      {:else if link.phase === "unavailable" && !link.error}
        <LoaderCircle size={22} class="spin" />
        <p role="status">{t("Desvinculando o WhatsApp…")}</p>
      {:else if link.phase === "interrupted" || link.phase === "unavailable"}
        <MessageCircle size={28} />
        {#if link.phase === "interrupted"}
          <h2>{t("Verificar vínculo do WhatsApp")}</h2>
          <p>{t("A sessão anterior foi interrompida. Para proteger suas conversas, o Papeo só abrirá o histórico depois de confirmar o vínculo com o WhatsApp.")}</p>
        {:else}
          <h2>{t("Histórico do WhatsApp indisponível")}</h2>
          <p>{t("Para preservar os dados, use o site enquanto verifica o armazenamento. Desvincule apenas se quiser apagar as conversas deste computador.")}</p>
        {/if}
        {#if confirmUnlink}
          <div class="confirm" role="alertdialog" aria-label={t("Desvincular o WhatsApp")}>
            <p>{t("Isso apaga as conversas guardadas neste computador. No celular, confira se o Papeo ainda aparece em Aparelhos conectados.")}</p>
            <div class="actions">
              <button class="btn btn-danger" onclick={unlink} disabled={unlinking}>{t("Desvincular")}</button>
              <button class="btn" onclick={() => (confirmUnlink = false)} disabled={unlinking}>{t("Cancelar")}</button>
            </div>
          </div>
        {:else}
          <div class="actions">
            {#if link.phase === "interrupted"}
              <button class="btn btn-primary" onclick={startLink} disabled={linkBusy}>{t("Verificar vínculo")}</button>
            {/if}
            <button class="btn" onclick={useSite}><Globe size={15} /> {t("Usar o site")}</button>
            <button class="btn" onclick={() => (confirmUnlink = true)}>{t("Desvincular")}</button>
          </div>
        {/if}
      {:else if link.phase === "linking"}
        <h2>{t("Vincular o WhatsApp")}</h2>
        {#if link.code}
          <p>{t("No celular, abra o WhatsApp → Configurações → Aparelhos conectados → Conectar um aparelho → Conectar com número de telefone e digite este código:")}</p>
          <p class="pair-code" aria-label={t("Código para digitar no celular")}>{link.code}</p>
        {:else if link.qr}
          <p>{t("No celular, abra o WhatsApp → Configurações → Aparelhos conectados → Conectar um aparelho e aponte a câmera para o código:")}</p>
          <!-- SVG do Papeo (`qr::svg`) como `data:` num `<img>`: nada de HTML vindo de evento. -->
          {#if link.qr.startsWith("data:image/svg+xml;base64,")}
            <img class="qr" src={link.qr} alt={t("Código QR para vincular")} />
          {/if}
          <p class="muted small">{t("O código muda a cada poucos segundos; a tela acompanha.")}</p>
        {:else}
          <p class="muted"><LoaderCircle size={14} class="spin" /> {t("Pedindo o código ao WhatsApp…")}</p>
        {/if}
        <div class="actions"><button class="btn" onclick={cancelLink}>{t("Cancelar")}</button></div>
      {:else if !accepted}
        <MessageCircle size={28} />
        {#if link.loggedOut}
          <p class="error" role="alert">{t("O celular desconectou o Papeo. O histórico anterior está bloqueado. Vincule de novo para continuar.")}</p>
        {/if}
        <p>
          <strong>{service.name}</strong>
          {t("pode abrir no leitor do Papeo: as conversas sem o site do WhatsApp, mais leve e rápido.")}
        </p>
        <div class="warning" role="note">
          <TriangleAlert size={18} />
          <div>
            <p><strong>{t("Experimental e não oficial.")}</strong></p>
            <p>{t("O WhatsApp não oferece acesso para apps como o Papeo. O leitor se conecta como o WhatsApp Web, como mais um aparelho conectado ao seu celular. O WhatsApp pode desconectar esse aparelho e, em casos raros, restringir contas que usam apps não oficiais. Se isso for um risco para você, continue pelo site.")}</p>
          </div>
        </div>
        <div class="actions">
          <button class="btn btn-primary" onclick={() => (accepted = true)}>{t("Entendi, vincular")}</button>
          <button class="btn" onclick={useSite}><Globe size={15} /> {t("Usar o site")}</button>
        </div>
      {:else}
        <h2>{t("Vincular o WhatsApp")}</h2>
        {#if link.expired}
          <p class="error" role="alert">{t("O tempo para escanear o código acabou. Tente de novo.")}</p>
        {/if}
        <fieldset class="how">
          <legend class="sr-only">{t("Como vincular")}</legend>
          <label class="choice">
            <input type="radio" name="wa-how" value={false} bind:group={byPhone} />
            <QrCode size={16} />
            <span>{t("Código QR")} <span class="muted">{t("(escaneie com o celular)")}</span></span>
          </label>
          <label class="choice">
            <input type="radio" name="wa-how" value={true} bind:group={byPhone} />
            <Smartphone size={16} />
            <span>{t("Número de telefone")} <span class="muted">{t("(digite um código no celular)")}</span></span>
          </label>
        </fieldset>
        {#if byPhone}
          <input
            class="input phone"
            type="tel"
            inputmode="tel"
            autocomplete="tel"
            bind:value={phone}
            placeholder={t("+55 11 98765-4321")}
            aria-label={t("Número do celular com o código do país")}
            onkeydown={(e) => e.key === "Enter" && void startLink()}
          />
        {/if}
        <div class="actions">
          <button class="btn btn-primary" onclick={startLink} disabled={linkBusy}>
            {#if linkBusy}<LoaderCircle size={15} class="spin" />{/if}
            {byPhone ? t("Gerar o código") : t("Mostrar o código QR")}
          </button>
          <button class="btn" onclick={() => (accepted = false)}>{t("Voltar")}</button>
        </div>
      {/if}
      {#if link.error && link.phase !== "linking"}<p class="error" role="alert">{link.error}</p>{/if}
      {#if linkError}<p class="error" role="alert">{linkError}</p>{/if}
    </div>
  {:else}
    <section class="rooms" class:hide-narrow={!!chatId || !!channel} aria-label={t("Conversas")}>
      <div class="tabs" role="tablist" aria-label={t("Seções do WhatsApp")} tabindex="-1" onkeydown={tabKeys}>
        {#each TABS as tb (tb.id)}
          {@const Icon = tb.icon}
          <button
            id="wa-tab-{tb.id}"
            class="tab"
            class:on={tab === tb.id}
            role="tab"
            aria-selected={tab === tb.id}
            aria-controls="wa-tabpanel"
            tabindex={tab === tb.id ? 0 : -1}
            title={t(tb.label)}
            onclick={() => selectTab(tb.id)}
          ><Icon size={15} /><span>{t(tb.label)}</span></button>
        {/each}
      </div>
      <div class="tabpanel" id="wa-tabpanel" role="tabpanel" aria-labelledby="wa-tab-{tab}">
      {#if tab === "chats"}
      <div class="rooms-bar">
        <div class="search">
          <Search size={14} />
          <input bind:value={filter} placeholder={t("Buscar conversa")} aria-label={t("Buscar conversa")} />
          {#if filter}<button class="icon-btn ghost" onclick={() => (filter = "")} aria-label={t("Limpar a busca")}><X size={13} /></button>{/if}
        </div>
        <button
          class="icon-btn ghost"
          onclick={newMenu}
          disabled={link.phase !== "connected"}
          aria-label={t("Conversa nova")}
          aria-haspopup="menu"
          title={t("Conversa nova, grupo novo ou entrar por link")}
        ><MessageSquarePlus size={16} /></button>
        <button
          class="icon-btn ghost"
          onclick={openLabels}
          aria-label={t("Etiquetas")}
          aria-haspopup="dialog"
          title={t("Mensagens etiquetadas")}
        ><Tag size={16} /></button>
        <button
          class="icon-btn ghost"
          onclick={openProfile}
          disabled={link.phase !== "connected"}
          aria-label={t("Meu perfil")}
          title={t("Meu perfil")}
        ><UserRound size={16} /></button>
      </div>
      {#if view !== "chats"}
        <div class="view-head">
          <button
            class="icon-btn ghost"
            onclick={() => (view === "locked" ? closeLocked() : (view = "chats"))}
            aria-label={view === "locked" ? t("Fechar as trancadas") : t("Voltar às conversas")}
            title={view === "locked" ? t("Fechar as trancadas") : t("Voltar às conversas")}
          ><ArrowLeft size={16} /></button>
          <strong>{view === "archived" ? t("Arquivadas") : t("Trancadas")}</strong>
          {#if view === "locked"}<span class="view-note">{t("Fecham sozinhas em 10 min ou quando o Papeo bloqueia.")}</span>{/if}
        </div>
      {/if}
      <ul class="room-list">
        {#if chatsError}
          <li class="empty error" role="alert">{chatsError} <button class="btn" onclick={() => loadChats()}>{t("Tentar de novo")}</button></li>
        {:else if !shown.length}
          <li class="empty">
            {#if filter}
              {t("Nada encontrado.")}
            {:else if view === "archived"}
              {t("Nenhuma conversa arquivada.")}
            {:else if view === "locked"}
              {t("Nenhuma conversa trancada.")}
            {:else if link.phase === "connected"}
              {t("Nenhuma conversa ainda. As recentes chegam do celular em instantes.")}
            {:else}
              {t("Nenhuma conversa guardada neste computador.")}
            {/if}
          </li>
        {/if}
        {#if view === "chats" && !filter && !chatsError}
          {#if archivedCount}
            <li>
              <button class="room special" class:unread={archivedUnread} onclick={() => (view = "archived")}>
                <span class="avatar"><Archive size={16} /></span>
                <span class="room-text"><span class="line"><span class="name">{t("Arquivadas")}</span><span class="date">{archivedCount}</span></span></span>
              </button>
            </li>
          {/if}
          {#if locked.count}
            <li>
              <button class="room special" class:unread={locked.unread > 0} onclick={() => openLocked()}>
                <span class="avatar"><Lock size={16} /></span>
                <span class="room-text">
                  <span class="line">
                    <span class="name">{t("Trancadas")}</span>
                    {#if locked.unread}<span class="badge">{locked.unread > 99 ? "99+" : locked.unread}</span>{/if}
                  </span>
                </span>
              </button>
            </li>
          {/if}
        {/if}
        {#each shown as c (c.id)}
          <li class="room-item">
            <button
              class="room"
              class:on={c.id === chatId}
              class:unread={c.unread > 0 || c.markedUnread}
              onclick={() => openChat(c.id)}
              oncontextmenu={(e) => openMenu(e, chatMenu(c))}
            >
              <span class="avatar" use:avatarOf={c.id}>
                {#if avatars[c.id]}<img src={avatars[c.id]} alt="" />{:else if c.group}<Users size={17} />{:else if c.name?.trim()}{initials(c.name)}{:else}<User size={17} />{/if}
              </span>
              <span class="room-text">
                <span class="line">
                  <span class="name">{chatTitle(c)}</span>
                  <span class="date">{when(c.ts)}</span>
                </span>
                <span class="line">
                  <span class="last">{preview(c.last, c.group)}</span>
                  {#if c.remindAt}<span class="muted-icon" title={t("Lembrete: {quando}", { quando: when(c.remindAt) })}><AlarmClock size={12} /></span>{/if}
                  {#if c.pinned}<span class="muted-icon" title={t("Fixada")}><Pin size={12} /></span>{/if}
                  {#if c.muted}<span class="muted-icon" title={t("Silenciada")}><BellOff size={12} /></span>{/if}
                  {#if c.unread}
                    <span class="badge" class:quiet={c.muted}>{c.unread > 99 ? "99+" : c.unread}</span>
                  {:else if c.markedUnread}
                    <span class="badge dot" class:quiet={c.muted} title={t("Marcada como não lida")}></span>
                  {/if}
                </span>
              </span>
            </button>
            <button class="icon-btn ghost room-more" onclick={(e) => openMenu(e, chatMenu(c))} aria-label={t("Mais ações")} title={t("Mais ações")}>
              <Ellipsis size={15} />
            </button>
          </li>
        {/each}
      </ul>
      {:else if tab === "status"}
        <StatusPanel id={service.id} connected={link.phase === "connected"} {ontoast} />
      {:else if tab === "channels"}
        <ChannelsPanel
          bind:this={channelsPanel}
          id={service.id}
          connected={link.phase === "connected"}
          openJid={channelId}
          bind:channels
          bind:pictures={channelPictures}
          onopen={(jid) => (channelId = jid)}
        />
      {:else}
        <CommunitiesPanel
          id={service.id}
          connected={link.phase === "connected"}
          {ontoast}
          onopenchat={(c) => void openFromCommunity(c)}
          onjoined={loadChats}
        />
      {/if}
      </div>
      <div class="foot">
        {#if link.storageError}
          <p class="status" role="alert"><CircleAlert size={13} /> {t("Não foi possível salvar o histórico. Libere espaço e mantenha o Papeo aberto enquanto ele tenta novamente.")}</p>
        {/if}
        {#if link.phase === "connecting"}
          <p class="status wait"><LoaderCircle size={13} class="spin" /> {t("Conectando ao WhatsApp…")}</p>
        {:else if link.phase === "offline"}
          <p class="status"><CircleAlert size={13} /> {link.error ?? t("Sem conexão; o Papeo tenta de novo sozinho.")}</p>
        {/if}
        {#if confirmUnlink}
          <div class="confirm" role="alertdialog" aria-label={t("Desvincular o WhatsApp")}>
            <p>{t("Desvincular tira o Papeo dos aparelhos conectados do celular e apaga as conversas guardadas neste computador.")}</p>
            <div class="actions">
              <button class="btn btn-danger" onclick={unlink} disabled={unlinking}>
                {#if unlinking}<LoaderCircle size={14} class="spin" />{/if}
                {t("Desvincular")}
              </button>
              <button class="btn" onclick={() => (confirmUnlink = false)} disabled={unlinking}>{t("Cancelar")}</button>
            </div>
          </div>
        {:else}
          <button class="link-btn" onclick={onsite}><Globe size={13} /> {t("Abrir no site")}</button>
          <button class="link-btn" onclick={() => (confirmUnlink = true)}><Unlink size={13} /> {t("Desvincular")}</button>
        {/if}
      </div>
    </section>

    {#if channel}
      <section class="chat" aria-label={t("Canal")}>
        <ChannelFeed
          id={service.id}
          {channel}
          picture={channelPictures[channel.jid]}
          connected={link.phase === "connected"}
          {ontoast}
          onback={() => (channelId = null)}
          onchange={() => void channelsPanel?.reload()}
          onleft={() => {
            channelId = null;
            void channelsPanel?.reload();
          }}
        />
      </section>
    {:else if tab !== "chats"}
      <section class="chat hide-narrow" aria-label={t("Conversa")}>
        <div class="placeholder">
          {#if tab === "channels"}<Megaphone size={28} /><span>{t("Escolha um canal.")}</span>
          {:else if tab === "status"}<CircleDashed size={28} /><span>{t("Abra o status de um contato.")}</span>
          {:else}<UsersRound size={28} /><span>{t("Escolha uma comunidade.")}</span>{/if}
        </div>
      </section>
    {:else}
    <section
      class="chat"
      class:hide-narrow={!chatId}
      aria-label={t("Conversa")}
      ondragenter={dragEnter}
      ondragover={dragOver}
      ondragleave={dragLeave}
      ondrop={drop}
    >
      {#if !chatId}
        <div class="placeholder"><MessageCircle size={28} /><span>{t("Escolha uma conversa.")}</span></div>
      {:else}
        <header class="chat-head">
          <button class="icon-btn ghost back" onclick={closeChat} aria-label={t("Voltar às conversas")}><ArrowLeft size={17} /></button>
          <span class="avatar small">
            {#if avatars[chatId]}<img src={avatars[chatId]} alt="" />{:else if chat?.group}<Users size={14} />{:else if chat?.name?.trim()}{initials(chat.name)}{:else}<User size={14} />{/if}
          </span>
          <div class="chat-title">
            <h2>{chat ? chatTitle(chat) : ""}</h2>
            {#if presenceLine}<span class="sub live">{presenceLine}</span>{:else if chat && !chat.group && chat.name && chat.phone}<span class="sub">{chat.phone}</span>{/if}
          </div>
          {#if chat && !chat.locked && chatId}
            {#if !chat.ephemeral}
              <AssistButton {service} origin={{kind:"whatsapp", chat:chatId, message:null}} source={()=>visible}
                insert={editing ? undefined : value=>{draft=(draft?draft+"\n":"")+value;}}/>
            {/if}
            <FollowButton {service} title={chatTitle(chat)} person={chatTitle(chat)} origin={{kind:"whatsapp", chat:chatId, message:null}}/>
          {/if}
          {#if chat?.muted}<span class="muted-icon" title={t("Silenciada")}><BellOff size={14} /></span>{/if}
          {#if chat?.ephemeral}<span class="muted-icon" title={t("Mensagens temporárias: {prazo}", { prazo: ephemeralLabel(chat.ephemeral) })}><Timer size={14} /></span>{/if}
          <button
            class="icon-btn"
            class:pressed={searchOpen}
            onclick={() => (searchOpen ? closeSearch() : (searchOpen = true))}
            aria-pressed={searchOpen}
            title={t("Buscar nesta conversa")}
            aria-label={t("Buscar nesta conversa")}
          ><Search size={16} /></button>
          <button
            class="icon-btn"
            class:pressed={infoOpen}
            onclick={() => (infoOpen ? closeInfo() : openInfo())}
            aria-pressed={infoOpen}
            title={t("Dados da conversa")}
            aria-label={t("Dados da conversa")}
          ><Info size={16} /></button>
          <button
            class="icon-btn"
            class:pressed={starredOnly}
            onclick={toggleStarred}
            disabled={starredBusy}
            aria-pressed={starredOnly}
            title={t("Só as favoritas")}
            aria-label={t("Só as favoritas")}
          ><Star size={16} /></button>
          {#if oncall && chat && !chat.group}
            {@const callee = chat.id}
            <button class="icon-btn" onclick={() => oncall(callee)} title={t("Ligar (voz)")} aria-label={t("Ligar (voz)")}><Phone size={16} /></button>
            <button class="icon-btn" onclick={onsite} title={t("Chamada de vídeo (abre o site do WhatsApp)")} aria-label={t("Chamada de vídeo (abre o site do WhatsApp)")}><Video size={16} /></button>
          {:else}
            <button class="icon-btn" onclick={onsite} title={t("Chamada (abre o site do WhatsApp)")} aria-label={t("Chamada (abre o site do WhatsApp)")}><Phone size={16} /></button>
          {/if}
          {#if chat}
            {@const current = chat}
            <button class="icon-btn" onclick={(e) => openMenu(e, chatMenu(current))} aria-label={t("Mais ações da conversa")} title={t("Mais ações da conversa")}><EllipsisVertical size={16} /></button>
          {/if}
        </header>
        {#if searchOpen}
          <div class="search-bar">
            <Search size={14} />
            <!-- svelte-ignore a11y_autofocus -->
            <input
              type="search"
              bind:value={searchQuery}
              oninput={runSearch}
              onkeydown={(e) => e.key === "Escape" && closeSearch()}
              placeholder={t("Buscar nesta conversa")}
              aria-label={t("Buscar nesta conversa")}
              autofocus
            />
            {#if searchBusy}<LoaderCircle size={14} class="spin" />{/if}
            <button class="icon-btn ghost" onclick={closeSearch} aria-label={t("Fechar a busca")} title={t("Fechar a busca")}><X size={14} /></button>
          </div>
          {#if searchQuery.trim() && !searchBusy}
            <ul class="search-results">
              {#each searchResults as f (f.id)}
                <li>
                  <button onclick={() => goToFound(f)}>
                    <span class="found-head"><strong>{f.fromMe ? t("Você") : f.senderName || (chat ? chatTitle(chat) : "")}</strong><span>{when(f.ts)}</span></span>
                    <span class="found-text">{f.text || summary(f.kind, "")}</span>
                  </button>
                </li>
              {:else}
                <li class="found-none">{t("Nada encontrado nas mensagens guardadas.")}</li>
              {/each}
            </ul>
          {/if}
        {/if}
        {#if visible.length > 150}<HistoryMode bind:full={fullHistory} />{/if}
        <div class="messages" bind:this={scroller}>
          {#if loadingChat && !messages.length}
            <div class="placeholder"><LoaderCircle size={20} class="spin" /></div>
          {:else if chatError}
            <div class="placeholder error" role="alert">{chatError}</div>
          {:else}
            {#if starredOnly}
              {#if !visible.length}<p class="history-note">{t("Nenhuma favorita entre as mensagens guardadas neste computador.")}</p>{/if}
            {:else if more}
              <div class="older" use:nearTop>{#if olderBusy}<LoaderCircle size={15} class="spin" />{/if}</div>
            {:else if messages.length}
              <div class="phone-older" use:phoneNear>
                <p class="history-note" class:idle={phoneAsk === "idle"} role="status">
                  {#if phoneAsk === "asking"}<LoaderCircle size={13} class="spin" /> {t("Carregando mensagens do celular…")}
                  {:else if phoneAsk === "silent"}{t("O celular não respondeu.")}
                  {:else if phoneAsk === "error"}{phoneError}
                  {:else if phoneAsk === "none"}{t("Não há mensagens mais antigas no celular.")}{/if}
                </p>
                {#if phoneAsk === "idle"}
                  <button class="link-btn" onclick={askPhone}><Smartphone size={13} /> {t("Buscar mensagens mais antigas no celular")}</button>
                {:else if phoneAsk === "silent" || phoneAsk === "error"}
                  <button class="link-btn" onclick={askPhone}>{t("Tentar de novo")}</button>
                {/if}
              </div>
            {/if}
            {#if chat?.ephemeral && !starredOnly}
              <p class="history-note"><Timer size={12} /> {t("Mensagens temporárias ligadas: as novas somem depois de {prazo}.", { prazo: ephemeralLabel(chat.ephemeral) })}</p>
            {/if}
            {#each visible as m, i (m.id)}
              {@const h = head(i)}
              <HistoryRow enabled={visible.length > 150 && !fullHistory} msg={m.id} keep={flashId === m.id}>
              {#if h.day}<div class="day"><span>{day(m.ts)}</span></div>{/if}
              {#if m.call}
                <div class="call-line" class:missed={m.call.outcome === "missed" && !m.fromMe} data-msg={m.id}>
                  {#if m.call.video}<Video size={13} />{:else}<Phone size={13} />{/if}
                  <span>{callLabel(m.call, m.fromMe)}</span>
                  <span class="time">{time(m.ts)}</span>
                </div>
              {:else}
              <div
                class="msg"
                class:own={m.fromMe}
                class:first={h.first}
                class:flash={flashId === m.id}
                data-msg={m.id}
                role="group"
                oncontextmenu={(e) => !m.pending && openMenu(e, msgMenu(m))}
              >
                {#if h.author}<span class="author">{author(m)}</span>{/if}
                <div use:deferBubble class="bubble" class:sticker={m.kind === "sticker" && !m.revoked}>
                  {#if chatLabels.has(m.id)}
                    {@const l = chatLabels.get(m.id)!}
                    <button
                      class="label-chip"
                      onclick={() => startLabel(m)}
                      title={l.note ? t("Etiqueta posta em {data}: {nota}", { data: labelStamp(l.at), nota: l.note }) : t("Etiqueta posta em {data}", { data: labelStamp(l.at) })}
                      aria-label={t("Etiqueta {nome}, posta em {data}. Mudar ou tirar.", { nome: l.name, data: labelStamp(l.at) })}
                    ><Tag size={11} /><span class="label-name">{l.name}</span><span class="label-date">{labelDay(l.at)}</span></button>
                  {/if}
                  {#if m.forwarded && !m.revoked}<span class="forwarded"><Forward size={12} /> {t("Encaminhada")}</span>{/if}
                  {#if m.revoked}
                    <span class="gone"><Ban size={13} /> {m.fromMe ? t("Você apagou esta mensagem") : t("Mensagem apagada")}</span>
                  {:else}
                    {#if m.quote}
                      <button class="quote" onclick={() => jumpTo(m.quote!.id)} title={t("Ir para a mensagem citada")}>
                        {summary(m.quote.kind, m.quote.text) || t("Mensagem")}
                      </button>
                    {/if}
                    {#if m.viewOnce}
                      <span class="media once"><EyeOff size={14} /> {kindLabel(m.kind)} · {t("Visualização única: abra no celular.")}</span>
                    {:else if m.kind === "sticker"}
                      {#if m.hasMedia}
                        <span use:visualOf={m}>
                          {#if visuals[m.id]}<img class="sticker-img" src={visuals[m.id]} alt={kindLabel(m.kind)} />{:else}<span class="sticker-img wait" aria-label={kindLabel(m.kind)}></span>{/if}
                        </span>
                      {:else}
                        <span class="media">{kindLabel(m.kind)}</span>
                      {/if}
                    {:else if m.kind === "image"}
                      {#if m.hasMedia || m.thumb}
                        <button
                          class="photo"
                          style:aspect-ratio={ratio(m)}
                          onclick={() => viewPhoto(m)}
                          disabled={!m.hasMedia || fileBusy === m.id}
                          title={t("Abrir a foto")}
                          use:visualOf={m}
                        >
                          {#if visuals[m.id]}
                            <img src={visuals[m.id]} alt={m.text || kindLabel(m.kind)} />
                          {:else if m.thumb}
                            <img class="blur" src={`data:image/jpeg;base64,${m.thumb}`} alt={m.text || kindLabel(m.kind)} />
                          {/if}
                          {#if fileBusy === m.id || (m.hasMedia && !visuals[m.id])}
                            <span class="photo-wait"><LoaderCircle size={18} class="spin" /></span>
                          {/if}
                        </button>
                      {:else}
                        <span class="media">{mediaLine(m)}</span>
                      {/if}
                    {:else if m.kind === "video"}
                      {#if videos[m.id]}
                        <!-- svelte-ignore a11y_media_has_caption -->
                        <video class="video" controls autoplay data-media-id={m.id} src={videos[m.id]} onpause={prunePlayers} onended={prunePlayers} onerror={() => videoFailed(m)}></video>
                      {:else if m.thumb || m.hasMedia}
                        <button
                          class="thumb"
                          class:empty={!m.thumb}
                          onclick={() => playVideo(m)}
                          disabled={!m.hasMedia || fileBusy === m.id}
                          title={t("Tocar o vídeo")}
                          aria-label={t("Tocar o vídeo")}
                        >
                          {#if m.thumb}<img src={`data:image/jpeg;base64,${m.thumb}`} alt={kindLabel(m.kind)} />{/if}
                          <span class="play-badge">{#if fileBusy === m.id}<LoaderCircle size={18} class="spin" />{:else}<Play size={18} />{/if}</span>
                        </button>
                      {/if}
                      {@render fileRow(m, mediaLine(m))}
                    {:else if m.kind === "voice" || m.kind === "audio"}
                      {#if audio[m.id]}
                        <!-- svelte-ignore a11y_media_has_caption -->
                        <audio class="player" controls autoplay data-media-id={m.id} src={audio[m.id]} onpause={prunePlayers} onended={prunePlayers} onerror={() => audioFailed(m)}></audio>
                      {:else}
                        <span class="file" class:busy={fileBusy === m.id}>
                          <button class="file-open" onclick={() => playAudio(m)} disabled={!m.hasMedia} title={t("Tocar")}>
                            {#if fileBusy === m.id}<LoaderCircle size={14} class="spin" />{:else}<Play size={14} />{/if}
                            <span class="file-name">{mediaLine(m)}</span>
                          </button>
                          {#if m.hasMedia}
                            <button class="file-save" onclick={() => openMedia(m, "save")} aria-label={t("Salvar em Downloads")} title={t("Salvar em Downloads")}><Download size={14} /></button>
                          {/if}
                        </span>
                      {/if}
                      {#if hearing?.chat === chatId && hearing.msg === m.id}
                        <span class="heard-busy" role="status">
                          <LoaderCircle size={13} class="spin" />
                          <span>{hearingLine(hearing)}</span>
                          <button class="link-btn" onclick={cancelTranscribe}>{t("Cancelar")}</button>
                        </span>
                      {:else if m.transcript}
                        <span class="heard">
                          <span class="heard-text">{m.transcript}</span>
                          <span class="heard-note"><AudioLines size={11} /> {t("Transcrito neste computador; pode ter erros.")}</span>
                        </span>
                      {:else if transcribable(m)}
                        <button class="link-btn heard-ask" onclick={() => transcribe(m)} disabled={!!hearing}><AudioLines size={12} /> {t("Transcrever")}</button>
                      {/if}
                    {:else if m.kind === "document"}
                      {@render fileRow(m, m.fileName ?? kindLabel(m.kind))}
                    {:else if m.kind === "poll" && m.poll}
                      {@const mine = myVote(m)}
                      {@const total = m.poll.votes?.length ?? 0}
                      <div class="poll">
                        <strong class="poll-q">{m.text}</strong>
                        <span class="poll-hint">{m.poll.selectable === 1 ? t("Escolha uma opção.") : t("Escolha uma ou mais opções.")}</span>
                        {#each m.poll.options as o (o)}
                          {@const n = pollCount(m, o)}
                          <button
                            class="poll-opt"
                            class:mine={mine.includes(o)}
                            onclick={() => vote(m, o)}
                            disabled={voting === m.id || link.phase !== "connected"}
                            aria-pressed={mine.includes(o)}
                          >
                            <span class="poll-mark">{#if mine.includes(o)}<Check size={12} />{/if}</span>
                            <span class="poll-name">{o}</span>
                            <span class="poll-n">{n}</span>
                            <span class="poll-bar" style:width={total ? `${Math.round((n / total) * 100)}%` : "0%"}></span>
                          </button>
                        {/each}
                        <span class="poll-hint">{total === 1 ? t("1 voto") : t("{n} votos", { n: total })}</span>
                      </div>
                    {:else if m.kind === "location" && m.geo}
                      {@const g = m.geo}
                      <div class="place">
                        {#if m.thumb}<img class="place-map" src={`data:image/jpeg;base64,${m.thumb}`} alt="" />{/if}
                        <span class="place-name"><MapPin size={14} /> {g.name || g.address || t("📍 Localização")}</span>
                        {#if g.name && g.address}<span class="place-address">{g.address}</span>{/if}
                        <button class="link-btn" onclick={() => void api.openUrl(mapUrl(g))}>{t("Abrir no mapa")}</button>
                      </div>
                    {:else if m.kind === "contact" && m.cards?.length}
                      <div class="cards">
                        {#each m.cards as c, k (k)}
                          <div class="card">
                            <span class="card-name"><Contact size={14} /> {c.name || t("Contato sem nome")}</span>
                            {#each c.phones ?? [] as ph, j (j)}
                              <span class="card-phone">
                                {ph.number}
                                {#if ph.wa}<button class="link-btn" onclick={() => chatWith(ph.wa!)}>{t("Conversar")}</button>{/if}
                              </span>
                            {/each}
                          </div>
                        {/each}
                      </div>
                    {:else if m.kind !== "text"}
                      <span class="media">{mediaLine(m)}</span>
                    {/if}
                    {#if m.link && !m.viewOnce}
                      {@const l = m.link}
                      <button class="link-card" onclick={() => void api.openUrl(l.url)} title={l.url}>
                        {#if l.thumb}<img src={`data:image/jpeg;base64,${l.thumb}`} alt="" />{/if}
                        <span class="link-text">
                          {#if l.title}<strong>{l.title}</strong>{/if}
                          {#if l.description}<span class="link-desc">{l.description}</span>{/if}
                          <span class="link-host">{host(l.url)}</span>
                        </span>
                      </button>
                    {/if}
                    {#if m.text && m.kind !== "document" && !m.poll && !m.geo && !m.cards?.length}
                      <span class="text">{#each pieces(m.text) as p, k (k)}{#if p.url}<a href={p.url} onclick={(e) => { e.preventDefault(); void api.openUrl(p.url!); }}>{p.text}</a>{:else}{#each withMentions(p.text, m.mentions) as q, j (j)}{#if q.mention}<span class="mention">{q.text}</span>{:else}{q.text}{/if}{/each}{/if}{/each}</span>
                    {:else if m.text && m.kind === "document" && m.text !== m.fileName}
                      <span class="text">{m.text}</span>
                    {/if}
                  {/if}
                  <span class="time">{#if m.starred}<span class="star" title={t("Favoritada")}><Star size={10} /></span>{/if}{#if m.edited && !m.revoked}{t("editada")} · {/if}{time(m.ts)}{#if m.fromMe && !m.revoked}{@render ticks(m)}{/if}</span>
                </div>
                {#if reactions(m).length}
                  <div class="reactions">
                    {#each reactions(m) as r (r.emoji)}
                      <button
                        class="reaction"
                        class:mine={r.mine}
                        onclick={() => react(m, r.emoji)}
                        disabled={m.revoked}
                        title={r.mine ? t("Tirar a sua reação") : t("Reagir com {emoji}", { emoji: r.emoji })}
                      >{r.emoji}{r.count > 1 ? ` ${r.count}` : ""}</button>
                    {/each}
                  </div>
                {/if}
                {#if !m.revoked && !m.pending && link.phase === "connected"}
                  <div class="msg-actions" class:open={picking === m.id}>
                    {#if picking === m.id}
                      {#each QUICK as e (e)}<button class="emoji" onclick={() => react(m, e)}>{e}</button>{/each}
                      <button class="icon-btn ghost" onclick={() => (picking = null)} aria-label={t("Fechar")}><X size={13} /></button>
                    {:else}
                      <button class="icon-btn ghost" onclick={() => (picking = m.id)} aria-label={t("Reagir")} title={t("Reagir")}><SmilePlus size={14} /></button>
                      <button class="icon-btn ghost" onclick={() => startReply(m)} aria-label={t("Responder")} title={t("Responder")}><Reply size={14} /></button>
                      <button class="icon-btn ghost" onclick={(e) => openMenu(e, msgMenu(m))} aria-label={t("Mais ações")} title={t("Mais ações")}><Ellipsis size={14} /></button>
                    {/if}
                  </div>
                {:else if !m.pending && (canLabel(m) || chatLabels.has(m.id))}
                  <!-- Sem conexão (ou apagada com etiqueta): só a etiqueta, que fica neste computador. -->
                  <div class="msg-actions">
                    <button class="icon-btn ghost" onclick={(e) => openMenu(e, msgMenu(m))} aria-label={t("Mais ações")} title={t("Mais ações")}><Ellipsis size={14} /></button>
                  </div>
                {/if}
              </div>
              {/if}
              </HistoryRow>
            {/each}
          {/if}
        </div>
        <div class="composer">
          {#if mentionQuery !== null && suggestions.length}
            <ul class="mentions" role="listbox" aria-label={t("Pessoas do grupo")}>
              {#each suggestions as p, i (p.jid)}
                <li role="option" aria-selected={i === mentionIndex}>
                  <button class:on={i === mentionIndex} onmousedown={(e) => e.preventDefault()} onclick={() => pickMention(p)}>
                    <strong>{personName(p)}</strong>{#if p.name && p.phone}<span>{p.phone}</span>{/if}
                  </button>
                </li>
              {/each}
            </ul>
          {/if}
          {#if editing}
            <div class="replying">
              <Pencil size={13} />
              <span><strong>{t("Editando")}</strong> {editing.text}</span>
              <button class="icon-btn ghost" onclick={cancelEdit} aria-label={t("Cancelar a edição")}><X size={13} /></button>
            </div>
          {:else if replyTo}
            <div class="replying">
              <Reply size={13} />
              <span><strong>{quoteAuthor(replyTo)}</strong> {summary(replyTo.kind, replyTo.text, replyTo.fileName) || t("Mensagem")}</span>
              <button class="icon-btn ghost" onclick={() => (replyTo = null)} aria-label={t("Cancelar a resposta")}><X size={13} /></button>
            </div>
          {/if}
          {#if pending.length}
            <PendingFiles
              files={pending}
              busy={uploading}
              note={pending.length === 1 && /^image\/(jpeg|png|webp)$/.test(pending[0].type) ? t("O texto escrito vai como legenda.") : draft.trim() ? t("O texto escrito vai em seguida.") : ""}
              onremove={(i) => (pending = pending.filter((_, k) => k !== i))}
              oncancel={() => {
                pending = [];
                field?.focus();
              }}
              onsend={() => void sendPending()}
            />
          {/if}
          {#if recording}
            <div class="write recording" role="group" aria-label={t("Gravando mensagem de voz")}>
              <button class="icon-btn ghost" onclick={() => stopRecording(false)} aria-label={t("Cancelar a gravação")} title={t("Cancelar a gravação")}><Trash2 size={16} /></button>
              <span class="rec-dot" aria-hidden="true"></span>
              <span class="rec-time">{duration(recordSecs) || "0:00"}</span>
              <span class="rec-label">{t("Gravando…")}</span>
              <button class="icon-btn send" onclick={() => stopRecording(true)} aria-label={t("Enviar a mensagem de voz")} title={t("Enviar a mensagem de voz")}><Send size={16} /></button>
            </div>
          {:else}
          <div class="write">
            <span class="emoji-wrap">
              <button
                class="icon-btn ghost"
                data-emoji-toggle
                onclick={() => (emojiOpen = !emojiOpen)}
                aria-expanded={emojiOpen}
                aria-label={t("Emojis")}
                title={t("Emojis")}
              ><Smile size={16} /></button>
              {#if emojiOpen}<EmojiPicker onpick={insertEmoji} onclose={closeEmoji} />{/if}
            </span>
            <button
              class="icon-btn ghost"
              onclick={attach}
              disabled={uploading || !!editing || link.phase !== "connected"}
              aria-label={t("Enviar arquivo")}
              title={t("Enviar arquivo (numa foto, o texto escrito vira a legenda)")}
            >
              {#if uploading}<LoaderCircle size={16} class="spin" />{:else}<Paperclip size={16} />{/if}
            </button>
            {#if !editing}
              <button
                class="icon-btn ghost"
                onclick={() => {
                  pollOpen = true;
                  pollError = "";
                }}
                disabled={link.phase !== "connected"}
                aria-label={t("Nova enquete")}
                title={t("Nova enquete")}
              ><ListChecks size={16} /></button>
            {/if}
            <textarea
              bind:this={field}
              bind:value={draft}
              rows="1"
              placeholder={t("Escreva uma mensagem")}
              aria-label={t("Mensagem")}
              oninput={() => {
                autosize();
                composing();
                mentionInput();
              }}
              onclick={mentionInput}
              onkeydown={keydown}
              onpaste={paste}
            ></textarea>
            {#if canRecord && !draft.trim() && !editing && !pending.length}
              <button
                class="icon-btn send"
                onclick={startRecording}
                disabled={uploading || link.phase !== "connected"}
                aria-label={t("Gravar mensagem de voz")}
                title={t("Gravar mensagem de voz")}
              ><Mic size={16} /></button>
            {:else}
              <button
                class="icon-btn send"
                onclick={sendDraft}
                disabled={sending || uploading || (!draft.trim() && !pending.length)}
                aria-label={editing ? t("Salvar a edição") : t("Enviar")}
                title={editing ? t("Salvar a edição") : t("Enviar")}
              >
                {#if sending}<LoaderCircle size={16} class="spin" />{:else if editing}<CheckCheck size={16} />{:else}<Send size={16} />{/if}
              </button>
            {/if}
          </div>
          {/if}
        </div>
        {#if dropping}
          <div class="drop-zone" aria-hidden="true"><Upload size={28} /><span>{t("Solte para enviar")}</span></div>
        {/if}
        {#if infoOpen && chat}
          <div class="info-pane">
            <ChatInfo
              {chat}
              avatar={avatars[chat.id]}
              {info}
              loading={infoLoading}
              error={infoError}
              busy={infoBusy}
              onclose={closeInfo}
              onblock={askBlock}
              onleave={askLeave}
              onjump={infoJump}
              onopenlink={(url) => void api.openUrl(url)}
              onmessage={(p) => p.phone && void chatWith(p.phone)}
              {contacts}
              onchange={infoChange}
              onphoto={infoPhoto}
              onmembers={infoMembers}
              oninvite={infoInvite}
              onrequests={infoRequests}
              onkeepmore={askKeepMore}
            />
          </div>
        {/if}
        {#if viewing}
          <PhotoViewer
            photos={viewerPhotos}
            start={viewing.start}
            who={(m) => (m.fromMe ? t("Você") : m.senderName || (chat ? chatTitle(chat) : ""))}
            load={loadPhoto}
            onsave={(m) => void openMedia(m, "save")}
            onopen={(m) => void openMedia(m, "view")}
            onclose={closePhoto}
          />
        {/if}
      {/if}
    </section>
    {/if}
  {/if}
</div>

{#if menu}
  {#key menu}
    <ContextMenu x={menu.x} y={menu.y} items={menu.items} maxX={window.innerWidth} onclose={() => (menu = null)} />
  {/key}
{/if}

{#if confirming}
  {@const c = confirming}
  <ConfirmDialog
    title={c.title}
    message={c.message}
    confirmLabel={c.label}
    onclose={() => (confirming = null)}
    onconfirm={() => {
      // `c` acompanha `confirming`: a ação sai antes de fechar.
      const run = c.run;
      confirming = null;
      run();
    }}
  />
{/if}

{#if forwarding}
  <Modal onclose={() => !forwardBusy && (forwarding = null)} label={t("Encaminhar")} width={420}>
    <h2>{t("Encaminhar")}</h2>
    <p class="muted">{t("Escolha até {n} conversas.", { n: FORWARD_MAX })}</p>
    <div class="search dialog-search">
      <Search size={14} />
      <input bind:value={forwardFilter} placeholder={t("Buscar conversa")} aria-label={t("Buscar conversa")} />
    </div>
    <ul class="pick-list">
      {#each forwardList as c (c.id)}
        <li>
          <label class="pick" class:off={!forwardTo.includes(c.id) && forwardTo.length >= FORWARD_MAX}>
            <input
              type="checkbox"
              checked={forwardTo.includes(c.id)}
              disabled={!forwardTo.includes(c.id) && forwardTo.length >= FORWARD_MAX}
              onchange={() => toggleForward(c.id)}
            />
            <span class="name">{chatTitle(c)}</span>
          </label>
        </li>
      {:else}
        <li class="empty">{t("Nada encontrado.")}</li>
      {/each}
    </ul>
    <div class="dialog-actions">
      <button class="btn" onclick={() => (forwarding = null)} disabled={forwardBusy}>{t("Cancelar")}</button>
      <button class="btn btn-primary" onclick={sendForward} disabled={forwardBusy || !forwardTo.length}>
        {#if forwardBusy}<LoaderCircle size={14} class="spin" />{/if}
        {forwardTo.length > 1 ? t("Encaminhar para {n}", { n: forwardTo.length }) : t("Encaminhar")}
      </button>
    </div>
  </Modal>
{/if}

{#if labelsOpen}
  <LabelsPanel
    {labels}
    chat={chatId}
    focus={labelsFocus}
    onopen={openLabel}
    onedit={editLabel}
    onaudio={(l) => api.waLabelAudio(service.id, l.chat, l.msg.id)}
    {hearing}
    hearingText={hearing ? hearingLine(hearing) : ""}
    ontranscribe={(l) => hear(l.chat, l.msg.id)}
    oncanceltranscribe={cancelTranscribe}
    onclose={() => ((labelsOpen = false), (labelsFocus = null))}
  />
{/if}

{#if labelEdit}
  <LabelDialog
    label={labelEdit.label}
    preview={labelEdit.msg.revoked ? t("Mensagem apagada") : summary(labelEdit.msg.kind, labelEdit.msg.text, labelEdit.msg.fileName) || kindLabel(labelEdit.msg.kind)}
    names={usedNames}
    busy={labelBusy}
    error={labelError}
    onsubmit={saveLabel}
    onremove={removeLabel}
    onclose={() => (labelEdit = null)}
  />
{/if}

{#if newChatOpen}
  <Modal onclose={() => !newBusy && (newChatOpen = false)} label={t("Conversa nova")} width={400}>
    <form onsubmit={startNewChat}>
      <h2>{t("Conversa nova")}</h2>
      <p class="muted">{t("Digite o número com o código do país e o DDD.")}</p>
      <!-- svelte-ignore a11y_autofocus -->
      <input
        class="field"
        type="tel"
        bind:value={newPhone}
        placeholder="+55 11 98765-4321"
        aria-label={t("Número do celular")}
        autocomplete="off"
        autofocus
      />
      {#if newError}<p class="error" role="alert">{newError}</p>{/if}
      <div class="dialog-actions">
        <button type="button" class="btn" onclick={() => (newChatOpen = false)} disabled={newBusy}>{t("Cancelar")}</button>
        <button type="submit" class="btn btn-primary" disabled={newBusy || !newPhone.trim()}>
          {#if newBusy}<LoaderCircle size={14} class="spin" />{/if}
          {t("Conversar")}
        </button>
      </div>
    </form>
  </Modal>
{/if}

{#if pollOpen}
  <PollCreate busy={pollBusy} error={pollError} onsubmit={createPoll} onclose={() => !pollBusy && (pollOpen = false)} />
{/if}

{#if profileOpen}
  <Profile
    {profile}
    loading={profileLoading}
    error={profileError}
    busy={profileBusy}
    onsave={saveProfile}
    onphoto={profilePhoto}
    onclose={() => !profileBusy && (profileOpen = false)}
  />
{/if}

{#if groupOpen}
  <NewGroup {contacts} busy={groupBusy} error={groupError} onsubmit={createGroup} onclose={() => !groupBusy && (groupOpen = false)} />
{/if}

{#if joinOpen}
  <JoinGroup
    busy={joinBusy}
    error={joinError}
    preview={joinPreview}
    onpreview={previewJoin}
    onjoin={joinGroup}
    onclose={() => !joinBusy && (joinOpen = false)}
  />
{/if}

{#if unlockAsk}
  <Modal onclose={() => !unlockBusy && cancelUnlock()} label={t("Abrir as trancadas")} width={380}>
    <form onsubmit={openLocked}>
      <h2>{t("Abrir as trancadas")}</h2>
      <p class="muted">{t("Digite o PIN do Papeo.")}</p>
      <!-- svelte-ignore a11y_autofocus -->
      <input class="field" type="password" bind:value={unlockPin} aria-label={t("PIN")} autocomplete="off" autofocus />
      {#if unlockError}<p class="error" role="alert">{unlockError}</p>{/if}
      <div class="dialog-actions">
        <button type="button" class="btn" onclick={cancelUnlock} disabled={unlockBusy}>{t("Cancelar")}</button>
        <button type="submit" class="btn btn-primary" disabled={unlockBusy || !unlockPin}>
          {#if unlockBusy}<LoaderCircle size={14} class="spin" />{/if}
          {t("Abrir")}
        </button>
      </div>
    </form>
  </Modal>
{/if}

{#snippet ticks(m: WaMsg)}
  {#if m.pending}
    <span class="tick" title={t("Enviando")} aria-label={t("Enviando")}><Clock size={11} /></span>
  {:else if m.status === "read" || m.status === "played"}
    <span class="tick read" title={m.status === "played" ? t("Ouvida") : t("Lida")} aria-label={m.status === "played" ? t("Ouvida") : t("Lida")}><CheckCheck size={13} /></span>
  {:else if m.status === "delivered"}
    <span class="tick" title={t("Entregue")} aria-label={t("Entregue")}><CheckCheck size={13} /></span>
  {:else}
    <span class="tick" title={t("Enviada")} aria-label={t("Enviada")}><Check size={13} /></span>
  {/if}
{/snippet}

{#snippet fileRow(m: WaMsg, label: string)}
  <span class="file" class:busy={fileBusy === m.id}>
    <button
      class="file-open"
      onclick={() => openMedia(m, "view")}
      disabled={!m.hasMedia}
      title={m.hasMedia ? t("Abrir {nome}", { nome: label }) : t("Arquivo indisponível")}
    >
      {#if fileBusy === m.id}<LoaderCircle size={14} class="spin" />{:else}<FileText size={15} />{/if}
      <span class="file-name">{label}</span>
      {#if m.kind === "document" && m.size}<span class="file-size">{size(m.size)}</span>{/if}
    </button>
    {#if m.hasMedia}
      <button class="file-save" onclick={() => openMedia(m, "save")} aria-label={t("Salvar em Downloads")} title={t("Salvar em Downloads")}><Download size={14} /></button>
    {/if}
  </span>
{/snippet}

<style>
  .wa {
    position: absolute;
    inset: 0;
    display: grid;
    grid-template-columns: minmax(240px, 340px) 1fr;
    background: var(--bg);
    color: var(--text);
    min-height: 0;
  }
  .notice {
    grid-column: 1 / -1;
    align-self: center;
    justify-self: center;
    max-width: 480px;
    max-height: 100%;
    overflow-y: auto;
    padding: 16px;
    text-align: center;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    color: var(--text-muted);
  }
  .notice h2 {
    margin: 0;
    font-size: 17px;
    color: var(--text);
  }
  .notice p {
    margin: 0;
  }
  .notice .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 8px;
  }
  .warning {
    display: flex;
    gap: 10px;
    padding: 10px 12px;
    border: 1px solid var(--warn-border);
    border-radius: 10px;
    background: var(--warn-bg);
    color: var(--warn-text);
    text-align: start;
    font-size: 13px;
  }
  .warning :global(svg) {
    flex-shrink: 0;
  }
  .warning p + p {
    margin-top: 4px;
  }
  .qr {
    display: block;
    box-sizing: border-box;
    width: min(264px, 70vw);
    height: auto;
    aspect-ratio: 1;
    image-rendering: pixelated;
    padding: 8px;
    border-radius: 10px;
    background: #fff;
  }
  .pair-code {
    font-family: ui-monospace, "Cascadia Mono", Menlo, monospace;
    font-size: 26px;
    font-weight: 600;
    letter-spacing: 0.12em;
    color: var(--text);
    user-select: all;
  }
  .how {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding: 0;
    border: 0;
    text-align: start;
  }
  .choice {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 10px;
    color: var(--text);
    cursor: pointer;
  }
  .choice:has(input:checked) {
    border-color: var(--primary);
  }
  .phone {
    width: min(260px, 100%);
    text-align: center;
  }
  .muted {
    color: var(--text-muted);
  }
  .small {
    font-size: 12px;
  }
  .error {
    color: var(--danger);
  }
  .rooms {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-right: 1px solid var(--border);
    background: var(--bg-subtle, var(--bg));
  }
  .tabs {
    display: flex;
    gap: 2px;
    padding: 8px 10px 0;
    container-type: inline-size;
  }
  .tab {
    flex: 1;
    min-width: 0;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
    height: 32px;
    padding: 0 4px;
    border: 0;
    border-bottom: 2px solid transparent;
    background: transparent;
    font: inherit;
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .tab span {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tab:hover {
    color: var(--text);
  }
  .tab.on {
    border-bottom-color: var(--primary);
    color: var(--text);
    font-weight: 600;
  }
  /* Estreito: só a aba aberta mostra o nome (as outras ficam no ícone,
     com o nome na dica), para nenhuma ficar cortada. */
  @container (max-width: 420px) {
    .tab:not(.on) {
      flex: 0 0 40px;
    }
    .tab:not(.on) span {
      display: none;
    }
  }
  .tabpanel {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    padding-top: 4px;
  }
  .rooms-bar {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 10px;
  }
  .search {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 8px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text-muted);
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    padding: 6px 0;
    background: transparent;
    font: inherit;
    color: var(--text);
    outline: none;
  }
  .room-list {
    flex: 1;
    overflow-y: auto;
    margin: 0;
    padding: 0 6px;
    list-style: none;
  }
  .empty {
    padding: 24px 12px;
    text-align: center;
    color: var(--text-muted);
  }
  .room {
    content-visibility: auto;
    contain-intrinsic-block-size: auto 38px;
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px;
    border: 0;
    border-radius: 10px;
    background: transparent;
    font: inherit;
    color: inherit;
    text-align: left;
    cursor: pointer;
  }
  .room:hover {
    background: var(--bg-hover);
  }
  .room.on {
    background: var(--bg-active, var(--bg-hover));
  }
  .avatar {
    flex-shrink: 0;
    width: 38px;
    height: 38px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    overflow: hidden;
    background: var(--bg-hover);
    font-size: 13px;
    font-weight: 600;
    color: var(--text-muted);
  }
  .avatar.small {
    width: 28px;
    height: 28px;
    font-size: 11px;
  }
  .avatar img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .room-text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .name,
  .last {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name {
    font-weight: 500;
  }
  .room.unread .name {
    font-weight: 700;
  }
  .last {
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .room.unread .last {
    color: var(--text);
  }
  .date {
    flex-shrink: 0;
    font-size: 11.5px;
    color: var(--text-muted);
  }
  .muted-icon {
    flex-shrink: 0;
    display: inline-flex;
    color: var(--text-muted);
  }
  .badge {
    flex-shrink: 0;
    min-width: 18px;
    height: 18px;
    padding: 0 5px;
    border-radius: 9px;
    display: inline-grid;
    place-items: center;
    background: var(--primary);
    color: var(--primary-text);
    font-size: 11px;
    font-weight: 600;
  }
  .badge.quiet {
    background: var(--bg-hover);
    color: var(--text-muted);
  }
  .badge.dot {
    min-width: 10px;
    width: 10px;
    height: 10px;
    padding: 0;
  }
  .room-item {
    position: relative;
  }
  .room-more {
    position: absolute;
    top: 6px;
    right: 6px;
    opacity: 0;
    background: var(--bg);
  }
  .room-item:hover .room-more,
  .room-more:focus-visible {
    opacity: 1;
  }
  .room.special .avatar {
    color: var(--text-muted);
  }
  .view-head {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    padding: 0 10px 8px;
  }
  .view-note {
    flex-basis: 100%;
    font-size: 11.5px;
    color: var(--text-muted);
  }
  .forwarded {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 11.5px;
    font-style: italic;
    color: var(--text-muted);
  }
  .star {
    display: inline-flex;
    vertical-align: -1px;
    margin-right: 3px;
  }
  .label-chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    align-self: flex-start;
    max-width: 100%;
    padding: 1px 8px;
    border: 1px solid color-mix(in srgb, currentColor 28%, transparent);
    border-radius: 999px;
    background: color-mix(in srgb, currentColor 8%, transparent);
    color: inherit;
    font: inherit;
    font-size: 11.5px;
    cursor: pointer;
  }
  .label-chip:hover,
  .label-chip:focus-visible {
    background: color-mix(in srgb, currentColor 16%, transparent);
  }
  .label-chip :global(svg) {
    flex-shrink: 0;
  }
  .label-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 600;
  }
  .label-date {
    flex-shrink: 0;
    opacity: 0.75;
  }
  .icon-btn.pressed {
    color: var(--primary);
  }
  .dialog-search {
    margin: 8px 0;
  }
  .pick-list {
    max-height: min(320px, 50vh);
    overflow-y: auto;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .pick {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 4px;
    border-radius: 8px;
    cursor: pointer;
  }
  .pick:hover {
    background: var(--bg-hover);
  }
  .pick.off {
    opacity: 0.5;
    cursor: default;
  }
  .field {
    width: 100%;
    box-sizing: border-box;
    margin: 8px 0 4px;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
    font: inherit;
    color: var(--text);
  }
  .dialog-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 14px;
  }
  .foot {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 12px;
    padding: 8px 12px;
    border-top: 1px solid var(--border);
  }
  .status {
    width: 100%;
    margin: 0;
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 12px;
    color: var(--danger);
  }
  .status.wait {
    color: var(--text-muted);
  }
  .link-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 2px 0;
    border: 0;
    background: none;
    font: inherit;
    font-size: 12.5px;
    color: var(--accent);
    cursor: pointer;
  }
  .link-btn:hover {
    text-decoration: underline;
  }
  .confirm {
    width: 100%;
    font-size: 12.5px;
  }
  .confirm p {
    margin: 0 0 6px;
  }
  .confirm .actions {
    display: flex;
    gap: 6px;
  }
  .chat {
    position: relative;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .sub.live {
    color: var(--primary);
  }
  .search-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 14px;
    border-bottom: 1px solid var(--border);
    color: var(--text-muted);
  }
  .search-bar input {
    flex: 1;
    min-width: 0;
    padding: 6px 8px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
    font: inherit;
    color: var(--text);
  }
  .search-results {
    max-height: 40%;
    margin: 0;
    padding: 4px 0;
    overflow-y: auto;
    list-style: none;
    border-bottom: 1px solid var(--border);
  }
  .search-results button {
    display: flex;
    flex-direction: column;
    gap: 2px;
    width: 100%;
    padding: 6px 14px;
    border: 0;
    background: none;
    font: inherit;
    color: var(--text);
    text-align: start;
    cursor: pointer;
  }
  .search-results button:hover,
  .search-results button:focus-visible {
    background: var(--bg-hover);
  }
  .found-head {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    font-size: 12px;
    color: var(--text-muted);
  }
  .found-text {
    font-size: 13px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .found-none {
    padding: 8px 14px;
    font-size: 13px;
    color: var(--text-muted);
  }
  .tick {
    display: inline-flex;
    vertical-align: -2px;
    margin-inline-start: 3px;
  }
  .tick.read {
    color: #34b7f1;
  }
  .mention {
    font-weight: 600;
    color: var(--primary);
  }
  .msg.own .mention {
    color: inherit;
    text-decoration: underline;
  }
  .once {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-style: italic;
  }
  .video {
    display: block;
    width: min(320px, 100%);
    max-height: 360px;
    border-radius: 10px;
    background: #000;
  }
  .thumb.empty {
    width: min(240px, 100%);
    height: 135px;
    background: var(--bg-hover);
  }
  .poll {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: min(260px, 100%);
  }
  .poll-hint {
    font-size: 11.5px;
    opacity: 0.75;
  }
  .poll-opt {
    position: relative;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    border: 1px solid var(--border);
    border-radius: 8px;
    overflow: hidden;
    background: var(--bg);
    font: inherit;
    font-size: 13px;
    color: var(--text);
    text-align: start;
    cursor: pointer;
  }
  .poll-opt:disabled {
    cursor: default;
  }
  .poll-opt.mine {
    border-color: var(--primary);
  }
  .poll-mark {
    display: inline-grid;
    place-items: center;
    flex: none;
    width: 16px;
    height: 16px;
    border: 1.5px solid var(--text-muted);
    border-radius: 50%;
  }
  .poll-opt.mine .poll-mark {
    border-color: var(--primary);
    background: var(--primary);
    color: var(--primary-text);
  }
  .poll-name {
    flex: 1;
    min-width: 0;
    z-index: 1;
  }
  .poll-n {
    z-index: 1;
    font-size: 12px;
    color: var(--text-muted);
  }
  .poll-bar {
    position: absolute;
    inset: auto auto 0 0;
    height: 3px;
    background: var(--primary);
  }
  .place,
  .cards {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .place-map {
    width: min(240px, 100%);
    border-radius: 8px;
  }
  .place-name,
  .card-name {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-weight: 600;
  }
  .place-address,
  .card-phone {
    font-size: 12.5px;
    opacity: 0.85;
  }
  .card + .card {
    padding-top: 6px;
    border-top: 1px solid var(--border);
  }
  .card-phone {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .link-btn {
    align-self: flex-start;
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    font-size: 12.5px;
    font-weight: 600;
    color: inherit;
    text-decoration: underline;
    cursor: pointer;
  }
  .link-card {
    display: flex;
    gap: 8px;
    max-width: 320px;
    padding: 6px;
    border: 0;
    border-left: 3px solid currentColor;
    border-radius: 6px;
    background: rgb(0 0 0 / 6%);
    font: inherit;
    color: inherit;
    text-align: start;
    cursor: pointer;
  }
  .link-card img {
    flex: none;
    width: 56px;
    height: 56px;
    object-fit: cover;
    border-radius: 4px;
  }
  .link-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    font-size: 12.5px;
  }
  .link-desc {
    opacity: 0.85;
    overflow: hidden;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
  }
  .link-host {
    font-size: 11.5px;
    opacity: 0.7;
  }
  .mentions {
    position: absolute;
    bottom: 100%;
    left: 12px;
    right: 12px;
    z-index: 30;
    max-height: 240px;
    margin: 0 0 4px;
    padding: 4px;
    overflow-y: auto;
    list-style: none;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg);
    box-shadow: var(--shadow-pop);
  }
  .mentions button {
    display: flex;
    align-items: baseline;
    gap: 8px;
    width: 100%;
    padding: 6px 8px;
    border: 0;
    border-radius: 6px;
    background: none;
    font: inherit;
    color: var(--text);
    text-align: start;
    cursor: pointer;
  }
  .mentions button span {
    font-size: 12px;
    color: var(--text-muted);
  }
  .mentions button.on,
  .mentions button:hover {
    background: var(--bg-hover);
  }
  .emoji-wrap {
    position: relative;
    display: inline-flex;
  }
  .write.recording {
    align-items: center;
  }
  .rec-dot {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--danger);
    animation: pulse 1.2s ease-in-out infinite;
  }
  .rec-time {
    font-variant-numeric: tabular-nums;
  }
  .rec-label {
    flex: 1;
    color: var(--text-muted);
  }
  @keyframes pulse {
    50% {
      opacity: 0.35;
    }
  }
  .drop-zone {
    position: absolute;
    inset: 8px;
    z-index: 20;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    border: 2px dashed var(--primary);
    border-radius: 12px;
    background: color-mix(in srgb, var(--bg) 88%, transparent);
    color: var(--primary);
    pointer-events: none;
  }
  .info-pane {
    position: absolute;
    top: 0;
    right: 0;
    bottom: 0;
    z-index: 10;
    display: flex;
    width: min(360px, 100%);
    border-left: 1px solid var(--border);
    background: var(--bg);
    box-shadow: var(--shadow-pop);
  }
  .placeholder {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    color: var(--text-muted);
  }
  .chat-head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    padding: 8px 14px;
    border-bottom: 1px solid var(--border);
  }
  .chat-title {
    flex: 1 1 120px;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .chat-title h2 {
    margin: 0;
    font-size: 15px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sub {
    font-size: 12px;
    color: var(--text-muted);
  }
  .back {
    display: none;
  }
  .messages {
    flex: 1;
    overflow-y: auto;
    padding: 12px 16px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .older {
    min-height: 24px;
    display: grid;
    place-items: center;
    color: var(--text-muted);
  }
  /* Altura fixa: trocar de estado não empurra o trecho lido (o WebKit não
     tem ancoragem de rolagem). */
  .phone-older {
    min-height: 52px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    margin-bottom: 8px;
  }
  .phone-older .history-note {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    margin-bottom: 2px;
  }
  .phone-older .history-note.idle {
    margin: 0;
  }
  .phone-older .link-btn {
    align-self: center;
  }
  .history-note {
    align-self: center;
    max-width: 46ch;
    margin: 4px 0 8px;
    font-size: 12px;
    color: var(--text-muted);
    text-align: center;
  }
  .day {
    align-self: center;
    margin: 10px 0 6px;
    font-size: 11.5px;
    color: var(--text-muted);
  }
  .day span {
    padding: 2px 10px;
    border-radius: 10px;
    background: var(--bg-hover);
  }
  /* Chamada na conversa (spec 53, R6). */
  .call-line {
    align-self: center;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    margin: 4px 0;
    padding: 4px 12px;
    border-radius: 12px;
    background: var(--bg-hover);
    color: var(--text-muted);
    font-size: 12.5px;
  }
  .call-line.missed {
    color: var(--danger);
  }
  .call-line .time {
    font-size: 11px;
    opacity: 0.8;
  }
  .msg {
    position: relative;
    align-self: flex-start;
    max-width: min(70ch, 78%);
    display: flex;
    flex-direction: column;
    align-items: flex-start;
  }
  .msg.first {
    margin-top: 8px;
  }
  .msg.own {
    align-self: flex-end;
    align-items: flex-end;
  }
  .author {
    margin: 0 4px 2px;
    font-size: 12px;
    font-weight: 600;
    color: var(--text-muted);
  }
  .bubble {
    position: relative;
    padding: 6px 10px 6px;
    border-radius: 14px;
    background: var(--bg-hover);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .msg.own .bubble {
    background: var(--primary);
    color: var(--primary-text);
  }
  .bubble.sticker {
    background: transparent;
    color: var(--text);
    padding: 0;
  }
  .msg.flash .bubble {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .msg.own .bubble a {
    color: inherit;
  }
  .text a {
    color: var(--accent);
  }
  .gone {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-style: italic;
    opacity: 0.75;
  }
  .media {
    font-size: 13px;
    opacity: 0.9;
  }
  .thumb {
    position: relative;
    display: block;
    padding: 0;
    border: 0;
    border-radius: 10px;
    overflow: hidden;
    background: none;
    cursor: zoom-in;
  }
  .thumb:disabled {
    cursor: default;
  }
  .thumb img {
    display: block;
    width: min(240px, 100%);
    max-height: 240px;
    object-fit: cover;
  }
  .play-badge {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: #fff;
    background: rgb(0 0 0 / 25%);
  }
  .sticker-img {
    display: block;
    width: 120px;
    height: 120px;
    object-fit: contain;
  }
  .sticker-img.wait {
    border-radius: 12px;
    background: var(--bg-hover);
  }
  /* Largura fixa (não pela imagem): o espaço fica reservado antes de a
     foto baixar e a conversa não pula depois de rolar até o fim. */
  .photo {
    position: relative;
    display: block;
    width: 280px;
    max-width: 100%;
    max-height: 380px;
    padding: 0;
    border: 0;
    border-radius: 10px;
    overflow: hidden;
    background: var(--bg-hover);
    cursor: zoom-in;
  }
  .photo:disabled {
    cursor: default;
  }
  .photo img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .photo img.blur {
    filter: blur(8px);
    transform: scale(1.08);
  }
  .photo-wait {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: #fff;
    pointer-events: none;
  }

  .player {
    width: min(280px, 60vw);
    height: 36px;
  }
  .heard {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-width: min(420px, 70vw);
    padding-left: 8px;
    border-left: 2px solid var(--border);
  }
  .heard-text {
    font-size: 13.5px;
  }
  .heard-note,
  .heard-busy {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 11.5px;
    color: var(--text-muted);
  }
  .heard-busy {
    flex-wrap: wrap;
    font-size: 12.5px;
  }
  .heard-ask {
    align-self: flex-start;
  }
  .heard-ask:disabled {
    opacity: 0.5;
    cursor: default;
    text-decoration: none;
  }
  .file {
    display: inline-flex;
    align-items: center;
    max-width: 100%;
    border-radius: 10px;
    background: var(--bg);
    color: var(--text);
    overflow: hidden;
  }
  .file.busy {
    opacity: 0.6;
  }
  .file button {
    flex: none;
    border: 0;
    background: transparent;
    font: inherit;
    color: inherit;
    cursor: pointer;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 8px;
    min-width: 0;
  }
  .file .file-open {
    flex: 1 1 auto;
  }
  .file button:hover:not(:disabled) {
    background: var(--bg-hover);
  }
  .file button:disabled {
    cursor: default;
  }
  .file-name {
    max-width: 240px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .file-size {
    font-size: 11.5px;
    color: var(--text-muted);
  }
  /* Acima do balão, do lado de dentro da conversa: não cobre o "Salvar"
     dos arquivos nem passa da borda numa janela estreita. */
  .msg-actions {
    position: absolute;
    bottom: calc(100% - 6px);
    left: 0;
    display: none;
    gap: 2px;
    padding: 2px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg);
    box-shadow: var(--shadow-pop);
    z-index: 1;
  }
  .msg.own .msg-actions {
    left: auto;
    right: 0;
  }
  .msg:hover .msg-actions,
  .msg:focus-within .msg-actions,
  .msg-actions.open {
    display: flex;
  }
  .emoji {
    border: 0;
    background: transparent;
    font-size: 17px;
    padding: 2px 4px;
    cursor: pointer;
    border-radius: 6px;
  }
  .emoji:hover {
    background: var(--bg-hover);
  }
  .replying {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-bottom: 6px;
    padding: 4px 8px;
    border-left: 3px solid var(--primary);
    border-radius: 4px;
    background: var(--bg-hover);
    font-size: 12.5px;
  }
  .replying span {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .time {
    align-self: flex-end;
    font-size: 10.5px;
    opacity: 0.65;
  }
  .quote {
    font: inherit;
    color: inherit;
    text-align: start;
    background: transparent;
    border-top: 0;
    border-right: 0;
    border-bottom: 0;
    cursor: pointer;
    padding: 4px 8px;
    border-left: 3px solid currentColor;
    border-radius: 4px;
    font-size: 12.5px;
    opacity: 0.8;
    white-space: normal;
    overflow: hidden;
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
  }
  .quote:hover {
    opacity: 1;
  }
  .reactions {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-top: 3px;
  }
  .reaction {
    padding: 1px 7px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--bg);
    font: inherit;
    font-size: 12px;
    color: var(--text);
    cursor: pointer;
  }
  .reaction.mine {
    border-color: var(--primary);
  }
  .composer {
    position: relative;
    border-top: 1px solid var(--border);
    padding: 8px 12px;
  }
  .write {
    display: flex;
    align-items: flex-end;
    gap: 6px;
  }
  .write textarea {
    flex: 1;
    min-height: 36px;
    max-height: 160px;
    resize: none;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg);
    font: inherit;
    color: var(--text);
  }
  .send:not(:disabled) {
    background: var(--primary);
    color: var(--primary-text);
  }
  .wa :global(.spin) {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .wa :global(.spin) {
      animation: none;
    }
  }
  @container reader (max-width: 700px) {
    .wa {
      grid-template-columns: 1fr;
    }
    .hide-narrow {
      display: none;
    }
    .back {
      display: inline-flex;
    }
  }
</style>
