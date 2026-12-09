<script lang="ts">
  // Canal aberto (spec 52, R63–R65): publicações (texto, foto, vídeo, enquete),
  // reações e votos, silenciar e deixar de seguir. Nada fica guardado.
  import { ArrowLeft, BadgeCheck, Bell, BellOff, Check, EllipsisVertical, LoaderCircle, Megaphone, Play, SmilePlus, Unlink, X } from "@lucide/svelte";
  import { tick, untrack } from "svelte";
  import ConfirmDialog from "../ConfirmDialog.svelte";
  import ContextMenu from "../ContextMenu.svelte";
  import { t } from "../i18n.svelte";
  import { when } from "../mail/format";
  import { api, errorMessage, onWaChannel, type MenuItem, type WaChannel, type WaChannelPost } from "../api";
  import { followers, thumbUrl } from "./extras";

  let {
    id,
    channel,
    picture,
    connected,
    ontoast,
    onback,
    onchange,
    onleft,
  }: {
    id: string;
    channel: WaChannel;
    picture?: string;
    connected: boolean;
    ontoast: (text: string) => void;
    onback: () => void;
    /** Silenciou ou reativou: recarregar a lista. */
    onchange: () => void;
    /** Deixou de seguir. */
    onleft: () => void;
  } = $props();

  const PAGE = 30;
  const QUICK = ["👍", "❤️", "😂", "😮", "😢", "🙏"];

  const jid = $derived(channel.jid);
  let posts = $state<WaChannelPost[]>([]);
  let loading = $state(false);
  let error = $state("");
  let more = $state(false);
  let olderBusy = $state(false);
  let seq = 0;
  let scroller = $state<HTMLDivElement>();

  function atBottom() {
    return !scroller || scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 80;
  }
  async function toBottom() {
    await tick();
    requestAnimationFrame(() => scroller && (scroller.scrollTop = scroller.scrollHeight));
  }

  // Abrir: as 30 mais novas e avisar o backend; trocar ou fechar: avisar de novo.
  $effect(() => {
    const current = jid;
    if (!connected) return;
    untrack(() => {
      const mine = ++seq;
      posts = [];
      more = false;
      error = "";
      loading = true;
      media = {};
      loadedOrder = [];
      picking = null;
      api.waChannelWatch(id, current, true).catch(() => {});
      api
        .waChannelMessages(id, current)
        .then((list) => {
          if (mine !== seq) return;
          // Publicações que chegaram durante o pedido ficam.
          const have = new Set(list.map((p) => p.serverId));
          posts = [...list, ...posts.filter((p) => !have.has(p.serverId))].sort((a, b) => a.serverId - b.serverId);
          more = list.length >= PAGE;
          void toBottom();
        })
        .catch((err) => {
          if (mine === seq) error = errorMessage(err);
        })
        .finally(() => {
          if (mine === seq) loading = false;
        });
    });
    return () => {
      seq++;
      api.waChannelWatch(id, current, false).catch(() => {});
    };
  });

  // Publicação nova e contagens novas do canal aberto.
  $effect(() => {
    let gone = false;
    let stop: (() => void) | undefined;
    void onWaChannel((r) => {
      if (r.id !== id || r.channel !== jid) return;
      if (r.kind === "post") {
        const stick = atBottom();
        const at = posts.findIndex((p) => p.serverId === r.post.serverId);
        posts = at >= 0 ? posts.map((p, i) => (i === at ? r.post : p)) : [...posts, r.post];
        if (at < 0 && stick) void toBottom();
      } else {
        posts = posts.map((p) =>
          p.serverId === r.serverId ? { ...p, counts: r.counts, pollCounts: r.pollCounts ?? p.pollCounts } : p,
        );
      }
    }).then((un) => (gone ? un() : (stop = un)));
    return () => {
      gone = true;
      stop?.();
    };
  });

  async function loadOlder() {
    if (olderBusy || !more || !posts.length || !connected) return;
    const mine = seq;
    const before = Math.min(...posts.map((p) => p.serverId));
    olderBusy = true;
    try {
      const list = await api.waChannelMessages(id, jid, before);
      if (mine !== seq) return;
      const height = scroller?.scrollHeight ?? 0;
      const have = new Set(posts.map((p) => p.serverId));
      posts = [...list.filter((p) => !have.has(p.serverId)), ...posts].sort((a, b) => a.serverId - b.serverId);
      more = list.length >= PAGE;
      await tick();
      requestAnimationFrame(() => scroller && (scroller.scrollTop += scroller.scrollHeight - height));
    } catch (err) {
      if (mine === seq) ontoast(errorMessage(err));
    } finally {
      if (mine === seq) olderBusy = false;
    }
  }
  function nearTop(node: HTMLElement) {
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) void loadOlder();
      },
      { root: node.closest(".posts"), rootMargin: "300px 0px 0px 0px" },
    );
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }

  // ---- Mídia: a miniatura vem na publicação; a foto inteira ao aparecer, o vídeo ao tocar.
  let media = $state<Record<number, { url?: string; busy?: boolean; failed?: boolean }>>({});
  /** Fotos e vídeos inteiros guardados de uma vez (os mais antigos saem e voltam a baixar se aparecerem). */
  const MEDIA_KEEP = 24;
  let loadedOrder: number[] = [];
  async function loadMedia(p: WaChannelPost) {
    const mine = seq;
    const cur = media[p.serverId];
    if (cur?.busy || cur?.url || !connected) return;
    media = { ...media, [p.serverId]: { busy: true } };
    try {
      const url = await api.waChannelMedia(id, jid, p.serverId);
      if (mine !== seq) return;
      const next = { ...media, [p.serverId]: { url } };
      loadedOrder = [...loadedOrder.filter((k) => k !== p.serverId), p.serverId];
      while (loadedOrder.length > MEDIA_KEEP) delete next[loadedOrder.shift()!];
      media = next;
    } catch {
      if (mine === seq) media = { ...media, [p.serverId]: { failed: true } };
    }
  }
  function visibleImage(node: HTMLElement, p: WaChannelPost) {
    // Só foto baixa sozinha; vídeo só quando a pessoa toca.
    if (p.kind !== "image") return {};
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting)) void loadMedia(p);
    });
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }

  // ---- Reagir e votar (atualiza já; as contagens do servidor chegam depois)
  let picking = $state<number | null>(null);
  let acting = $state(false);

  function patch(serverId: number, change: (p: WaChannelPost) => WaChannelPost) {
    posts = posts.map((p) => (p.serverId === serverId ? change(p) : p));
  }

  async function react(p: WaChannelPost, emoji: string) {
    if (acting || !connected) return;
    picking = null;
    const before = p;
    const counts = new Map(p.counts.map((c) => [c.emoji, c.count]));
    if (p.myReaction) counts.set(p.myReaction, Math.max(0, (counts.get(p.myReaction) ?? 1) - 1));
    if (emoji) counts.set(emoji, (counts.get(emoji) ?? 0) + 1);
    patch(p.serverId, (x) => ({
      ...x,
      myReaction: emoji || null,
      counts: [...counts].filter(([, n]) => n > 0).map(([e, count]) => ({ emoji: e, count })).sort((a, b) => b.count - a.count),
    }));
    acting = true;
    try {
      await api.waChannelAct(id, jid, { op: "react", serverId: p.serverId, emoji });
    } catch (err) {
      patch(p.serverId, () => before);
      ontoast(errorMessage(err));
    } finally {
      acting = false;
    }
  }

  const myVote = (p: WaChannelPost) => p.poll?.votes?.find((v) => v.voter === "")?.options ?? [];

  async function vote(p: WaChannelPost, option: string) {
    if (!p.poll || acting || !connected) return;
    const mine = myVote(p);
    const sel = p.poll.selectable;
    let next: string[];
    if (mine.includes(option)) next = mine.filter((o) => o !== option);
    else if (sel === 1) next = [option];
    else next = [...mine, option];
    if (sel > 1 && next.length > sel) {
      ontoast(t("Escolha no máximo {n} opções.", { n: sel }));
      return;
    }
    const before = p;
    const poll = p.poll;
    const counts = [...(p.pollCounts ?? poll.options.map(() => 0))];
    poll.options.forEach((o, i) => {
      if (mine.includes(o)) counts[i] = Math.max(0, counts[i] - 1);
      if (next.includes(o)) counts[i] += 1;
    });
    patch(p.serverId, (x) => ({
      ...x,
      pollCounts: counts,
      poll: { ...poll, votes: next.length ? [{ voter: "", options: next }] : [] },
    }));
    acting = true;
    try {
      await api.waChannelAct(id, jid, { op: "vote", serverId: p.serverId, options: next });
    } catch (err) {
      patch(p.serverId, () => before);
      ontoast(errorMessage(err));
    } finally {
      acting = false;
    }
  }

  // ---- Menu: silenciar ou reativar, deixar de seguir
  let menu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);
  function openMenu(e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    menu = {
      x: r.left,
      y: r.bottom,
      items: [
        {
          label: channel.muted ? t("Reativar") : t("Silenciar"),
          icon: channel.muted ? Bell : BellOff,
          run: () => void mute(!channel.muted),
        },
        { label: t("Deixar de seguir"), icon: Unlink, danger: true, run: () => (leaving = true) },
      ],
    };
  }
  async function mute(on: boolean) {
    try {
      await api.waChannelAct(id, jid, { op: "mute", on });
      onchange();
    } catch (err) {
      ontoast(errorMessage(err));
    }
  }
  let leaving = $state(false);
  async function leave() {
    try {
      await api.waChannelAct(id, jid, { op: "unfollow" });
      leaving = false;
      onleft();
    } catch (err) {
      leaving = false;
      ontoast(errorMessage(err));
    }
  }

  const total = (p: WaChannelPost) => (p.pollCounts ?? []).reduce((a, b) => a + b, 0);
  const votes = (n: number) => (n === 1 ? t("1 voto") : t("{n} votos", { n }));
