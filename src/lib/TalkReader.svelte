<script lang="ts">
  import { matchesScope, type AccountScope } from "./communication/records";
  import { lazy } from "./lazy.svelte";
  const talkChange = lazy(() => import("./communication/TalkChange.svelte"),false);
  import AssistButton from "./communication/AssistButton.svelte";
  import FollowButton from "./communication/FollowButton.svelte";
  import HistoryMode from "./HistoryMode.svelte";
  import HistoryRow from "./HistoryRow.svelte";
  let fullHistory = $state(false);
  import { deferBubble } from "./deferBubble";
  import { observeMedia } from "./mediaCache";
  import {
    ArrowLeft,
    AtSign,
    CircleAlert,
    Cloud,
    Download,
    FileText,
    FolderOpen,
    AudioLines,
    Globe,
    LoaderCircle,
    LogOut,
    MessagesSquare,
    Paperclip,
    Pencil,
    ChevronUp,
    ChevronDown,
    Phone,
    RefreshCw,
    Reply,
    Search,
    Send,
    SmilePlus,
    Star,
    Tag,
    Upload,
    X,
  } from "@lucide/svelte";
  import { tick } from "svelte";
  import PendingFiles from "./PendingFiles.svelte";
  import { PENDING_MAX, addPending, filesOf, pasteIsHere, pastedFiles, sendName } from "./pendingFiles";
  import { open as pickFile } from "@tauri-apps/plugin-dialog";
  import { locale, t } from "./i18n.svelte";
  import CloudBrowser from "./files/CloudBrowser.svelte";
  import CloudPicker from "./files/CloudPicker.svelte";
  import TranscriptDialog from "./TranscriptDialog.svelte";
  import { isAudioFile } from "./audioFile";
  import LabelDialog from "./whatsapp/LabelDialog.svelte";
  import LabelsPanel from "./whatsapp/LabelsPanel.svelte";
  import { labelNames } from "./whatsapp/labels";
  import { canLabel, keptOf, labelKey, marksOf, toShared } from "./talkLabels";
  import {
    api,
    errorMessage,
    holdUpdate,
    onTalkLogin,
    onTalkRooms,
    type CloudEntry,
    type ServiceView,
    type TalkFile,
    type TalkKept,
    type TalkLabel,
    type TalkMention,
    type TalkMessage,
    type TalkRoom,
    type WaLabel,
  } from "./api";

  // Leitor do Nextcloud Talk pela API (spec 29): conversas, chat e envio,
  // sem a página do Nextcloud. Chamadas abrem no navegador.
  let {
    service,
    reveal,
    onsite,
    ontoast,
  }: {
    service: ServiceView;
    /** Conversa a abrir (clique num aviso); muda a cada pedido. */
    reveal: { token: string; message?: number | null; owner?: AccountScope; n: number } | null;
    onsite: () => void;
    ontoast: (text: string, action?: { label: string; run: () => void }) => void;
  } = $props();

  const QUICK = ["👍", "❤️", "😂", "😮", "😢", "🙏"];

  /** Aba "Arquivos" do Nextcloud (spec 51) no lugar das conversas. */
  let files = $state(false);

  const status = $derived(service.mailStatus?.state);
  const connected = $derived(!!service.talk && status !== "noPassword" && status !== "auth");

  // ---- Conectar (Login Flow v2)

  let connecting = $state(false);
  let connectError = $state("");

  async function connect() {
    connectError = "";
    connecting = true;
    try {
      await api.talkLogin(service.id);
    } catch (err) {
      connecting = false;
      connectError = errorMessage(err);
    }
  }

  function cancelConnect() {
    connecting = false;
    void api.talkLoginCancel(service.id);
  }

  $effect(() => {
    const id = service.id;
    const off = onTalkLogin((r) => {
      if (r.id !== id) return;
      connecting = false;
      if (r.ok) {
        ontoast(t("Talk conectado."));
        void loadRooms();
      } else if (r.error) connectError = r.error;
    });
    return () => {
      void off.then((f) => f());
    };
  });

  async function disconnect(sure = false) {
    // As etiquetas saem com a conta (spec 60, R7): a pessoa confirma antes.
    if (!sure && labels.length) {
      ontoast(t("Desconectar apaga as etiquetas desta conta ({n}).", { n: labels.length }), {
        label: t("Desconectar"),
        run: () => void disconnect(true),
      });
      return;
    }
    try {
      await api.talkLogout(service.id);
      rooms = [];
      closeRoom();
    } catch (err) {
      ontoast(errorMessage(err));
    }
  }

  // ---- Conversas

  let rooms = $state<TalkRoom[]>([]);
  let roomsError = $state("");
  let loadingRooms = $state(false);
  let filter = $state("");
  const shown = $derived.by(() => {
    const q = filter.trim().toLowerCase();
    return q ? rooms.filter((r) => r.name.toLowerCase().includes(q)) : rooms;
  });

  function applyRooms(list: TalkRoom[]) {
    // A aberta foi lida aqui: o servidor pode ainda não ter visto.
    rooms = list.map((r) => (r.token === token && document.hasFocus() ? { ...r, unread: 0, mention: false } : r));
    roomsError = "";
  }

  let roomsRequest = 0;
  async function loadRooms(quiet = false, recent = false) {
    if (!connected) return;
    if (!quiet) loadingRooms = true;
    const ticket = ++roomsRequest;
    const key = loadedFor;
    try {
      const list = await api.talkRooms(service, recent);
      if (ticket === roomsRequest && key === loadedFor) applyRooms(list);
    } catch (err) {
      if (!quiet && ticket === roomsRequest && key === loadedFor) roomsError = errorMessage(err);
    } finally {
      if (ticket === roomsRequest) loadingRooms = false;
    }
  }

  // Conta trocada ou conectada: carrega; depois, a lista que o vigia traz
  // (uma consulta só a cada 30 s, não duas).
  let loadedFor = "";
  $effect(() => {
    // A conta do Talk entra na chave: outra no lugar, sem desconectar,
    // também recomeça (conversas e etiquetas são dela).
    const key = `${service.id}\u0000${connected}\u0000${service.talk?.server ?? ""}\u0000${service.talk?.uid ?? ""}`;
    if (key === loadedFor) return;
    loadedFor = key;
    rooms = [];
    closeRoom();
    labelsSeq++;
    labels = [];
    labelsOpen = false;
    labelsFocus = null;
    labelEdit = null;
    if (connected) {
      void loadRooms(false, true);
      void loadLabels();
    }
  });
  $effect(() => {
    if (!connected) return;
    const id = service.id;
    let stop: (() => void) | undefined;
    let gone = false;
    void onTalkRooms((r) => {
      if (!gone && r.id === id && service.talkGeneration === r.generation && matchesScope(service, r.owner)) applyRooms(r.rooms);
    }).then((un) => (gone ? un() : (stop = un)));
    return () => {
      gone = true;
      stop?.();
    };
  });

  // Fotos das conversas (pedidas quando aparecem na tela).
  let avatars = $state<Record<string, string>>({});
  const asked = new Set<string>();
  function avatarOf(node: HTMLElement, room: TalkRoom) {
    const key = `${room.token}\u0000${room.avatarVersion}`;
    const observer = new IntersectionObserver((entries) => {
      if (!entries.some((e) => e.isIntersecting) || asked.has(key)) return;
      asked.add(key);
      observer.disconnect();
      api
        .talkAvatar(service.id, room.token, room.avatarVersion)
        .then((data) => {
          if (data) avatars = { ...avatars, [room.token]: data };
        })
        .catch(() => {});
    });
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }

  function initials(name: string) {
    const parts = name.trim().split(/\s+/).filter(Boolean);
    return ((parts[0]?.[0] ?? "") + (parts.length > 1 ? (parts.at(-1)?.[0] ?? "") : "")).toUpperCase() || "?";
  }

  // ---- Conversa aberta

  let token = $state<string | null>(null);
  const room = $derived(rooms.find((r) => r.token === token) ?? null);
  let messages = $state<TalkMessage[]>([]);
  let loadingChat = $state(false);
  let chatError = $state("");
  let more = $state(false);
  let first = 0;
  let last = 0;
  let olderBusy = $state(false);
  let chatSeq = 0;
  let scroller: HTMLDivElement | undefined = $state();

  let target=$state<TalkMessage|null>(null);
  let searching=$state(false);
  let needle=$state("");
  let searchInput=$state<HTMLInputElement>();
  let cursor=$state<number|null>(null);
  const found=$derived.by(()=>{
    const q=needle.trim().toLocaleLowerCase();
    return q ? messages.filter(m=>!m.system&&m.text.toLocaleLowerCase().includes(q)) : [];
  });
  function stepSearch(dir:number) {
    if(!found.length)return;
    const current=found.findIndex(m=>m.id===cursor);
    const index=current<0 ? (dir>0?0:found.length-1) : (current+dir+found.length)%found.length;
    cursor=found[index].id;
    void jumpTo(cursor);
  }
  async function toggleSearch() {
    searching=!searching;
    needle="";
    cursor=null;
    if(searching){await tick(); searchInput?.focus();}
  }
  function changed(text:string|null) {
    if(!target)return;
    const id=target.id;
    const replaceQuote=(m:TalkMessage)=>m.parent?.id===id?{...m,parent:text===null?null:{...m.parent,text}}:m;
    messages=messages.filter(m=>m.id!==id||text!==null).map(m=>m.id===id?{...m,text:text!}:replaceQuote(m));
    if(replyTo?.id===id)replyTo=text===null?null:{...replyTo,text};
    target=null;
    void loadLabels();
    void loadRooms(true);
    ontoast(text===null?t("Mensagem apagada."):t("Mensagem editada."));
  }
  function resetTools() {
    target=null;
    searching=false;
    cursor=null;
    needle="";
    picking=null;
  }
  function closeRoom() {
    resetTools();
    clearTimeout(readTimer);
    chatSeq++;
    previews = {};
    token = null;
    messages = [];
    chatError = "";
    replyTo = null;
    draft = "";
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

  /** O primeiro bloco da conversa aberta: quem precisa dela espera por ele. */
  let roomLoad: Promise<void> = Promise.resolve();
  async function openRoom(next: string) {
    if (next === token) return;
    resetTools();
    clearTimeout(readTimer);
    const seq = ++chatSeq;
    previews = {};
    token = next;
    messages = [];
    // Os da conversa anterior não valem para esta.
    first = 0;
    last = 0;
    more = false;
    chatError = "";
    replyTo = null;
    hearingFile = null;
    transcripts = {};
    draft = "";
    pending = [];
    loadingChat = true;
    roomLoad = (async () => {
      try {
        const chunk = await api.talkMessages(service, next);
        if (seq !== chatSeq) return;
        messages = chunk.messages;
        first = chunk.first;
        last = chunk.last;
        more = chunk.more;
        toBottom();
        markRead();
        void listen(seq, next);
      } catch (err) {
        if (seq === chatSeq) chatError = errorMessage(err);
      } finally {
        if (seq === chatSeq) loadingChat = false;
      }
    })();
    await roomLoad;
  }

  /** Espera longa por mensagens novas enquanto a conversa está aberta. */
  async function listen(seq: number, room: string) {
    let pause = 2000;
    while (seq === chatSeq && token === room) {
      try {
        const chunk = await api.talkWait(service.id, room, last);
        if (seq !== chatSeq) return;
        pause = 2000;
        // Algo chegou, nem que seja a linha escondida de "apagou" ou
        // "editou": a cópia das etiquetas daqui pode ter mudado (spec 60, R6).
        if (chunk.last > last && marks.size) void loadLabels();
        last = Math.max(last, chunk.last);
        if (chunk.messages.length) {
          const stick = atBottom();
          const have = new Set(messages.map((m) => m.id));
          const merged = [...messages, ...chunk.messages.filter((m) => !have.has(m.id))];
          // Mensagem de outra pessoa anterior a uma enviada daqui (que já
          // estava na tela) entra no lugar dela, pela ordem do servidor.
          messages = merged.some((m, i) => i > 0 && m.id < merged[i - 1].id)
            ? merged.sort((a, b) => a.id - b.id)
            : merged;
          if (stick) toBottom();
          markRead();
          void loadRooms(true);
        }
      } catch {
        if (seq !== chatSeq) return;
        await new Promise((r) => setTimeout(r, pause));
        pause = Math.min(pause * 2, 60_000);
      }
    }
  }

  /** Anteriores ao rolar até o topo (mantém a posição). Pedidos simultâneos
   * esperam o mesmo carregamento. */
  let olderTask: Promise<void> | null = null;
  function loadOlder(): Promise<void> {
    if (!token || !more || !first) return Promise.resolve();
    olderTask ??= fetchOlder(token).finally(() => (olderTask = null));
    return olderTask;
  }

  async function fetchOlder(room: string) {
    const seq = chatSeq;
    olderBusy = true;
    try {
      const chunk = await api.talkMessages(service, room, first);
      if (seq !== chatSeq) return;
      const height = scroller?.scrollHeight ?? 0;
      const have = new Set(messages.map((m) => m.id));
      messages = [...chunk.messages.filter((m) => !have.has(m.id)), ...messages];
      first = chunk.first || first;
      more = chunk.more;
      requestAnimationFrame(() => {
        if (scroller) scroller.scrollTop += scroller.scrollHeight - height;
      });
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      olderBusy = false;
    }
  }

  // Clicar na citação leva à mensagem respondida, carregando as anteriores
  // até ela (no máximo 20 blocos) quando ainda não está na tela.
  let flashId = $state<number | null>(null);
  let flashTimer: ReturnType<typeof setTimeout> | undefined;
  let jumping = false;
  /** `true` se chegou à mensagem. `quiet`: quem chama diz o que houve. */
  async function jumpTo(id: number, quiet = false): Promise<boolean> {
    if (jumping) return false;
    const seq = chatSeq;
    jumping = true;
    try {
      for (let n = 0; n < 20 && more && first > id && !messages.some((m) => m.id === id); n++) {
        const before = first;
        await loadOlder();
        if (seq !== chatSeq || first === before) break;
      }
      if (seq !== chatSeq) return false;
      if (messages.some((m) => m.id === id)) flashId = id;
      await tick();
      // Depois do ajuste de posição que o carregamento agenda no quadro seguinte.
      await new Promise((r) => requestAnimationFrame(r));
      const el = scroller?.querySelector<HTMLElement>(`[data-msg="${id}"]`);
      if (!el) {
        if (!quiet) ontoast(t("A mensagem respondida não está disponível."));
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

  // ---- Etiquetas em mensagens (spec 60)

  let labels = $state<TalkLabel[]>([]);
  let labelsSeq = 0;
  async function loadLabels() {
    const seq = ++labelsSeq;
    try {
      const list = await api.talkLabels(service.id);
      if (seq === labelsSeq) labels = list;
    } catch {
      // Bloqueado ou conta fora do leitor: sem etiquetas na tela.
      if (seq === labelsSeq) labels = [];
    }
  }
  /** As da conversa aberta, pelo número da mensagem (a marca, R2). */
  const marks = $derived(marksOf(labels, token));
  /** No formato da lista e do diálogo de etiquetas (spec 57), com o nome
   *  que a conversa tem agora. */
  const shared = $derived.by(() => {
    const names = new Map(rooms.map((r) => [r.token, r.name]));
    return labels.map((l) => toShared(l, names.get(l.room)));
  });
  const usedNames = $derived(labelNames(shared));

  function labelDay(secs: number) {
    return new Date(secs * 1000).toLocaleDateString(locale(), { day: "2-digit", month: "2-digit", year: "numeric" });
  }
  function labelStamp(secs: number) {
    return new Date(secs * 1000).toLocaleString(locale(), { day: "2-digit", month: "2-digit", year: "numeric", hour: "2-digit", minute: "2-digit" });
  }

  let labelEdit = $state<{ room: string; roomName: string; msg: TalkKept; label: WaLabel | null } | null>(null);
  let labelBusy = $state(false);
  let labelError = $state("");
  function startLabel(m: TalkMessage) {
    if (!token || !canLabel(m)) return;
    const had = marks.get(m.id);
    labelError = "";
    labelEdit = { room: token, roomName: room?.name ?? "", msg: keptOf(m), label: had ? toShared(had, room?.name) : null };
  }
  function editLabel(l: WaLabel) {
    const had = labels.find((x) => labelKey(x.room, x.msg.id) === l.key);
    if (!had) return;
    labelError = "";
    labelEdit = { room: had.room, roomName: had.roomName, msg: had.msg, label: l };
  }
  /** A lista que o backend devolveu, se a conta ainda é a do pedido. */
  function gotLabels(id: string, list: TalkLabel[]) {
    if (service.id !== id) return false;
    labelsSeq++;
    labels = list;
    return true;
  }
  async function saveLabel(name: string, note: string) {
    const target = labelEdit;
    if (!target || labelBusy) return;
    const id = service.id;
    labelBusy = true;
    labelError = "";
    try {
      const list = await api.talkLabelSet(id, target.room, target.roomName, name, note, target.msg);
      if (!gotLabels(id, list)) return;
      labelEdit = null;
      if (!target.label) ontoast(t("Mensagem etiquetada: {nome}", { nome: name }));
    } catch (err) {
      labelError = errorMessage(err);
    } finally {
      labelBusy = false;
    }
  }
  async function removeLabel() {
    const target = labelEdit;
    if (!target?.label || labelBusy) return;
    const id = service.id;
    labelBusy = true;
    labelError = "";
    try {
      const list = await api.talkLabelRemove(id, target.room, target.msg.id);
      if (!gotLabels(id, list)) return;
      if (labelsFocus?.key === target.label.key) labelsFocus = null;
      labelEdit = null;
    } catch (err) {
      labelError = errorMessage(err);
    } finally {
      labelBusy = false;
    }
  }
  // A etiqueta em edição saiu da lista, ou a conversa da mensagem fechou:
  // o diálogo fecha.
  $effect(() => {
    const e = labelEdit;
    if (!e || labelBusy) return;
    const key = e.label?.key;
    if (key ? !shared.some((l) => l.key === key) : e.room !== token) labelEdit = null;
  });

  let labelsOpen = $state(false);
  /** Etiqueta mostrada inteira na lista (`missing`: não achada na conversa). */
  let labelsFocus = $state<{ key: string; missing: boolean } | null>(null);
  function openLabels() {
    labelsFocus = null;
    labelsOpen = true;
    // A cópia pode ter mudado com a conversa aberta (editada, apagada: R6).
    void loadLabels();
  }
  /** Clique na lista (R4): a conversa na mensagem; sem ela, a cópia. */
  let labelOpening = false;
  async function openLabel(l: WaLabel) {
    // Outro salto em curso (clique numa citação): este clique não vale.
    if (labelOpening || jumping) return;
    labelOpening = true;
    const copy = () => {
      labelsFocus = { key: l.key, missing: true };
      labelsOpen = true;
    };
    try {
      if (l.msg.revoked || !rooms.some((r) => r.token === l.chat)) return copy();
      labelsOpen = false;
      labelsFocus = null;
      if (token !== l.chat) await openRoom(l.chat);
      // Já aberta, mas ainda chegando: espera o primeiro bloco.
      else await roomLoad;
      if (token !== l.chat) return;
      if (chatError || !(await jumpTo(Number(l.msg.id), true))) {
        if (token === l.chat) copy();
      }
    } finally {
      labelOpening = false;
    }
  }

  function nearTop(node: HTMLElement) {
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting)) void loadOlder();
    }, { root: node.closest(".messages"), rootMargin: "300px 0px 0px 0px" });
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }

  let readTimer: ReturnType<typeof setTimeout> | undefined;
  /** Marca como lida até a última vista (só com a janela em foco). */
  function markRead() {
    clearTimeout(readTimer);
    // Conversa e mensagem de agora: trocar de conversa cancela o pedido.
    const current = token;
    const upTo = last;
    if (!current || !upTo) return;
    readTimer = setTimeout(() => {
      if (current !== token || !document.hasFocus()) return;
      rooms = rooms.map((r) => (r.token === current ? { ...r, unread: 0, mention: false } : r));
      api.talkRead(service.id, current, upTo).catch(() => {});
    }, 600);
  }
  $effect(() => () => {
    clearTimeout(readTimer);
    chatSeq++;
  });
  // Mensagens que chegaram com a janela sem foco: lidas quando ela volta.
  $effect(() => {
    const back = () => markRead();
    window.addEventListener("focus", back);
    return () => window.removeEventListener("focus", back);
  });

  // Clique num aviso: abre a conversa.
  let revealed = 0;
  $effect(() => {
    if (!reveal || reveal.n === revealed || !connected) return;
    revealed = reveal.n;
    if (reveal.owner && !matchesScope(service, reveal.owner)) return;
    const jump = reveal.message;
    const target = reveal.token;
    void openRoom(target).then(() => { if (jump && token === target) void jumpTo(jump); });
  });

  // ---- Escrever

  let draft = $state("");
  let replyTo = $state<TalkMessage | null>(null);
  let sending = $state(false);
  let uploading = $state(false);
  let field: HTMLTextAreaElement | undefined = $state();

  async function sendDraft() {
    if (pending.length) return void sendPending();
    if (!token || sending || !draft.trim()) return;
    const text = draft;
    const reply = replyTo;
    const room = token;
    sending = true;
    // O texto enviado sai do campo já: o que for digitado durante o pedido
    // é o próximo rascunho e nunca é apagado pela confirmação deste.
    draft = "";
    replyTo = null;
    try {
      const sent = await api.talkSend(service.id, room, text, reply?.id);
      if (room !== token) return;
      // Só na tela: o cursor do recebimento (`last`) avança só com o que a
      // consulta trouxe, senão uma mensagem de outra pessoa anterior a esta
      // e ainda não recebida seria pulada. O eco do envio é ignorado pelo id.
      if (sent && !messages.some((m) => m.id === sent.id)) {
        messages = [...messages, sent];
      }
      toBottom();
      void loadRooms(true);
    } catch (err) {
      // Não enviou: o texto volta (antes do que já foi digitado depois).
      if (room === token) {
        draft = draft.trim() ? `${text}\n${draft}` : text;
        replyTo ??= reply;
      }
      ontoast(errorMessage(err));
    } finally {
      sending = false;
      field?.focus();
    }
  }

  // "Compartilhar do Nextcloud" (spec 51, R24): um arquivo que já está na
  // nuvem, na conversa de quando a pessoa pediu.
  let sharingRoom = $state<string | null>(null);

  /** Fecha o seletor e devolve o foco ao campo da mensagem. */
  function closeSharing() {
    sharingRoom = null;
    void tick().then(() => field?.focus());
  }

  async function shareFromCloud(id: string, entry: CloudEntry) {
    const room = sharingRoom;
    closeSharing();
    if (!room) return;
    try {
      await api.cloudShareRoom(id, entry.path, room);
      ontoast(t("{nome} foi compartilhado na conversa.", { nome: entry.name }));
    } catch (err) {
      ontoast(errorMessage(err));
    }
  }

  async function attach() {
    if (!token || uploading) return;
    // A conversa de quando a pessoa pediu: trocar de conversa com o seletor
    // aberto não manda o arquivo para a outra.
    const room = token;
    const picked = await pickFile({ multiple: false, directory: false }).catch(() => null);
    if (typeof picked !== "string" || token !== room || uploading) return;
    uploading = true;
    try {
      await api.talkUpload(service.id, room, picked);
      ontoast(t("Arquivo enviado."));
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      uploading = false;
    }
  }

  // Colar e arrastar (R18–R20): os arquivos esperam na prévia até a pessoa
  // confirmar; trocar de conversa esvazia a espera.
  let pending = $state<File[]>([]);
  // Texto ou arquivo por enviar: o Papeo não se atualiza sozinho no meio
  // (spec 10, R11).
  const unsent = $derived(!!draft.trim() || pending.length > 0 || uploading || sending);
  const holdKey = $derived(`talk:${service.id}`);
  $effect(() => {
    const key = holdKey;
    holdUpdate(key, unsent);
    return () => holdUpdate(key, false);
  });
  function queueFiles(files: File[]) {
    if (!token || !files.length || room?.readOnly) return;
    const r = addPending(pending, files);
    pending = r.kept;
    if (r.tooBig) ontoast(t("Arquivo grande demais (até 100 MB)."));
    if (r.overflow) ontoast(t("Dá para enviar até {n} arquivos de uma vez.", { n: PENDING_MAX }));
    field?.focus();
  }

  /** "Enviar" da prévia (ou Enter): os arquivos, um depois do outro, para a
   * conversa de quando a pessoa confirmou, e o texto escrito em seguida. O
   * que falhar (e os seguintes) fica na espera. */
  async function sendPending() {
    if (!token || !pending.length) return;
    if (uploading) {
      ontoast(t("Espere o envio em andamento terminar."));
      return;
    }
    const list = pending;
    const to = token;
    uploading = true;
    let done = 0;
    try {
      for (const f of list) {
        const bytes = new Uint8Array(await f.arrayBuffer());
        await api.talkUploadBytes(service.id, to, sendName(f, t("Imagem colada"), new Date()), bytes);
        done++;
      }
      ontoast(done === 1 ? t("Arquivo enviado.") : t("{n} arquivos enviados.", { n: done }));
    } catch (err) {
      // Fora da conversa, a prévia dela já saiu da tela: diz o que faltou.
      if (to !== token) ontoast(t("{n} arquivos não foram enviados: {erro}", { n: list.length - done, erro: errorMessage(err) }));
      else ontoast(errorMessage(err));
    } finally {
      uploading = false;
    }
    if (to !== token) return;
    // Só o que saiu deixa a espera: o que entrou durante o envio fica.
    const sent = new Set(list.slice(0, done));
    pending = pending.filter((f) => !sent.has(f));
    if (!pending.length && draft.trim()) await sendDraft();
  }

  function paste(e: ClipboardEvent) {
    const files = pastedFiles(e.clipboardData);
    if (!files.length) return;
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

  let dropping = $state(false);
  let dragDepth = 0;
  function hasFiles(e: DragEvent) {
    return !!token && !room?.readOnly && [...(e.dataTransfer?.types ?? [])].includes("Files");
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

  // Menções: "@algo" antes do cursor sugere participantes.
  let suggestions = $state<TalkMention[]>([]);
  let suggestAt = -1;
  let suggestIndex = $state(0);
  let mentionTimer: ReturnType<typeof setTimeout> | undefined;

  function typed() {
    autosize();
    clearTimeout(mentionTimer);
    if (!field || !token) return;
    const before = draft.slice(0, field.selectionStart ?? draft.length);
    const m = /(^|\s)@([^\s@]{0,30})$/.exec(before);
    if (!m) {
      suggestions = [];
      return;
    }
    suggestAt = before.length - m[2].length - 1;
    const search = m[2];
    const room = token;
    mentionTimer = setTimeout(() => {
      api
        .talkMentions(service.id, room, search)
        .then((list) => {
          if (room === token) {
            suggestions = list;
            suggestIndex = 0;
          }
        })
        .catch(() => (suggestions = []));
    }, 200);
  }

  function chooseMention(m: TalkMention) {
    if (!field || suggestAt < 0) return;
    const caret = field.selectionStart ?? draft.length;
    draft = `${draft.slice(0, suggestAt)}@${m.insert} ${draft.slice(caret)}`;
    suggestions = [];
    const at = suggestAt + m.insert.length + 2;
    requestAnimationFrame(() => {
      field?.focus();
      field?.setSelectionRange(at, at);
    });
  }

  function keydown(e: KeyboardEvent) {
    if (suggestions.length) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const n = suggestions.length;
        suggestIndex = (suggestIndex + (e.key === "ArrowDown" ? 1 : n - 1)) % n;
        return;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        e.preventDefault();
        chooseMention(suggestions[suggestIndex]);
        return;
      }
      if (e.key === "Escape") {
        suggestions = [];
        return;
      }
    }
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      void sendDraft();
    } else if (e.key === "Escape" && pending.length && !uploading) {
      pending = [];
    } else if (e.key === "Escape" && replyTo) {
      replyTo = null;
    }
  }

  function autosize() {
    if (!field) return;
    field.style.height = "auto";
    field.style.height = `${Math.min(field.scrollHeight, 160)}px`;
  }

  function startReply(m: TalkMessage) {
    replyTo = m;
    field?.focus();
  }

  // ---- Reações

  let picking = $state<number | null>(null);

  async function react(m: TalkMessage, emoji: string) {
    if (!token) return;
    picking = null;
    const existing = m.reactions.find((r) => r.emoji === emoji);
    const on = !existing?.mine;
    const update = (list: TalkMessage[]) =>
      list.map((x) => {
        if (x.id !== m.id) return x;
        let reactions = x.reactions.map((r) =>
          r.emoji === emoji ? { ...r, mine: on, count: r.count + (on ? 1 : -1) } : r,
        );
        if (!existing && on) reactions = [...reactions, { emoji, count: 1, mine: true }];
        return { ...x, reactions: reactions.filter((r) => r.count > 0) };
      });
    const oldReactions = messages.find((x) => x.id === m.id)?.reactions;
    messages = update(messages);
    try {
      await api.talkReact(service.id, token, m.id, emoji, on);
    } catch (err) {
      // Volta só a reação desta mensagem: mensagens que chegaram durante o
      // pedido ficam na tela.
      if (oldReactions) {
        messages = messages.map((x) => (x.id === m.id ? { ...x, reactions: oldReactions } : x));
      }
      ontoast(errorMessage(err));
    }
  }

  // ---- Arquivos

  let previews = $state<Record<string, string>>({});
  function previewOf(node: HTMLElement, { file, key }: { file: TalkFile; key: string }) {
    const seq = chatSeq;
    return observeMedia(node, () => api.talkPreview(service.id, file.id), (data) => {
      if (seq !== chatSeq) return;
      if (data) previews[key] = data;
      else delete previews[key];
    });
  }

  // Transcrição de arquivo de áudio (spec 59): o texto vale enquanto a
  // conversa está aberta.
  let hearingFile = $state<TalkFile | null>(null);
  let transcripts = $state<Record<string, string>>({});

  let fileBusy = $state<string | null>(null);
  async function openFile(f: TalkFile, open: boolean) {
    if (fileBusy) return;
    fileBusy = f.id;
    try {
      const path = await api.talkFile(service.id, f.path, f.name, open);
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

  function call() {
    if (!token || !service.talk) return;
    void api.openUrl(`${service.talk.server}/index.php/call/${token}`);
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
    return d.toLocaleDateString(locale(), { day: "numeric", month: "long", year: d.getFullYear() === now.getFullYear() ? undefined : "numeric" });
  }

  function when(secs: number) {
    if (!secs) return "";
    const d = new Date(secs * 1000);
    const now = new Date();
    if (d.toDateString() === now.toDateString()) return time(secs);
    return d.toLocaleDateString(locale(), { day: "numeric", month: "short" });
  }

  function size(n: number) {
    if (!n) return "";
    if (n < 1024) return `${n} B`;
    if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`;
    return `${(n / 1024 / 1024).toFixed(1)} MB`;
  }

  function pieces(text: string) {
    const out: { text: string; url?: string; mention?: boolean }[] = [];
    const re = /(https?:\/\/[^\s<>"')\]]+)|(@[^\s@]+(?: [A-ZÀ-Ý][^\s@]*)?)/g;
    let at = 0;
    for (const m of text.matchAll(re)) {
      if (m.index! > at) out.push({ text: text.slice(at, m.index) });
      if (m[1]) out.push({ text: m[1], url: m[1] });
      else out.push({ text: m[0], mention: true });
      at = m.index! + m[0].length;
    }
    if (at < text.length) out.push({ text: text.slice(at) });
    return out;
  }

  /** Mostra autor e data só quando mudam. */
  function head(i: number) {
    const m = messages[i];
    const prev = messages[i - 1];
    return {
      day: !prev || day(prev.time) !== day(m.time),
      author: !m.system && !m.own && (!prev || prev.system || prev.authorId !== m.authorId || m.time - prev.time > 300),
    };
  }
</script>

<svelte:document
  onpaste={documentPaste}
  onpointerdown={(e) => (lastClickInside = e.target instanceof Node && !!root?.contains(e.target))}
  onfocusin={(e) => {
    // Foco levado para fora do leitor (teclado): o colar deixa de ser dele.
    if (e.target instanceof Node && !root?.contains(e.target)) lastClickInside = false;
  }}
/>

<div class="talk" bind:this={root}>
  {#if !service.talk || status === "noPassword" || status === "auth"}
    <div class="notice">
      <MessagesSquare size={28} />
      {#if status === "auth"}
        <p>{t("O Nextcloud recusou o acesso do Papeo (o acesso pode ter sido revogado). Conecte de novo.")}</p>
      {:else if service.talk}
        <p>{t("O acesso ao Talk não está salvo neste computador.")}</p>
      {:else}
        <p>
          <strong>{service.name}</strong>
          {t("pode abrir direto no leitor do Papeo: só as conversas, mais leve que o site.")}
        </p>
      {/if}
      {#if connecting}
        <p class="muted"><LoaderCircle size={14} class="spin" /> {t("Aprove o acesso do Papeo na página que abriu no navegador…")}</p>
        <div class="actions"><button class="btn" onclick={cancelConnect}>{t("Cancelar")}</button></div>
      {:else}
        <div class="actions">
          <button class="btn btn-primary" onclick={connect}>{t("Conectar ao Talk")}</button>
          <button class="btn" onclick={onsite}><Globe size={15} /> {t("Usar o site")}</button>
        </div>
        <p class="muted small">{t("O login acontece no navegador (com a verificação em duas etapas, se houver). O Papeo recebe uma senha de app que pode ser revogada nas configurações do Nextcloud.")}</p>
      {/if}
      {#if connectError}<p class="error" role="alert">{connectError}</p>{/if}
    </div>
  {:else if files}
    <section class="files" aria-label={t("Arquivos")}>
      <CloudBrowser
        id={service.id}
        server={service.talk?.server ?? ""}
        backLabel={t("Voltar às conversas")}
        onback={() => (files = false)}
        onnotice={(text, action) => ontoast(text, action)}
        openUrl={(url) => void api.openUrl(url)}
        revealSaved={(path) => void api.mailRevealFile(path).catch(() => {})}
      />
    </section>
  {:else}
    <section class="rooms" class:hide-narrow={!!token} aria-label={t("Conversas")}>
      <div class="rooms-bar">
        <div class="search">
          <Search size={14} />
          <input bind:value={filter} placeholder={t("Buscar conversa")} aria-label={t("Buscar conversa")} />
          {#if filter}<button class="icon-btn ghost" onclick={() => (filter = "")} aria-label={t("Limpar a busca")}><X size={13} /></button>{/if}
        </div>
        <button class="icon-btn ghost" onclick={() => loadRooms()} aria-label={t("Atualizar")} title={t("Atualizar")}>
          <RefreshCw size={15} class={loadingRooms ? "spin" : ""} />
        </button>
        <button class="icon-btn ghost" onclick={openLabels} aria-label={t("Etiquetas")} title={t("Etiquetas")}>
          <Tag size={15} />
        </button>
        <button class="icon-btn ghost" onclick={() => (files = true)} aria-label={t("Arquivos do Nextcloud")} title={t("Arquivos do Nextcloud")}>
          <FolderOpen size={15} />
        </button>
      </div>
      <ul class="room-list">
        {#if roomsError}
          <li class="empty error" role="alert">{roomsError} <button class="btn" onclick={() => loadRooms()}>{t("Tentar de novo")}</button></li>
        {:else if !shown.length && !loadingRooms}
          <li class="empty">{filter ? t("Nada encontrado.") : t("Nenhuma conversa.")}</li>
        {/if}
        {#each shown as r (r.token)}
          <li>
            <button class="room" class:on={r.token === token} class:unread={r.unread > 0} onclick={() => openRoom(r.token)}>
              <span class="avatar" use:avatarOf={r}>
                {#if avatars[r.token]}<img src={avatars[r.token]} alt="" />{:else}{initials(r.name)}{/if}
              </span>
              <span class="room-text">
                <span class="line">
                  <span class="name">{r.name}</span>
                  {#if r.favorite}<Star size={11} class="fav" />{/if}
                  <span class="date">{when(r.activity)}</span>
                </span>
                <span class="line">
                  <span class="last">
                    {#if r.last}{r.last.own ? t("Você: ") : r.kind !== 1 && r.last.author ? `${r.last.author}: ` : ""}{r.last.text}{/if}
                  </span>
                  {#if r.mention}<span class="badge mention" title={t("Mencionaram você")}><AtSign size={11} /></span>{/if}
                  {#if r.unread}<span class="badge">{r.unread > 99 ? "99+" : r.unread}</span>{/if}
                </span>
              </span>
            </button>
          </li>
        {/each}
      </ul>
      <div class="foot">
        {#if status === "offline"}
          <p class="status"><CircleAlert size={13} /> {t("Sem conexão")}</p>
        {/if}
        <button class="link-btn" onclick={onsite}><Globe size={13} /> {t("Abrir no site")}</button>
        <button class="link-btn" onclick={() => disconnect()} title={t("Revoga o acesso do Papeo no Nextcloud")}><LogOut size={13} /> {t("Desconectar")}</button>
      </div>
    </section>

    <section
      class="chat"
      class:hide-narrow={!token}
      aria-label={t("Conversa")}
      ondragenter={dragEnter}
      ondragover={dragOver}
      ondragleave={dragLeave}
      ondrop={drop}
    >
      {#if !token}
        <div class="placeholder"><MessagesSquare size={28} /><span>{t("Escolha uma conversa.")}</span></div>
      {:else}
        <header class="chat-head">
          <button class="icon-btn ghost back" onclick={closeRoom} aria-label={t("Voltar às conversas")}><ArrowLeft size={17} /></button>
          <span class="avatar small">
            {#if avatars[token]}<img src={avatars[token]} alt="" />{:else}{initials(room?.name ?? "")}{/if}
          </span>
          <h2>{room?.name ?? ""}</h2>
          {#if room && token}
            <AssistButton {service} origin={{kind:"talk",room:token,message:null}} source={()=>messages}
              insert={room.readOnly ? undefined : value=>{draft=(draft?draft+"\n":"")+value;}}/>
            <FollowButton {service} title={room.name} person={room.name} origin={{kind:"talk",room:token,message:null}}/>
          {/if}
          <button class="icon-btn" aria-pressed={searching} onclick={toggleSearch} title={t("Buscar na conversa")} aria-label={t("Buscar na conversa")}><Search size={16}/></button>
          {#if room?.hasCall}<span class="live">{t("Chamada em andamento")}</span>{/if}
          <button class="icon-btn" onclick={call} title={t("Chamada (abre no navegador)")} aria-label={t("Chamada (abre no navegador)")}><Phone size={16} /></button>
        </header>
        {#if searching}
          <form class="in-room" onsubmit={e=>{e.preventDefault();stepSearch(1)}}>
            <input class="input" type="search" bind:this={searchInput} bind:value={needle} oninput={()=>cursor=null} aria-label={t("Texto na conversa")} placeholder={t("Buscar nas mensagens carregadas")}/>
            <small role="status">{found.findIndex(m=>m.id===cursor)+1} / {found.length}</small>
            <button class="icon-btn" type="button" disabled={!found.length} onclick={()=>stepSearch(-1)} aria-label={t("Resultado anterior")}><ChevronUp size={16}/></button>
            <button class="icon-btn" disabled={!found.length} aria-label={t("Próximo resultado")}><ChevronDown size={16}/></button>
            {#if more}<button type="button" class="btn" disabled={olderBusy} onclick={loadOlder}>{t("Carregar anteriores")}</button>{/if}
            <button class="icon-btn" type="button" onclick={toggleSearch} aria-label={t("Fechar busca")}><X size={16}/></button>
          </form>
        {/if}
        {#if messages.length > 150}<HistoryMode bind:full={fullHistory} />{/if}
        <div class="messages" bind:this={scroller}>
          {#if loadingChat}
            <div class="placeholder"><LoaderCircle size={20} class="spin" /></div>
          {:else if chatError}
            <div class="placeholder error" role="alert">{chatError}</div>
          {:else}
            {#if more}
              <div class="older" use:nearTop>{#if olderBusy}<LoaderCircle size={15} class="spin" />{/if}</div>
            {/if}
            {#each messages as m, i (m.id)}
              {@const h = head(i)}
              <HistoryRow enabled={messages.length > 150 && !fullHistory} msg={m.id} keep={flashId === m.id}>
              {#if h.day}<div class="day"><span>{day(m.time)}</span></div>{/if}
              {#if m.system}
                <div class="system">{m.text} · {time(m.time)}</div>
              {:else}
                <div class="msg" class:own={m.own} class:first={h.author} class:flash={flashId === m.id} data-msg={m.id}>
                  {#if h.author}<span class="author">{m.author}</span>{/if}
                  <div use:deferBubble class="bubble">
                    {#if m.parent}
                      <button class="quote" onclick={() => jumpTo(m.parent!.id)} title={t("Ir para a mensagem respondida")}><strong>{m.parent.author}</strong> {m.parent.text}</button>
                    {/if}
                    {#each m.files as f (f.id)}
                      {#if f.preview && f.mime.startsWith("image/")}
                        {@const previewKey = `${m.id}:${f.id}`}
                        <button class="image" use:previewOf={{ file: f, key: previewKey }} onclick={() => openFile(f, true)} title={f.name}>
                          {#if previews[previewKey]}<img src={previews[previewKey]} alt={f.name} />{:else}<span class="image-wait"><LoaderCircle size={16} class="spin" /></span>{/if}
                        </button>
                      {:else}
                        <span class="file" class:busy={fileBusy === f.id}>
                          <button class="file-open" onclick={() => openFile(f, true)} title={t("Abrir {nome}", { nome: f.name })}>
                            <FileText size={15} /> <span class="file-name">{f.name}</span> <span class="file-size">{size(f.size)}</span>
                          </button>
                          <button class="file-save" onclick={() => openFile(f, false)} aria-label={t("Salvar {nome} em Downloads", { nome: f.name })} title={t("Salvar em Downloads")}><Download size={14} /></button>
                          {#if isAudioFile(f.name, f.mime)}
                            <button class="file-save" onclick={() => (hearingFile = f)} aria-label={t("Transcrever {nome}", { nome: f.name })} title={transcripts[f.id] ? t("Ver a transcrição") : t("Transcrever")}><AudioLines size={14} /></button>
                          {/if}
                        </span>
                      {/if}
                    {/each}
                    {#if !(m.files.length && m.files.some((f) => f.name === m.text.trim()))}
                      <span class="text">{#each pieces(m.text) as p, k (k)}{#if p.url}<a href={p.url} onclick={(e) => { e.preventDefault(); void api.openUrl(p.url!); }}>{p.text}</a>{:else if p.mention}<span class="mention">{p.text}</span>{:else}{p.text}{/if}{/each}</span>
                    {/if}
                    <!-- Depois do texto: no alto, as ações da mensagem ficariam por cima. -->
                    {#if marks.has(m.id)}
                      {@const l = marks.get(m.id)!}
                      <button
                        class="label-chip"
                        onclick={() => startLabel(m)}
                        title={l.note ? t("Etiqueta posta em {data}: {nota}", { data: labelStamp(l.at), nota: l.note }) : t("Etiqueta posta em {data}", { data: labelStamp(l.at) })}
                        aria-label={t("Etiqueta {nome}, posta em {data}. Mudar ou tirar.", { nome: l.name, data: labelStamp(l.at) })}
                      ><Tag size={11} /><span class="label-name">{l.name}</span><span class="label-date">{labelDay(l.at)}</span></button>
                    {/if}
                    <span class="time">{time(m.time)}</span>
                  </div>
                  {#if m.reactions.length}
                    <div class="reactions">
                      {#each m.reactions as r (r.emoji)}
                        <button class="reaction" class:mine={r.mine} onclick={() => react(m, r.emoji)}>{r.emoji} {r.count}</button>
                      {/each}
                    </div>
                  {/if}
                  <div class="actions" class:open={picking === m.id}>
                    {#if picking === m.id}
                      {#each QUICK as e (e)}<button class="emoji" onclick={() => react(m, e)}>{e}</button>{/each}
                    {:else}
                      <button class="icon-btn ghost" onclick={() => (picking = m.id)} aria-label={t("Reagir")} title={t("Reagir")}><SmilePlus size={14} /></button>
                      {#if m.replyable && !room?.readOnly}
                        <button class="icon-btn ghost" onclick={() => startReply(m)} aria-label={t("Responder")} title={t("Responder")}><Reply size={14} /></button>
                      {/if}
                      {#if m.own && !m.files.length && !room?.readOnly}
                        <button class="icon-btn ghost" onclick={()=>target=m} aria-label={t("Alterar mensagem")} title={t("Alterar mensagem")}><Pencil size={14}/></button>
                      {/if}
                      {#if canLabel(m)}
                        <button class="icon-btn ghost" onclick={() => startLabel(m)} aria-label={marks.has(m.id) ? t("Mudar a etiqueta") : t("Etiquetar")} title={marks.has(m.id) ? t("Mudar a etiqueta") : t("Etiquetar")}><Tag size={14} /></button>
                      {/if}
                    {/if}
                  </div>
                </div>
              {/if}
              </HistoryRow>
            {/each}
          {/if}
        </div>
        {#if room?.readOnly}
          <p class="readonly">{t("Conversa só para leitura.")}</p>
        {:else}
          <div class="composer">
            {#if replyTo}
              <div class="replying">
                <Reply size={13} />
                <span><strong>{replyTo.author}</strong> {replyTo.text}</span>
                <button class="icon-btn ghost" onclick={() => (replyTo = null)} aria-label={t("Cancelar a resposta")}><X size={13} /></button>
              </div>
            {/if}
            {#if suggestions.length}
              <ul class="mentions" role="listbox" aria-label={t("Mencionar")}>
                {#each suggestions as s, k (s.insert)}
                  <li>
                    <button role="option" aria-selected={k === suggestIndex} class:on={k === suggestIndex} onmousedown={(e) => { e.preventDefault(); chooseMention(s); }}>
                      <AtSign size={12} /> {s.label}
                    </button>
                  </li>
                {/each}
              </ul>
            {/if}
            {#if pending.length}
              <PendingFiles
                files={pending}
                busy={uploading}
                note={draft.trim() ? t("O texto escrito vai em seguida.") : ""}
                onremove={(i) => (pending = pending.filter((_, k) => k !== i))}
                oncancel={() => {
                  pending = [];
                  field?.focus();
                }}
                onsend={() => void sendPending()}
              />
            {/if}
            <div class="write">
              <button class="icon-btn ghost" onclick={attach} disabled={uploading} aria-label={t("Enviar arquivo")} title={t("Enviar arquivo")}>
                {#if uploading}<LoaderCircle size={16} class="spin" />{:else}<Paperclip size={16} />{/if}
              </button>
              <button class="icon-btn ghost" onclick={() => (sharingRoom = token)} disabled={!token} aria-label={t("Compartilhar do Nextcloud")} title={t("Compartilhar do Nextcloud")}>
                <Cloud size={16} />
              </button>
              <textarea
                bind:this={field}
                bind:value={draft}
                rows="1"
                placeholder={t("Escreva uma mensagem")}
                aria-label={t("Mensagem")}
                oninput={typed}
                onkeydown={keydown}
                onpaste={paste}
                onblur={() => setTimeout(() => (suggestions = []), 150)}
              ></textarea>
              <button class="icon-btn send" onclick={sendDraft} disabled={sending || uploading || (!draft.trim() && !pending.length)} aria-label={t("Enviar")} title={t("Enviar")}>
                {#if sending}<LoaderCircle size={16} class="spin" />{:else}<Send size={16} />{/if}
              </button>
            </div>
          </div>
        {/if}
        {#if dropping}
          <div class="drop-zone" aria-hidden="true"><Upload size={28} /><span>{t("Solte para enviar")}</span></div>
        {/if}
      {/if}
    </section>
  {/if}
</div>

{#if hearingFile}
  {@const f = hearingFile}
  <TranscriptDialog
    name={f.name}
    text={transcripts[f.id] ?? null}
    run={(ticket) => api.talkTranscribe(service.id, f.path, ticket)}
    ondone={(text) => (transcripts = { ...transcripts, [f.id]: text })}
    onclose={() => (hearingFile = null)}
  />
{/if}

{#if labelsOpen}
  <LabelsPanel
    labels={shared}
    chat={token}
    focus={labelsFocus}
    onopen={openLabel}
    onedit={editLabel}
    onaudio={async () => ""}
    ontranscribe={async () => {}}
    oncanceltranscribe={() => {}}
    emptyText={t("Nenhuma mensagem etiquetada ainda. Numa mensagem, escolha \"Etiquetar\" para marcar o assunto dela; a etiqueta guarda a data e uma cópia do texto.")}
    missingText={t("A mensagem não foi encontrada na conversa (apagada, antiga demais ou sem conexão). Abaixo, a cópia guardada com a etiqueta.")}
    onclose={() => ((labelsOpen = false), (labelsFocus = null))}
  />
{/if}

{#if labelEdit}
  <LabelDialog
    label={labelEdit.label}
    preview={labelEdit.msg.deleted ? t("Mensagem apagada") : labelEdit.msg.text.trim() || labelEdit.msg.files.join(", ")}
    names={usedNames}
    hint={t("O Papeo guarda o dia e a hora da etiqueta e uma cópia do texto neste computador.")}
    busy={labelBusy}
    error={labelError}
    onsubmit={saveLabel}
    onremove={removeLabel}
    onclose={() => (labelEdit = null)}
  />
{/if}

{#if sharingRoom}
  <CloudPicker
    title={t("Compartilhar do Nextcloud")}
    only={service.id}
    onpick={(id, entry) => void shareFromCloud(id, entry)}
    onclose={closeSharing}
    onnotice={(text) => ontoast(text)}
  />
{/if}

{#if target && token}
  <talkChange.component {service} room={token} name={room?.name ?? ""} message={target} onclose={()=>target=null} onsaved={changed}/>
{/if}

<style>
  .in-room {display:flex;align-items:center;gap:5px;flex-wrap:wrap;padding:6px 12px;border-bottom:1px solid var(--border)}
  .in-room input {min-width:108px;flex:1}
  .in-room small {font-variant-numeric:tabular-nums;color:var(--text-muted)}
  .talk {
    position: absolute;
    inset: 0;
    display: grid;
    grid-template-columns: minmax(240px, 320px) 1fr;
    background: var(--bg);
    color: var(--text);
    min-height: 0;
  }
  .files {
    grid-column: 1 / -1;
    min-height: 0;
  }
  .notice {
    grid-column: 1 / -1;
    align-self: center;
    justify-self: center;
    max-width: 440px;
    padding: 0 16px;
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
  .room :global(.fav) {
    flex-shrink: 0;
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
  .badge.mention {
    padding: 0;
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
  .chat {
    position: relative;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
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
  .chat-head h2 {
    flex: 1 1 120px;
    min-width: 0;
    margin: 0;
    font-size: 15px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .live {
    font-size: 12px;
    color: var(--primary);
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
  .system {
    align-self: center;
    max-width: 80%;
    margin: 4px 0;
    font-size: 12px;
    color: var(--text-muted);
    text-align: center;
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
  .msg.flash .bubble {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .msg.own .bubble a,
  .msg.own .mention {
    color: inherit;
  }
  .text a {
    color: var(--accent);
  }
  .mention {
    font-weight: 600;
    color: var(--accent);
  }
  .time {
    align-self: flex-end;
    font-size: 10.5px;
    opacity: 0.65;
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
  .image {
    padding: 0;
    border: 0;
    background: none;
    cursor: zoom-in;
    border-radius: 10px;
    overflow: hidden;
  }
  .image img {
    display: block;
    max-width: min(320px, 100%);
    max-height: 320px;
  }
  .image-wait {
    width: 200px;
    height: 140px;
    display: grid;
    place-items: center;
    background: var(--bg);
    opacity: 0.6;
  }
  .file {
    display: inline-flex;
    align-items: center;
    border-radius: 10px;
    background: var(--bg);
    color: var(--text);
    overflow: hidden;
  }
  .file.busy {
    opacity: 0.6;
  }
  .file button {
    border: 0;
    background: transparent;
    font: inherit;
    color: inherit;
    cursor: pointer;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 8px;
  }
  .file button:hover {
    background: var(--bg-hover);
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
  /* Só a barrinha da mensagem: os botões da tela de conectar usam a mesma classe. */
  .msg .actions {
    position: absolute;
    top: -6px;
    right: -8px;
    display: flex;
    opacity: 0;
    pointer-events: none;
    gap: 2px;
    padding: 2px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg);
    box-shadow: var(--shadow-pop);
    z-index: 1;
  }
  .msg.own .actions {
    right: auto;
    left: -8px;
  }
  .msg:hover .actions,
  .msg:focus-within .actions,
  .msg .actions.open {
    opacity: 1;
    pointer-events:auto;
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
  .readonly {
    margin: 0;
    padding: 12px;
    text-align: center;
    color: var(--text-muted);
    border-top: 1px solid var(--border);
  }
  .composer {
    position: relative;
    border-top: 1px solid var(--border);
    padding: 8px 12px;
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
  .mentions {
    position: absolute;
    bottom: 100%;
    left: 52px;
    margin: 0 0 4px;
    padding: 4px;
    list-style: none;
    min-width: 200px;
    max-height: 240px;
    overflow-y: auto;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg);
    box-shadow: var(--shadow-pop);
  }
  .mentions button {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 8px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    font: inherit;
    color: inherit;
    text-align: left;
    cursor: pointer;
  }
  .mentions button.on,
  .mentions button:hover {
    background: var(--bg-hover);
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
  .talk :global(.spin) {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .talk :global(.spin) {
      animation: none;
    }
  }
  @container reader (max-width: 700px) {
    .talk {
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
