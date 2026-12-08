<script lang="ts">
  // Dados da conversa (spec 52, R49): foto, nome, recado, participantes,
  // mídia, documentos e links guardados, bloquear e sair do grupo.
  import { X, Users, User, LoaderCircle, MessageCircle, CornerDownRight, Link as LinkIcon, FileText } from "@lucide/svelte";
  import { t } from "../i18n.svelte";
  import type { WaChat, WaChatInfo, WaParticipant } from "../api";
  import { chatTitle, kindLabel } from "./format";
  import { size, when } from "../mail/format";

  let {
    chat,
    avatar,
    info,
    loading,
    error,
    busy,
    onclose,
    onblock,
    onleave,
    onjump,
    onopenlink,
    onmessage,
  }: {
    chat: WaChat;
    avatar?: string;
    info: WaChatInfo | null;
    loading: boolean;
    error: string;
    busy: boolean;
    onclose: () => void;
    onblock: (on: boolean) => void;
    onleave: () => void;
    onjump: (msgId: string) => void;
    onopenlink: (url: string) => void;
    onmessage: (participant: WaParticipant) => void;
  } = $props();

  const MAX_ROWS = 200;

  let tab = $state<"media" | "docs" | "links">("media");

  function initials(name: string) {
    const parts = name
      .replace(/[^\p{L}\p{N}\s]/gu, "")
      .trim()
      .split(/\s+/)
      .filter(Boolean);
    return ((parts[0]?.[0] ?? "") + (parts.length > 1 ? (parts.at(-1)?.[0] ?? "") : "")).toUpperCase() || "#";
  }

  function pname(p: WaParticipant) {
    return p.name?.trim() || p.phone || p.jid.split("@")[0];
  }

  const participants = $derived(info?.participants ?? []);
  const shown = $derived(participants.slice(0, MAX_ROWS));
  const hidden = $derived(Math.max(0, participants.length - MAX_ROWS));

  function onkey(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      onclose();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<aside class="chat-info" aria-label={t("Dados da conversa")} onkeydown={onkey}>
  <header class="top">
    <button class="icon-btn" type="button" aria-label={t("Fechar")} onclick={onclose}><X size={18} /></button>
    <h2>{t("Dados da conversa")}</h2>
  </header>

  <div class="body">
    <section class="who">
      <span class="avatar big">
        {#if avatar}<img src={avatar} alt="" />{:else if chat.group}<Users size={42} />{:else if chat.name?.trim()}{initials(chat.name)}{:else}<User size={42} />{/if}
      </span>
      <strong class="name">{chatTitle(chat)}</strong>
      {#if !chat.group && chat.phone}<span class="phone">{chat.phone}</span>{/if}
    </section>

    {#if loading}
      <p class="state"><LoaderCircle size={16} class="spin" /></p>
    {/if}
    {#if error}
      <p class="error" role="alert">{error}</p>
    {/if}
    {#if info?.partial}
      <p class="note">{t("Sem conexão: só o que está guardado neste computador.")}</p>
    {/if}

    {#if info?.about?.trim()}
      <section class="block">
        <h3>{chat.group ? t("Descrição") : t("Recado")}</h3>
        <p class="about">{info.about}</p>
      </section>
    {/if}

    {#if chat.group && info && participants.length}
      <section class="block">
        <h3>{t("{n} participantes", { n: participants.length })}</h3>
        <ul class="list">
          {#each shown as p (p.jid)}
            <li class="row">
              <span class="avatar small">{#if p.name?.trim()}{initials(p.name)}{:else}<User size={14} />{/if}</span>
              <span class="grow">
                <span class="line">
                  <span class="ellip">{pname(p)}</span>
                  {#if p.admin}<span class="badge">{t("Administrador")}</span>{/if}
                </span>
                {#if p.name?.trim() && p.phone}<span class="sub">{p.phone}</span>{/if}
              </span>
              {#if p.phone}
                <button class="icon-btn" type="button" title={t("Conversar")} aria-label={t("Conversar")} onclick={() => onmessage(p)}>
                  <MessageCircle size={16} />
                </button>
              {/if}
            </li>
          {/each}
        </ul>
        {#if hidden}<p class="note">+{hidden}</p>{/if}
      </section>
    {/if}

    {#if info}
      <section class="block">
        <div class="tabs" role="group" aria-label={t("Mídia")}>
          <button type="button" class="tab" aria-pressed={tab === "media"} onclick={() => (tab = "media")}>{t("Mídia")}</button>
          <button type="button" class="tab" aria-pressed={tab === "docs"} onclick={() => (tab = "docs")}>{t("Documentos")}</button>
          <button type="button" class="tab" aria-pressed={tab === "links"} onclick={() => (tab = "links")}>{t("Links")}</button>
        </div>

        {#if tab === "media"}
          {#if info.media.length}
            <div class="grid">
              {#each info.media as m (m.id)}
                <button type="button" class="tile" title={kindLabel(m.kind, m.fileName)} aria-label={kindLabel(m.kind, m.fileName) || t("Ir para a mensagem")} onclick={() => onjump(m.id)}>
                  {#if m.thumb}
                    <img src={`data:image/jpeg;base64,${m.thumb}`} alt="" />
                  {:else}
                    <span class="tile-label">{kindLabel(m.kind, m.fileName)}</span>
                  {/if}
                </button>
              {/each}
            </div>
          {:else}
            <p class="empty">{t("Nada guardado aqui.")}</p>
          {/if}
        {:else if tab === "docs"}
          {#if info.docs.length}
            <ul class="list">
              {#each info.docs as m (m.id)}
                <li>
                  <button type="button" class="row doc" onclick={() => onjump(m.id)}>
                    <FileText size={18} />
                    <span class="grow">
                      <span class="ellip">{m.fileName || kindLabel(m.kind)}</span>
                      <span class="sub">{[m.size ? size(m.size) : "", when(m.ts)].filter(Boolean).join(" · ")}</span>
                    </span>
                  </button>
                </li>
              {/each}
            </ul>
          {:else}
            <p class="empty">{t("Nada guardado aqui.")}</p>
          {/if}
        {:else if info.links.length}
          <ul class="list">
            {#each info.links as l (l.id)}
              <li class="row">
                <LinkIcon size={16} />
                <button type="button" class="linkbtn grow" onclick={() => onopenlink(l.text)}>{l.text}</button>
                <button class="icon-btn" type="button" title={t("Ir para a mensagem")} aria-label={t("Ir para a mensagem")} onclick={() => onjump(l.id)}>
                  <CornerDownRight size={16} />
                </button>
              </li>
            {/each}
          </ul>
        {:else}
          <p class="empty">{t("Nada guardado aqui.")}</p>
        {/if}
      </section>
    {/if}

    {#if info && ((!chat.group && info.blocked != null) || (chat.group && info.member === true))}
      <section class="block danger">
        {#if chat.group}
          <button type="button" class="btn danger-btn" disabled={busy} onclick={onleave}>{t("Sair do grupo")}</button>
        {:else}
          <button type="button" class="btn danger-btn" disabled={busy} onclick={() => onblock(!info.blocked)}>
            {info.blocked ? t("Desbloquear contato") : t("Bloquear contato")}
          </button>
        {/if}
      </section>
    {/if}
  </div>
</aside>

<style>
  .chat-info {
    display: flex;
    flex-direction: column;
    height: 100%;
    width: 100%;
    max-width: 360px;
    min-width: 0;
    box-sizing: border-box;
    background: var(--bg);
    color: var(--text);
    border-left: 1px solid var(--border);
  }
  .top {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }
  .top h2 {
    margin: 0;
    font-size: 15px;
    font-weight: 600;
  }
  .body {
    flex: 1;
    overflow-y: auto;
    padding: 12px 14px 20px;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .icon-btn {
    display: inline-grid;
    place-items: center;
    width: 30px;
    height: 30px;
    flex-shrink: 0;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
  }
  .icon-btn:hover,
  .icon-btn:focus-visible {
    background: var(--bg-hover);
    color: var(--text);
  }
  .who {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    text-align: center;
  }
  .name {
    font-size: 17px;
    overflow-wrap: anywhere;
  }
  .phone,
  .sub,
  .note,
  .empty {
    font-size: 12px;
    color: var(--text-muted);
  }
  .avatar {
    flex-shrink: 0;
    display: grid;
    place-items: center;
    overflow: hidden;
    border-radius: 50%;
    background: var(--bg-hover);
    color: var(--text-muted);
    font-weight: 600;
  }
  .avatar.big {
    width: 120px;
    height: 120px;
    font-size: 36px;
  }
  .avatar.small {
    width: 30px;
    height: 30px;
    font-size: 11px;
  }
  .avatar img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .state {
    display: flex;
    justify-content: center;
    margin: 0;
    color: var(--text-muted);
  }
  .error {
    margin: 0;
    padding: 8px 10px;
    border-radius: 6px;
    font-size: 13px;
    color: var(--danger);
    border: 1px solid var(--danger);
  }
  .note {
    margin: 0;
  }
  .empty {
    margin: 8px 0 0;
  }
  .block {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .block h3 {
    margin: 0;
    font-size: 12px;
    font-weight: 600;
    color: var(--text-muted);
  }
  .about {
    margin: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-size: 14px;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 2px;
    min-width: 0;
    font-size: 13px;
  }
  button.row {
    width: 100%;
    border: 0;
    background: transparent;
    color: var(--text);
    text-align: left;
    cursor: pointer;
    border-radius: 6px;
  }
  button.row:hover,
  button.row:focus-visible {
    background: var(--bg-hover);
  }
  .grow {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .ellip {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .badge {
    flex-shrink: 0;
    padding: 0 6px;
    border-radius: 8px;
    font-size: 10px;
    border: 1px solid var(--border);
    color: var(--text-muted);
  }
  .tabs {
    display: flex;
    gap: 4px;
    padding: 2px;
    border-radius: 8px;
    background: var(--bg-hover);
  }
  .tab {
    flex: 1;
    padding: 5px 6px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text-muted);
    font-size: 12px;
    cursor: pointer;
  }
  .tab[aria-pressed="true"] {
    background: var(--bg);
    color: var(--text);
    font-weight: 600;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 4px;
    margin-top: 6px;
  }
  .tile {
    aspect-ratio: 1;
    padding: 0;
    overflow: hidden;
    display: grid;
    place-items: center;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg-hover);
    color: var(--text-muted);
    cursor: pointer;
  }
  .tile:focus-visible,
  .tab:focus-visible,
  .linkbtn:focus-visible {
    outline: 2px solid var(--primary);
    outline-offset: 1px;
  }
  .tile img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .tile-label {
    font-size: 11px;
    padding: 4px;
    text-align: center;
    overflow-wrap: anywhere;
  }
  .linkbtn {
    border: 0;
    background: transparent;
    padding: 0;
    color: var(--primary);
    text-align: left;
    cursor: pointer;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    display: block;
  }
  .linkbtn:hover {
    text-decoration: underline;
  }
  .danger {
    margin-top: 4px;
  }
  .danger-btn {
    width: 100%;
    padding: 8px 10px;
    border: 1px solid var(--danger);
    border-radius: 6px;
    background: transparent;
    color: var(--danger);
    cursor: pointer;
  }
  .danger-btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