</script>

<header class="head">
  <button class="icon-btn ghost back" onclick={onback} aria-label={t("Voltar aos canais")} title={t("Voltar aos canais")}><ArrowLeft size={17} /></button>
  <span class="pic">{#if picture}<img src={picture} alt="" />{:else}<Megaphone size={15} />{/if}</span>
  <div class="title">
    <h2>
      <span class="tname">{channel.name}</span>
      {#if channel.verified}<span class="verified" title={t("Canal verificado")} role="img" aria-label={t("Canal verificado")}><BadgeCheck size={15} /></span>{/if}
    </h2>
    <span class="sub">{followers(channel.subscribers)}</span>
  </div>
  {#if channel.muted}<span class="muted-icon" title={t("Silenciado")} role="img" aria-label={t("Silenciado")}><BellOff size={14} /></span>{/if}
  <button class="icon-btn" onclick={openMenu} disabled={!connected} aria-haspopup="menu" aria-label={t("Mais ações do canal")} title={t("Mais ações do canal")}>
    <EllipsisVertical size={16} />
  </button>
</header>

<div class="posts" bind:this={scroller}>
  {#if loading && !posts.length}
    <div class="center"><LoaderCircle size={20} class="spin" /></div>
  {:else if error}
    <div class="center error" role="alert">{error}</div>
  {:else}
    {#if more}
      <div class="older" use:nearTop>{#if olderBusy}<LoaderCircle size={15} class="spin" />{/if}</div>
    {:else if posts.length}
      <p class="note">{t("Início do canal.")}</p>
    {:else}
      <p class="note">{t("Nenhuma publicação.")}</p>
    {/if}
    {#each posts as p (p.serverId)}
      <article class="post" aria-label={t("Publicação de {quando}", { quando: when(p.ts) })}>
        {#if p.kind === "image" || p.kind === "video"}
          {@const m = media[p.serverId]}
          <div class="media" style:aspect-ratio={p.width && p.height ? `${p.width} / ${p.height}` : undefined} use:visibleImage={p}>
            {#if p.kind === "image"}
              {#if m?.url}<img src={m.url} alt={p.text ?? ""} />{:else if p.thumb}<img class="blur" src={thumbUrl(p.thumb)} alt="" />{/if}
            {:else if m?.url}
              <!-- svelte-ignore a11y_media_has_caption -->
              <video src={m.url} controls autoplay playsinline></video>
            {:else}
              {#if p.thumb}<img src={thumbUrl(p.thumb)} alt="" />{/if}
              <button class="play" onclick={() => loadMedia(p)} disabled={m?.busy || !connected} aria-label={t("Tocar o vídeo")} title={t("Tocar o vídeo")}>
                {#if m?.busy}<LoaderCircle size={20} class="spin" />{:else}<Play size={20} />{/if}
              </button>
            {/if}
            {#if m?.failed}<span class="fail" role="alert">{t("Não deu para abrir a mídia.")}</span>{/if}
          </div>
        {/if}
        {#if p.poll}
          <div class="poll">
            <strong>{p.text}</strong>
            <span class="hint">{p.poll.selectable === 1 ? t("Escolha uma opção.") : t("Escolha uma ou mais opções.")}</span>
            {#each p.poll.options as o, i (o)}
              {@const n = p.pollCounts?.[i] ?? 0}
              {@const mine = myVote(p).includes(o)}
              <button class="opt" class:mine onclick={() => vote(p, o)} disabled={acting || !connected} aria-pressed={mine}>
                <span class="mark">{#if mine}<Check size={12} />{/if}</span>
                <span class="oname">{o}</span>
                <span class="onum">{n}</span>
                <span class="bar" style:width={total(p) ? `${Math.round((n / total(p)) * 100)}%` : "0%"}></span>
              </button>
            {/each}
            <span class="hint">{votes(total(p))}</span>
          </div>
        {:else if p.text}
          <p class="text">{p.text}</p>
        {:else if p.kind !== "image" && p.kind !== "video"}
          <p class="text muted">{t("Mensagem não suportada")}</p>
        {/if}
        <div class="foot">
          <span class="time">{when(p.ts)}</span>
          <div class="reactions">
            {#each p.counts as r (r.emoji)}
              <button
                class="reaction"
                class:mine={p.myReaction === r.emoji}
                onclick={() => react(p, p.myReaction === r.emoji ? "" : r.emoji)}
                disabled={acting || !connected}
                aria-pressed={p.myReaction === r.emoji}
                title={p.myReaction === r.emoji ? t("Tirar a sua reação") : t("Reagir com {emoji}", { emoji: r.emoji })}
              >{r.emoji} {r.count}</button>
            {/each}
            {#if picking === p.serverId}
              {#each QUICK as e (e)}<button class="reaction" onclick={() => react(p, e)} disabled={!connected}>{e}</button>{/each}
              <button class="icon-btn ghost sm" onclick={() => (picking = null)} aria-label={t("Fechar")}><X size={13} /></button>
            {:else}
              <button class="icon-btn ghost sm" onclick={() => (picking = p.serverId)} disabled={!connected} aria-label={t("Reagir")} title={t("Reagir")}><SmilePlus size={14} /></button>
            {/if}
          </div>
        </div>
      </article>
    {/each}
  {/if}
</div>

{#if menu}
  {#key menu}
    <ContextMenu x={menu.x} y={menu.y} items={menu.items} maxX={window.innerWidth} onclose={() => (menu = null)} />
  {/key}
{/if}

{#if leaving}
  <ConfirmDialog
    title={t("Deixar de seguir o canal?")}
    message={t("Você para de receber as publicações de {nome}.", { nome: channel.name })}
    confirmLabel={t("Deixar de seguir")}
    onclose={() => (leaving = false)}
    onconfirm={leave}
  />
{/if}

<style>
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 14px;
    border-bottom: 1px solid var(--border);
  }
  .back {
    display: none;
  }
  .pic {
    flex: none;
    width: 28px;
    height: 28px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    overflow: hidden;
    background: var(--bg-hover);
    color: var(--text-muted);
  }
  .pic img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .title {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .title h2 {
    display: flex;
    align-items: center;
    gap: 5px;
    margin: 0;
    font-size: 15px;
  }
  .tname {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .verified {
    flex: none;
    display: inline-flex;
    color: var(--accent);
  }
  .muted-icon {
    display: inline-flex;
    color: var(--text-muted);
  }
  .sub {
    font-size: 12px;
    color: var(--text-muted);
  }
  .posts {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 12px 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .center {
    flex: 1;
    display: grid;
    place-items: center;
    color: var(--text-muted);
  }
  .center.error {
    color: var(--danger);
  }
  .older {
    min-height: 24px;
    display: grid;
    place-items: center;
    color: var(--text-muted);
  }
  .note {
    align-self: center;
    margin: 4px 0;
    font-size: 12px;
    color: var(--text-muted);
  }
  .post {
    align-self: flex-start;
    width: min(460px, 100%);
    box-sizing: border-box;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--bg-subtle, var(--bg));
  }
  .text {
    margin: 4px 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .text.muted {
    color: var(--text-muted);
    font-style: italic;
  }
  .media {
    position: relative;
    display: grid;
    place-items: center;
    min-height: 120px;
    max-height: 380px;
    overflow: hidden;
    border-radius: 8px;
    background: var(--bg-hover);
  }
  .media img,
  .media video {
    width: 100%;
    max-height: 380px;
    object-fit: contain;
  }
  .media img.blur {
    filter: blur(1px);
  }
  .play {
    position: absolute;
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border: 0;
    border-radius: 50%;
    background: rgb(0 0 0 / 0.55);
    color: #fff;
  }
  .fail {
    position: absolute;
    inset: auto 0 0 0;
    padding: 4px 8px;
    background: rgb(0 0 0 / 0.6);
    color: #fff;
    font-size: 12px;
    text-align: center;
  }
  .poll {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 4px 0;
  }
  .hint {
    font-size: 11.5px;
    color: var(--text-muted);
  }
  .opt {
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
  }
  .opt:disabled {
    cursor: default;
  }
  .opt.mine {
    border-color: var(--primary);
  }
  .mark {
    flex: none;
    display: inline-grid;
    place-items: center;
    width: 16px;
    height: 16px;
    border: 1.5px solid var(--text-muted);
    border-radius: 50%;
  }
  .opt.mine .mark {
    border-color: var(--primary);
    background: var(--primary);
    color: var(--primary-text);
  }
  .oname {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
    z-index: 1;
  }
  .onum {
    z-index: 1;
    font-size: 12px;
    color: var(--text-muted);
  }
  .bar {
    position: absolute;
    inset: auto auto 0 0;
    height: 3px;
    background: var(--primary);
  }
  .foot {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-top: 4px;
  }
  .time {
    font-size: 11.5px;
    color: var(--text-muted);
  }
  .reactions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px;
  }
  .reaction {
    padding: 1px 7px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--bg);
    font: inherit;
    font-size: 12.5px;
    color: var(--text);
  }
  .reaction.mine {
    border-color: var(--primary);
    background: var(--bg-hover);
  }
  .icon-btn.sm {
    width: 26px;
    height: 26px;
  }
  .head :global(.spin),
  .posts :global(.spin) {
    animation: cfeed-spin 1s linear infinite;
  }
  @keyframes cfeed-spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (max-width: 700px) {
    .back {
      display: inline-grid;
    }
  }
</style>
