<script lang="ts">
  // Aba "Comunidades" (spec 52, R66): as comunidades de que participo e os
  // grupos de cada uma (avisos primeiro); abrir a conversa ou pedir para entrar.
  import { ArrowLeft, LoaderCircle, Megaphone, Users, UsersRound } from "@lucide/svelte";
  import { untrack } from "svelte";
  import { t } from "../i18n.svelte";
  import { api, errorMessage, type WaCommunity, type WaCommunityGroup } from "../api";

  let {
    id,
    connected,
    ontoast,
    onopenchat,
    onjoined,
  }: {
    id: string;
    connected: boolean;
    ontoast: (text: string) => void;
    /** Abre a conversa do grupo na aba Conversas. */
    onopenchat: (chat: string) => void;
    /** Entrou num grupo: recarregar as conversas (devolve quando terminar). */
    onjoined: () => Promise<void>;
  } = $props();

  let communities = $state<WaCommunity[]>([]);
  let loaded = $state(false);
  let error = $state("");
  let current = $state<WaCommunity | null>(null);
  let groups = $state<WaCommunityGroup[]>([]);
  let groupsBusy = $state(false);
  let groupsError = $state("");
  let joining = $state<string | null>(null);
  let seq = 0;

  async function load() {
    const mine = ++seq;
    try {
      const list = await api.waCommunities(id);
      if (mine !== seq) return;
      communities = list;
      error = "";
      loaded = true;
    } catch (err) {
      if (mine === seq) error = errorMessage(err);
    }
  }

  $effect(() => {
    if (!connected || !id) return;
    untrack(() => void load());
  });

  async function loadGroups(community: WaCommunity) {
    groupsBusy = true;
    groupsError = "";
    try {
      const list = await api.waCommunityGroups(id, community.jid);
      if (current?.jid !== community.jid) return;
      // Avisos primeiro, sem mexer na ordem do resto.
      groups = [...list.filter((g) => g.announcement), ...list.filter((g) => !g.announcement)];
    } catch (err) {
      if (current?.jid === community.jid) groupsError = errorMessage(err);
    } finally {
      if (current?.jid === community.jid) groupsBusy = false;
    }
  }

  function open(c: WaCommunity) {
    current = c;
    groups = [];
    void loadGroups(c);
  }
  function back() {
    current = null;
    groups = [];
    void load();
  }

  async function join(g: WaCommunityGroup) {
    const c = current;
    if (!c || joining || !connected) return;
    joining = g.jid;
    try {
      const chat = await api.waCommunityJoin(id, c.jid, g.jid);
      if (chat) {
        await onjoined();
        onopenchat(chat);
      } else {
        ontoast(t("Pedido enviado: um administrador precisa aprovar."));
      }
    } catch (err) {
      ontoast(errorMessage(err));
    } finally {
      joining = null;
    }
  }
</script>

<div class="panel">
  {#if !connected}
    <p class="empty">{t("Sem conexão; o Papeo tenta de novo sozinho.")}</p>
  {:else if current}
    {@const c = current}
    <div class="top">
      <button class="icon-btn ghost" onclick={back} aria-label={t("Voltar às comunidades")} title={t("Voltar às comunidades")}><ArrowLeft size={16} /></button>
      <strong class="cname">{c.name}</strong>
    </div>
    <ul class="list">
      {#if groupsError}
        <li class="empty error" role="alert">{groupsError} <button class="btn" onclick={() => loadGroups(c)}>{t("Tentar de novo")}</button></li>
      {:else if groupsBusy}
        <li class="empty"><LoaderCircle size={16} class="spin" /></li>
      {:else if !groups.length}
        <li class="empty">{t("Nenhum grupo nesta comunidade.")}</li>
      {/if}
      {#each groups as g (g.jid)}
        <li class="item">
          <span class="pic">{#if g.announcement}<Megaphone size={16} />{:else}<Users size={16} />{/if}</span>
          <span class="text">
            <span class="name">{g.name}</span>
            <span class="sub">
              {#if g.announcement}{t("Avisos")}{/if}{#if g.announcement && g.size != null}{" · "}{/if}{#if g.size != null}{t("{n} participantes", { n: g.size })}{/if}
            </span>
          </span>
          {#if g.member}
            <button class="btn small" onclick={() => onopenchat(g.jid)} aria-label={t("Abrir {nome}", { nome: g.name })}>{t("Abrir")}</button>
          {:else}
            <button class="btn small" onclick={() => join(g)} disabled={!!joining} aria-label={t("Entrar em {nome}", { nome: g.name })}>
              {#if joining === g.jid}<LoaderCircle size={13} class="spin" />{/if}
              {t("Entrar")}
            </button>
          {/if}
        </li>
      {/each}
    </ul>
  {:else}
    <ul class="list">
      {#if error}
        <li class="empty error" role="alert">{error} <button class="btn" onclick={load}>{t("Tentar de novo")}</button></li>
      {:else if !loaded}
        <li class="empty"><LoaderCircle size={16} class="spin" /></li>
      {:else if !communities.length}
        <li class="empty">{t("Você não participa de nenhuma comunidade.")}</li>
      {/if}
      {#each communities as c (c.jid)}
        <li>
          <button class="row" onclick={() => open(c)}>
            <span class="pic"><UsersRound size={17} /></span>
            <span class="text">
              <span class="name">{c.name}</span>
              <span class="sub">{c.joined === 1 ? t("1 grupo seu") : t("{n} grupos seus", { n: c.joined })}</span>
            </span>
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</div>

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
    gap: 6px;
    padding: 0 10px 8px;
  }
  .cname {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .list {
    flex: 1;
    overflow-y: auto;
    margin: 0;
    padding: 0 6px;
    list-style: none;
  }
  .row,
  .item {
    width: 100%;
    box-sizing: border-box;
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
  .row:hover,
  .item:hover {
    background: var(--bg-hover);
  }
  .pic {
    flex: none;
    width: 38px;
    height: 38px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--bg-hover);
    color: var(--text-muted);
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .name,
  .sub {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name {
    font-weight: 500;
  }
  .sub {
    font-size: 12px;
    color: var(--text-muted);
  }
  .btn.small {
    flex: none;
    height: 30px;
    padding: 0 12px;
    font-size: 12.5px;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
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
    animation: cm-spin 1s linear infinite;
  }
  @keyframes cm-spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
