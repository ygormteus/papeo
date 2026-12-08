<script lang="ts">
  // Aba "Status" (spec 52, R60–R62): contatos com status das últimas 24 h
  // (não vistos primeiro), publicar e os meus, com quem viu e apagar.
  import { untrack } from "svelte";
  import { ChevronDown, ChevronRight, Eye, LoaderCircle, Plus, Trash2 } from "@lucide/svelte";
  import ConfirmDialog from "../ConfirmDialog.svelte";
  import { t } from "../i18n.svelte";
  import { when } from "../mail/format";
  import { api, errorMessage, onWaStatus, type WaStatusAuthor, type WaStatusFeed, type WaStatusItem } from "../api";
  import { initials, personName } from "./extras";
  import { summary } from "./format";
  import StatusComposer from "./StatusComposer.svelte";
  import StatusViewer from "./StatusViewer.svelte";

  let {
    id,
    connected,
    ontoast,
  }: {
    id: string;
    connected: boolean;
    ontoast: (text: string) => void;
  } = $props();

  let feed = $state<WaStatusFeed | null>(null);
  let loading = $state(false);
  let error = $state("");
  let seq = 0;

  async function load() {
    const mine = ++seq;
    loading = true;
    try {
      const f = await api.waStatuses(id);
      if (mine !== seq) return;
      feed = f;
      error = "";
    } catch (err) {
      if (mine === seq) error = errorMessage(err);
    } finally {
      if (mine === seq) loading = false;
    }
  }

  // Abre com a aba (ou ao conectar) e a cada aviso de status.
  $effect(() => {
    if (!connected || !id) return;
    untrack(() => void load());
  });

  $effect(() => {
    let gone = false;
    let stop: (() => void) | undefined;
    void onWaStatus((r) => {
      if (r.id === id && connected) void load();
    }).then((un) => (gone ? un() : (stop = un)));
    return () => {
      gone = true;
      stop?.();
    };
  });

  // Não vistos primeiro; entre iguais, o mais novo antes.
  const authors = $derived(
    [...(feed?.authors ?? [])].sort((a, b) => Number(b.unseen > 0) - Number(a.unseen > 0) || b.last - a.last),
  );
  const mine = $derived(feed?.mine ?? []);

  let viewing = $state<{ title: string; author: string | null; items: WaStatusItem[]; start: number } | null>(null);
  function viewAuthor(a: WaStatusAuthor) {
    // Começa no primeiro que ainda não vi.
    const first = a.items.findIndex((i) => !i.seen);
    viewing = { title: personName(a), author: a.jid, items: [...a.items], start: Math.max(0, first) };
  }
  function viewMine(start: number) {
    viewing = { title: t("Meus status"), author: null, items: [...mine], start };
  }

  let composing = $state(false);
  function posted() {
    composing = false;
    ontoast(t("Status publicado."));
    void load();
  }

  let openViewers = $state<string | null>(null);
  let deleting = $state<WaStatusItem | null>(null);
  let deleteBusy = $state(false);
  async function remove() {
    const item = deleting;
    if (!item || deleteBusy) return;
    deleteBusy = true;
    try {
      await api.waStatusDelete(id, item.id);
      deleting = null;
      if (viewing && !viewing.author) viewing = null;
      await load();
    } catch (err) {
      deleting = null;
      ontoast(errorMessage(err));
    } finally {
      deleteBusy = false;
    }
  }

  function line(i: WaStatusItem) {
    return summary(i.kind, i.text) || t("Status");
  }
  const count = (n: number) => (n === 1 ? t("1 status") : t("{n} status", { n }));
</script>

