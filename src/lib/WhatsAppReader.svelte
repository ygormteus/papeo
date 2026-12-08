<script lang="ts">
  import {
    ArrowLeft,
    Ban,
    BellOff,
    CircleAlert,
    Download,
    FileText,
    Globe,
    LoaderCircle,
    MessageCircle,
    Paperclip,
    Phone,
    Play,
    QrCode,
    Reply,
    Search,
    Send,
    Smartphone,
    SmilePlus,
    TriangleAlert,
    Unlink,
    User,
    Users,
    X,
  } from "@lucide/svelte";
  import { tick, untrack } from "svelte";
  import { open as pickFile } from "@tauri-apps/plugin-dialog";
  import { locale, t } from "./i18n.svelte";
  import { pieces, size, when } from "./mail/format";
  import { chatTitle, duration, kindLabel, phoneOf, preview, summary } from "./whatsapp/format";
  import {
    api,
    errorMessage,
    onWaChats,
    onWaMessage,
    onWaState,
    type ServiceView,
    type WaChat,
    type WaLink,
    type WaMsg,
  } from "./api";

  // WhatsApp pelo leitor do Papeo (spec 52): vincular como aparelho
  // conectado, conversas guardadas neste computador, texto, arquivos,
  // citações, reações e fotos. Chamadas abrem o site.
  let {
    service,
    reveal,
    onsite,
    ontoast,
  }: {
    service: ServiceView;
    /** Conversa a abrir (clique num aviso); muda a cada pedido. */
    reveal: { chat: string; n: number } | null;
    onsite: () => void;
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
    const number = byPhone ? phone.trim() : "";
    if (byPhone && !number) {
      linkError = t("Informe o número do celular com o código do país.");
      return;
    }
    linkBusy = true;
    try {
      await api.waLink(service.id, number || undefined);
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

  // ---- Conversas (R11)

  let chats = $state<WaChat[]>([]);
  let chatsError = $state("");
  let filter = $state("");
  const shown = $derived.by(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return chats;
    const digits = q.replace(/\D/g, "");
    return chats.filter(
      (c) => chatTitle(c).toLowerCase().includes(q) || (digits.length >= 3 && (c.phone ?? "").includes(digits)),
    );
  });

  async function loadChats() {
    try {
      const list = await api.waChats(service.id);
      // A conversa aberta sumiu da lista (juntada à do número quando o
      // WhatsApp revela o LID, ou apagada): volta à lista em vez de ficar
      // numa conversa que não recebe mais nada.
      const vanished = !!chatId && chats.some((c) => c.id === chatId) && !list.some((c) => c.id === chatId);
      chats = list;
      chatsError = "";
      if (vanished) closeChat();
      // Chegou mensagem com a conversa aberta e a janela sem foco (ou
      // noutra janela): lida agora, se a pessoa está olhando.
      if (chatId && list.some((c) => c.id === chatId && c.unread > 0)) markRead();
    } catch (err) {
      chatsError = errorMessage(err);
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
    if (paired) {
      void loadChats();
    } else {
      chats = [];
      closeChat();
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
    return () => {
      gone = true;
      clearTimeout(chatsTimer);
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
    api
      .waAvatar(service.id, chat)
      .then((data) => {
        if (data) avatars = { ...avatars, [chat]: data };
      })
      .catch(() => {})
      // Sem foto (ou sem conexão): pode pedir de novo quando voltar à tela;
      // o backend guarda a resposta por uma hora.
      .finally(() => avatarAsked.delete(chat));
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

  function closeChat() {
    clearTimeout(readTimer);
    chatSeq++;
    if (chatId) api.waOpen(service.id, null).catch(() => {});
    chatId = null;
    messages = [];
    chatError = "";
    draft = "";
    resetChatExtras();
  }

  /** Citação, seletor de reação e mídia carregada da conversa anterior. */
  function resetChatExtras() {
    replyTo = null;
    picking = null;
    audio = {};
    visuals = {};
    visualAsked.clear();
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
  let olderTask: Promise<void> | null = null;
  function loadOlder(): Promise<void> {
    if (!chatId || !more || !messages.length) return Promise.resolve();
    olderTask ??= fetchOlder(chatId, messages[0].id).finally(() => (olderTask = null));
    return olderTask;
  }

  async function fetchOlder(current: string, before: string) {
    const seq = chatSeq;
    olderBusy = true;
    try {
      const list = await api.waMessages(service.id, current, before);
      if (seq !== chatSeq) return;
      const height = scroller?.scrollHeight ?? 0;
      const have = new Set(messages.map((m) => m.id));
      messages = [...list.filter((m) => !have.has(m.id)), ...messages];
      more = list.length >= PAGE;
      requestAnimationFrame(() => {
        if (scroller) scroller.scrollTop += scroller.scrollHeight - height;
      });
    } catch (err) {
      ontoast(errorMessage(err));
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

  // Clicar na citação leva à mensagem citada, carregando as anteriores até
  // ela (no máximo 10 blocos) quando ainda não está na tela.
  let flashId = $state<string | null>(null);
  let flashTimer: ReturnType<typeof setTimeout> | undefined;
  let jumping = false;
  async function jumpTo(id: string) {
    if (jumping) return;
    const seq = chatSeq;
    jumping = true;
    try {
      for (let n = 0; n < 10 && more && !messages.some((m) => m.id === id); n++) {
        const before = messages.length;
        await loadOlder();
        if (seq !== chatSeq || messages.length === before) break;
      }
      if (seq !== chatSeq) return;
      await tick();
      await new Promise((r) => requestAnimationFrame(r));
      const el = [...(scroller?.querySelectorAll<HTMLElement>("[data-msg]") ?? [])].find((e) => e.dataset.msg === id);
      if (!el) {
        ontoast(t("A mensagem citada não está guardada neste computador."));
        return;
      }
      el.scrollIntoView({ block: "center", behavior: "smooth" });
      flashId = id;
      clearTimeout(flashTimer);
      flashTimer = setTimeout(() => (flashId = null), 2500);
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
    void openChat(reveal.chat);
  });

  // ---- Escrever

  let draft = $state("");
  let sending = $state(false);
  let field: HTMLTextAreaElement | undefined = $state();

  let replyTo = $state<WaMsg | null>(null);

  async function sendDraft() {
    if (!chatId || sending || !draft.trim()) return;
    const text = draft;
    const current = chatId;
    const reply = replyTo;
    sending = true;
    // O texto sai do campo já: o que for digitado durante o envio é o
    // próximo rascunho.
    draft = "";
    replyTo = null;
    autosize();
    try {
      const sent = await api.waSend(service.id, current, text, reply?.id ?? null);
      if (current !== chatId) return;
      receive(sent);
      toBottom();
    } catch (err) {
      // Não enviou: o texto volta (antes do que já foi digitado depois).
      if (current === chatId) {
        draft = draft.trim() ? `${text}\n${draft}` : text;
        replyTo ??= reply;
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
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      void sendDraft();
    } else if (e.key === "Escape" && replyTo) {
      replyTo = null;
    }
  }

  function startReply(m: WaMsg) {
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
    const picked = await pickFile({ multiple: false, directory: false }).catch(() => null);
    if (typeof picked !== "string" || current !== chatId || uploading) return;
    const photo = /\.(jpe?g|png|webp)$/i.test(picked);
    const caption = photo ? draft.trim() : "";
    const reply = replyTo;
    uploading = true;
    try {
      const sent = await api.waUpload(service.id, current, picked, caption || null, reply?.id ?? null);
      if (current !== chatId) return;
      receive(sent);
      toBottom();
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

  // Áudio e mensagem de voz tocam no leitor (`data:` só desta conversa).
  let audio = $state<Record<string, string>>({});
  async function playAudio(m: WaMsg) {
    if (!chatId || fileBusy || !m.hasMedia) return;
    const current = chatId;
    fileBusy = m.id;
    try {
      const data = await api.waMedia(service.id, current, m.id, "data");
      if (current === chatId) audio = { ...audio, [m.id]: data };
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      fileBusy = null;
    }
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
  const visualAsked = new Set<string>();
  function visualOf(node: HTMLElement, m: WaMsg) {
    const current = chatId;
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((e) => e.isIntersecting) || !current || !m.hasMedia || visualAsked.has(m.id)) return;
        visualAsked.add(m.id);
        api
          .waMedia(service.id, current, m.id, "data")
          .then((data) => {
            if (current === chatId) visuals = { ...visuals, [m.id]: data };
          })
          // Sem conexão agora: tenta de novo quando voltar à tela.
          .catch(() => visualAsked.delete(m.id));
      },
      { rootMargin: "200px 0px" },
    );
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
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
    const m = messages[i];
    const prev = messages[i - 1];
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

  function mediaLine(m: WaMsg) {
    const parts = [kindLabel(m.kind, m.fileName)];
    if (m.seconds) parts.push(duration(m.seconds));
    if (m.size) parts.push(size(m.size));
    return parts.filter(Boolean).join(" · ");
  }

</script>

<div class="wa">
  {#if !linkReady}
    <div class="notice"><LoaderCircle size={22} class="spin" /></div>
  {:else if !paired}
    <div class="notice">
      {#if link.phase === "linking"}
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
          <p class="error" role="alert">{t("O celular desconectou o Papeo. As conversas guardadas neste computador foram apagadas; vincule de novo para continuar.")}</p>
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
    <section class="rooms" class:hide-narrow={!!chatId} aria-label={t("Conversas")}>
      <div class="rooms-bar">
        <div class="search">
          <Search size={14} />
          <input bind:value={filter} placeholder={t("Buscar conversa")} aria-label={t("Buscar conversa")} />
          {#if filter}<button class="icon-btn ghost" onclick={() => (filter = "")} aria-label={t("Limpar a busca")}><X size={13} /></button>{/if}
        </div>
      </div>
      <ul class="room-list">
        {#if chatsError}
          <li class="empty error" role="alert">{chatsError} <button class="btn" onclick={() => loadChats()}>{t("Tentar de novo")}</button></li>
        {:else if !shown.length}
          <li class="empty">
            {#if filter}
              {t("Nada encontrado.")}
            {:else if link.phase === "connected"}
              {t("Nenhuma conversa ainda. As recentes chegam do celular em instantes.")}
            {:else}
              {t("Nenhuma conversa guardada neste computador.")}
            {/if}
          </li>
        {/if}
        {#each shown as c (c.id)}
          <li>
            <button class="room" class:on={c.id === chatId} class:unread={c.unread > 0} onclick={() => openChat(c.id)}>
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
                  {#if c.muted}<span class="muted-icon" title={t("Silenciada no celular")}><BellOff size={12} /></span>{/if}
                  {#if c.unread}<span class="badge" class:quiet={c.muted}>{c.unread > 99 ? "99+" : c.unread}</span>{/if}
                </span>
              </span>
            </button>
          </li>
        {/each}
      </ul>
      <div class="foot">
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

    <section class="chat" class:hide-narrow={!chatId} aria-label={t("Conversa")}>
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
            {#if chat && !chat.group && chat.name && chat.phone}<span class="sub">{chat.phone}</span>{/if}
          </div>
          {#if chat?.muted}<span class="muted-icon" title={t("Silenciada no celular")}><BellOff size={14} /></span>{/if}
          <button class="icon-btn" onclick={onsite} title={t("Chamada (abre o site do WhatsApp)")} aria-label={t("Chamada (abre o site do WhatsApp)")}><Phone size={16} /></button>
        </header>
        <div class="messages" bind:this={scroller}>
          {#if loadingChat && !messages.length}
            <div class="placeholder"><LoaderCircle size={20} class="spin" /></div>
          {:else if chatError}
            <div class="placeholder error" role="alert">{chatError}</div>
          {:else}
            {#if more}
              <div class="older" use:nearTop>{#if olderBusy}<LoaderCircle size={15} class="spin" />{/if}</div>
            {:else if messages.length}
              <p class="history-note">{t("Só as mensagens guardadas neste computador aparecem aqui; as mais antigas ficam no celular.")}</p>
            {/if}
            {#each messages as m, i (m.id)}
              {@const h = head(i)}
              {#if h.day}<div class="day"><span>{day(m.ts)}</span></div>{/if}
              <div class="msg" class:own={m.fromMe} class:first={h.first} class:flash={flashId === m.id} data-msg={m.id}>
                {#if h.author}<span class="author">{author(m)}</span>{/if}
                <div class="bubble" class:sticker={m.kind === "sticker" && !m.revoked}>
                  {#if m.revoked}
                    <span class="gone"><Ban size={13} /> {m.fromMe ? t("Você apagou esta mensagem") : t("Mensagem apagada")}</span>
                  {:else}
                    {#if m.quote}
                      <button class="quote" onclick={() => jumpTo(m.quote!.id)} title={t("Ir para a mensagem citada")}>
                        {summary(m.quote.kind, m.quote.text) || t("Mensagem")}
                      </button>
                    {/if}
                    {#if m.kind === "sticker"}
                      {#if visuals[m.id]}
                        <img class="sticker-img" src={visuals[m.id]} alt={kindLabel(m.kind)} />
                      {:else if m.hasMedia}
                        <span class="sticker-img wait" use:visualOf={m} aria-label={kindLabel(m.kind)}></span>
                      {:else}
                        <span class="media">{kindLabel(m.kind)}</span>
                      {/if}
                    {:else if m.kind === "image"}
                      {#if m.hasMedia || m.thumb}
                        <button
                          class="photo"
                          style:aspect-ratio={ratio(m)}
                          onclick={() => openMedia(m, "view")}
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
                      {#if m.thumb}
                        <button
                          class="thumb"
                          onclick={() => openMedia(m, "view")}
                          disabled={!m.hasMedia || fileBusy === m.id}
                          title={t("Abrir o vídeo")}
                        >
                          <img src={`data:image/jpeg;base64,${m.thumb}`} alt={kindLabel(m.kind)} />
                          <span class="play-badge"><Play size={18} /></span>
                        </button>
                      {/if}
                      {@render fileRow(m, mediaLine(m))}
                    {:else if m.kind === "voice" || m.kind === "audio"}
                      {#if audio[m.id]}
                        <!-- svelte-ignore a11y_media_has_caption -->
                        <audio class="player" controls autoplay src={audio[m.id]} onerror={() => audioFailed(m)}></audio>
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
                    {:else if m.kind === "document"}
                      {@render fileRow(m, m.fileName ?? kindLabel(m.kind))}
                    {:else if m.kind !== "text"}
                      <span class="media">{mediaLine(m)}</span>
                    {/if}
                    {#if m.text && m.kind !== "document"}
                      <span class="text">{#each pieces(m.text) as p, k (k)}{#if p.url}<a href={p.url} onclick={(e) => { e.preventDefault(); void api.openUrl(p.url!); }}>{p.text}</a>{:else}{p.text}{/if}{/each}</span>
                    {:else if m.text && m.kind === "document" && m.text !== m.fileName}
                      <span class="text">{m.text}</span>
                    {/if}
                  {/if}
                  <span class="time">{#if m.edited && !m.revoked}{t("editada")} · {/if}{time(m.ts)}</span>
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
                {#if !m.revoked && link.phase === "connected"}
                  <div class="msg-actions" class:open={picking === m.id}>
                    {#if picking === m.id}
                      {#each QUICK as e (e)}<button class="emoji" onclick={() => react(m, e)}>{e}</button>{/each}
                      <button class="icon-btn ghost" onclick={() => (picking = null)} aria-label={t("Fechar")}><X size={13} /></button>
                    {:else}
                      <button class="icon-btn ghost" onclick={() => (picking = m.id)} aria-label={t("Reagir")} title={t("Reagir")}><SmilePlus size={14} /></button>
                      <button class="icon-btn ghost" onclick={() => startReply(m)} aria-label={t("Responder")} title={t("Responder")}><Reply size={14} /></button>
                    {/if}
                  </div>
                {/if}
              </div>
            {/each}
          {/if}
        </div>
        <div class="composer">
          {#if replyTo}
            <div class="replying">
              <Reply size={13} />
              <span><strong>{quoteAuthor(replyTo)}</strong> {summary(replyTo.kind, replyTo.text, replyTo.fileName) || t("Mensagem")}</span>
              <button class="icon-btn ghost" onclick={() => (replyTo = null)} aria-label={t("Cancelar a resposta")}><X size={13} /></button>
            </div>
          {/if}
          <div class="write">
            <button
              class="icon-btn ghost"
              onclick={attach}
              disabled={uploading || link.phase !== "connected"}
              aria-label={t("Enviar arquivo")}
              title={t("Enviar arquivo (numa foto, o texto escrito vira a legenda)")}
            >
              {#if uploading}<LoaderCircle size={16} class="spin" />{:else}<Paperclip size={16} />{/if}
            </button>
            <textarea
              bind:this={field}
              bind:value={draft}
              rows="1"
              placeholder={t("Escreva uma mensagem")}
              aria-label={t("Mensagem")}
              oninput={autosize}
              onkeydown={keydown}
            ></textarea>
            <button class="icon-btn send" onclick={sendDraft} disabled={sending || !draft.trim()} aria-label={t("Enviar")} title={t("Enviar")}>
              {#if sending}<LoaderCircle size={16} class="spin" />{:else}<Send size={16} />{/if}
            </button>
          </div>
        </div>
      {/if}
    </section>
  {/if}
</div>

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
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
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
    align-items: center;
    gap: 10px;
    padding: 8px 14px;
    border-bottom: 1px solid var(--border);
  }
  .chat-title {
    flex: 1;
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
  @media (max-width: 700px) {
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
