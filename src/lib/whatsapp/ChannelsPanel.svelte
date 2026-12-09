<script lang="ts">
  // Aba "Canais" (spec 52, R63, R65): os canais que sigo e seguir pelo link.
  import { BadgeCheck, BellOff, LoaderCircle, Megaphone, Link as LinkIcon } from "@lucide/svelte";
  import { untrack } from "svelte";
  import { t } from "../i18n.svelte";
  import { api, errorMessage, type WaChannel } from "../api";
  import ChannelFollow from "./ChannelFollow.svelte";
  import { followers } from "./extras";

  let {
    id,
    connected,
    openJid,
    channels = $bindable([]),
    pictures = $bindable({}),
    onopen,
  }: {
    id: string;
    connected: boolean;
    /** Canal aberto na outra coluna. */
    openJid: string | null;
    channels?: WaChannel[];
    /** Fotos já pedidas (`data:`), por canal. */
    pictures?: Record<string, string>;
    onopen: (jid: string) => void;
  } = $props();

  let loading = $state(false);
  let loaded = $state(false);
  let error = $state("");
  let seq = 0;
  let following = $state(false);

  /** Recarrega a lista (depois de seguir, deixar de seguir ou silenciar). */
  export async function reload() {
    const mine = ++seq;
    loading = true;
    try {
      const list = await api.waChannels(id);
      if (mine !== seq) return;
      channels = list;
      error = "";
      loaded = true;
    } catch (err) {
      if (mine === seq) error = errorMessage(err);
    } finally {
      if (mine === seq) loading = false;
    }
  }

  $effect(() => {
    if (!connected || !id) return;
    untrack(() => void reload());
  });

  // Foto do canal, pedida quando a linha aparece (sem foto: o ícone).
  const asked = new Set<string>();
  function askPicture(jid: string) {
    if (pictures[jid] || asked.has(jid) || !connected) return;
    asked.add(jid);
    api
      .waChannelPicture(id, jid)
      .then((data) => {
        if (data) pictures = { ...pictures, [jid]: data };
      })
      .catch(() => {})
      .finally(() => asked.delete(jid));
  }
  function pictureOf(node: HTMLElement, jid: string) {
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting)) askPicture(jid);
    });
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }

  async function followed(jid: string) {
    following = false;
    await reload();
    onopen(jid);
  }
</script>

<div class="panel">
  {#if !connected}
    <p class="empty">{t("Sem conexão; o Papeo tenta de novo sozinho.")}</p>
  {:else}
    <div class="top">
      <h3>{t("Canais que você segue")}</h3>
      <button class="btn small" onclick={() => (following = true)}><LinkIcon size={14} /> {t("Seguir pelo link")}</button>
    </div>
    <ul class="list">
      {#if error}
        <li class="empty error" role="alert">{error} <button class="btn" onclick={reload}>{t("Tentar de novo")}</button></li>
      {:else if !loaded && loading}
        <li class="empty"><LoaderCircle size={16} class="spin" /></li>
      {:else if !channels.length}
        <li class="empty">{t("Você não segue nenhum canal.")}</li>
      {/if}
      {#each channels as c (c.jid)}
        <li>
          <button class="row" class:on={c.jid === openJid} onclick={() => onopen(c.jid)} aria-current={c.jid === openJid ? "true" : undefined}>
            <span class="pic" use:pictureOf={c.jid}>
              {#if pictures[c.jid]}<img src={pictures[c.jid]} alt="" />{:else}<Megaphone size={17} />{/if}
            </span>
            <span class="text">
              <span class="line">
                <span class="name">{c.name}</span>
                {#if c.verified}<span class="verified" title={t("Canal verificado")} role="img" aria-label={t("Canal verificado")}><BadgeCheck size={14} /></span>{/if}
                {#if c.muted}<span class="muted-icon" title={t("Silenciado")} role="img" aria-label={t("Silenciado")}><BellOff size={12} /></span>{/if}
              </span>
              <span class="sub">{followers(c.subscribers)}</span>
            </span>
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</div>

{#if following}
  <ChannelFollow {id} {connected} onfollowed={followed} onclose={() => (following = false)} />
{/if}

<style>
  .panel {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 4px 12px 4px;
  }
  h3 {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
    color: var(--text-muted);
  }
  .btn.small {
    height: 30px;
    padding: 0 10px;
    font-size: 12.5px;
  }
  .list {
    flex: 1;
    overflow-y: auto;
    margin: 0;
    padding: 0 6px;
    list-style: none;
  }
  .row {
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
  }
  .row:hover {
    background: var(--bg-hover);
  }
  .row.on {
    background: var(--bg-active, var(--bg-hover));
  }
  .pic {
    flex: none;
    width: 38px;
    height: 38px;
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
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
  }
  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 500;
  }
  .verified {
    flex: none;
    display: inline-flex;
    color: var(--accent);
  }
  .muted-icon {
    flex: none;
    display: inline-flex;
    color: var(--text-muted);
  }
  .sub {
    font-size: 12px;
    color: var(--text-muted);
  }
  .empty {
    padding: 24px 12px;
    text-align: center;
    color: var(--text-muted);
  }
  .empty.error {
    color: var(--danger);
  }
  .panel :global(.spin) {
    animation: cp-spin 1s linear infinite;
  }
  @keyframes cp-spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