<div class="panel">
  {#if !connected}
    <p class="empty">{t("Sem conexão; o Papeo tenta de novo sozinho.")}</p>
  {:else}
    <div class="scroll">
      <div class="top">
        <h3>{t("Meus status")}</h3>
        <button class="btn small" onclick={() => (composing = true)}><Plus size={14} /> {t("Novo status")}</button>
      </div>

      {#if mine.length}
        <ul class="list">
          {#each mine as m, i (m.id)}
            <li class="mine">
              <div class="item">
                <button class="open" onclick={() => viewMine(i)} aria-label={t("Abrir meu status: {texto}", { texto: line(m) })}>
                  <span class="thumb" style:background={m.background || "var(--bg-hover)"}>
                    {#if m.thumb}<img src="data:image/jpeg;base64,{m.thumb}" alt="" />{:else if m.kind === "text"}<span class="aa">Aa</span>{/if}
                  </span>
                  <span class="text">
                    <span class="name">{line(m)}</span>
                    <span class="sub">{when(m.ts)}</span>
                  </span>
                </button>
                <button
                  class="icon-btn ghost views"
                  aria-expanded={openViewers === m.id}
                  onclick={() => (openViewers = openViewers === m.id ? null : m.id)}
                  aria-label={t("Quem viu")}
                  title={t("Quem viu")}
                >
                  <Eye size={14} /> <span>{m.viewers?.length ?? 0}</span>
                  {#if openViewers === m.id}<ChevronDown size={12} />{:else}<ChevronRight size={12} />{/if}
                </button>
                {#if m.deletable}
                  <button class="icon-btn ghost" onclick={() => (deleting = m)} aria-label={t("Apagar status")} title={t("Apagar status")}>
                    <Trash2 size={15} />
                  </button>
                {/if}
              </div>
              {#if openViewers === m.id}
                <ul class="viewers" aria-label={t("Quem viu")}>
                  {#each m.viewers ?? [] as v (v.jid)}
                    <li><span class="vname">{personName(v)}</span><span class="vtime">{when(v.at)}</span></li>
                  {:else}
                    <li class="muted">{t("Ninguém viu ainda.")}</li>
                  {/each}
                </ul>
              {/if}
              {#if !m.deletable}<p class="note">{t("Publicado pelo celular: apague por lá.")}</p>{/if}
            </li>
          {/each}
        </ul>
      {:else if !loading && !error}
        <p class="muted pad">{t("Você não tem status nas últimas 24 horas.")}</p>
      {/if}

      <h3 class="section">{t("Recentes")}</h3>
      {#if error}
        <p class="empty error" role="alert">{error} <button class="btn" onclick={load}>{t("Tentar de novo")}</button></p>
      {:else if !feed && loading}
        <p class="empty"><LoaderCircle size={16} class="spin" /></p>
      {:else if !authors.length}
        <p class="empty">{t("Nenhum status dos seus contatos nas últimas 24 horas.")}</p>
      {:else}
        <ul class="list">
          {#each authors as a (a.jid)}
            <li>
              <button class="row" class:unseen={a.unseen > 0} onclick={() => viewAuthor(a)}>
                <span class="ring" class:unseen={a.unseen > 0}><span class="inner">{initials(personName(a))}</span></span>
                <span class="text">
                  <span class="name">{personName(a)}</span>
                  <span class="sub">
                    {a.unseen === 1 ? t("1 novo") : a.unseen > 0 ? t("{n} novos", { n: a.unseen }) : count(a.items.length)} · {when(a.last)}
                  </span>
                </span>
                {#if a.unseen > 0}<span class="badge" aria-hidden="true">{a.unseen}</span>{/if}
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  {/if}
</div>

{#if viewing}
  <StatusViewer {id} title={viewing.title} author={viewing.author} items={viewing.items} start={viewing.start} onclose={() => (viewing = null)} />
{/if}

{#if composing}
  <StatusComposer {id} onposted={posted} onclose={() => (composing = false)} />
{/if}

{#if deleting}
  <ConfirmDialog
    title={t("Apagar este status?")}
    message={t("Ele some de quem o recebeu, como no celular.")}
    confirmLabel={t("Apagar")}
    onclose={() => !deleteBusy && (deleting = null)}
    onconfirm={remove}
  />
{/if}

<style>
  .panel {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .scroll {
    flex: 1;
    overflow-y: auto;
    padding: 0 6px 8px;
  }
  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 4px 6px 0;
  }
  h3 {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
    color: var(--text-muted);
  }
  h3.section {
    padding: 14px 6px 4px;
  }
  .btn.small {
    height: 30px;
    padding: 0 10px;
    font-size: 12.5px;
  }
  .list {
    margin: 4px 0 0;
    padding: 0;
    list-style: none;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .open,
  .row {
    flex: 1;
    min-width: 0;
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
  .row {
    width: 100%;
  }
  .open:hover,
  .row:hover {
    background: var(--bg-hover);
  }
  .thumb {
    flex: none;
    width: 38px;
    height: 38px;
    border-radius: 8px;
    display: grid;
    place-items: center;
    overflow: hidden;
    color: #fff;
  }
  .thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .aa {
    font-size: 13px;
    font-weight: 700;
  }
  .ring {
    flex: none;
    width: 42px;
    height: 42px;
    box-sizing: border-box;
    padding: 2px;
    border-radius: 50%;
    border: 2px solid var(--border-strong);
  }
  .ring.unseen {
    border-color: var(--accent);
  }
  .inner {
    width: 100%;
    height: 100%;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--bg-hover);
    font-size: 12.5px;
    font-weight: 600;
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
  .row.unseen .name {
    font-weight: 700;
  }
  .sub {
    font-size: 12px;
    color: var(--text-muted);
  }
  .badge {
    flex: none;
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
  .views {
    width: auto;
    gap: 3px;
    padding: 0 6px;
    font-size: 12px;
    color: var(--text-muted);
  }
  .viewers {
    margin: 0 0 4px 56px;
    padding: 0;
    list-style: none;
    font-size: 12.5px;
  }
  .viewers li {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    padding: 3px 0;
  }
  .vname {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .vtime,
  .muted {
    color: var(--text-muted);
  }
  .pad {
    padding: 6px;
    font-size: 12.5px;
    margin: 0;
  }
  .note {
    margin: 0 0 4px 56px;
    font-size: 11.5px;
    color: var(--text-muted);
  }
  .empty {
    padding: 20px 12px;
    text-align: center;
    color: var(--text-muted);
  }
  .empty.error {
    color: var(--danger);
  }
  .panel :global(.spin) {
    animation: sp-spin 1s linear infinite;
  }
  @keyframes sp-spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
