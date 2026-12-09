<script lang="ts">
  // Dados da conversa (spec 52, R49, R55–R58): foto, nome, recado, participantes,
  // mídia, documentos e links guardados, bloquear e sair do grupo; no grupo,
  // quem administra (ou todos, se o grupo deixa) também edita os dados, muda
  // as configurações, cuida dos participantes, do link e dos pedidos.
  import {
    X,
    Users,
    User,
    LoaderCircle,
    MessageCircle,
    CornerDownRight,
    Link as LinkIcon,
    FileText,
    Pencil,
    Camera,
    Trash2,
    ShieldCheck,
    ShieldOff,
    UserMinus,
    UserPlus,
    Copy,
    RefreshCw,
  } from "@lucide/svelte";
  import { t } from "../i18n.svelte";
  import type { WaChat, WaChatChange, WaChatInfo, WaJoinRequest, WaMemberAction, WaParticipant } from "../api";
  import { chatTitle, ephemeralLabel, kindLabel } from "./format";
  import { size, when } from "../mail/format";
  import PeoplePicker from "./PeoplePicker.svelte";
  import { squareJpeg } from "./photo";

  let {
    chat,
    avatar,
    info,
    loading,
    error,
    busy,
    contacts,
    onclose,
    onblock,
    onleave,
    onjump,
    onopenlink,
    onmessage,
    onchange,
    onphoto,
    onmembers,
    oninvite,
    onrequests,
    onkeepmore,
  }: {
    chat: WaChat;
    avatar?: string;
    info: WaChatInfo | null;
    loading: boolean;
    error: string;
    busy: boolean;
    contacts: { jid: string; name: string; phone?: string | null }[];
    onclose: () => void;
    onblock: (on: boolean) => void;
    onleave: () => void;
    onjump: (msgId: string) => void;
    onopenlink: (url: string) => void;
    onmessage: (participant: WaParticipant) => void;
    onchange: (change: WaChatChange) => void;
    onphoto: (chatId: string, jpeg: Uint8Array) => void;
    onmembers: (action: WaMemberAction, members: string[]) => void;
    oninvite: (reset: boolean) => Promise<string>;
    onrequests: () => Promise<WaJoinRequest[]>;
    /** Guardar até 10.000 mensagens neste computador (spec 54, R7, R8). */
    onkeepmore: (on: boolean) => void;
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

  // --- Administração do grupo (R55–R58) ---
  const EPHEMERAL = [0, 86400, 604800, 7776000];
  const MAX_MEMBERS = 256;

  const g = $derived(info?.group ?? null);
  // Sem conexão ou fora do grupo, só leitura.
  const managed = $derived(!!info && !info.partial && info.member !== false);
  const canEdit = $derived(managed && !!g && (g.admin || !g.locked));
  const isAdmin = $derived(managed && !!g?.admin);
  const ephemeral = $derived((chat.group ? g?.ephemeral : undefined) ?? info?.ephemeral ?? 0);
  const ephemeralOptions = $derived(EPHEMERAL.includes(ephemeral) ? EPHEMERAL : [...EPHEMERAL, ephemeral]);
  const ephemeralEditable = $derived(managed && (chat.group ? canEdit : true));

  let editing = $state<"subject" | "description" | null>(null);
  let draft = $state("");
  let confirmPhoto = $state(false);
  let removeJid = $state<string | null>(null);
  let photoError = $state("");
  let photoInput = $state<HTMLInputElement>();

  function startEdit(field: "subject" | "description") {
    draft = field === "subject" ? chatTitle(chat) : (info?.about ?? "");
    editing = field;
  }

  function saveEdit() {
    if (!editing) return;
    const text = draft.trim();
    if (editing === "subject") {
      if (!text) return;
      if (text !== chatTitle(chat).trim()) onchange({ op: "subject", text });
    } else if (text !== (info?.about ?? "").trim()) {
      onchange({ op: "description", text });
    }
    editing = null;
  }

  function editorKey(e: KeyboardEvent) {
    // Enter salva o nome; na descrição, Enter quebra a linha (Ctrl+Enter salva).
    if (e.key === "Enter" && (editing === "subject" || e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      saveEdit();
    }
  }

  async function picked(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = "";
    if (!file) return;
    photoError = "";
    // A conversa de quando escolheu: trocar no meio não leva a foto junto.
    const target = chat.id;
    try {
      onphoto(target, await squareJpeg(file));
    } catch (err) {
      photoError = String(err);
    }
  }

  // Adicionar participantes.
  let adding = $state(false);
  let toAdd = $state<string[]>([]);
  const candidates = $derived(contacts.filter((c) => !participants.some((p) => p.jid === c.jid)));

  function confirmAdd() {
    if (!toAdd.length) return;
    onmembers("add", toAdd);
    toAdd = [];
    adding = false;
  }

  // Link de convite.
  let inviteOpen = $state(false);
  let inviteLink = $state("");
  let inviteBusy = $state(false);
  let inviteError = $state("");
  let inviteCopied = $state(false);
  let resetAsk = $state(false);
  let linkInput = $state<HTMLInputElement>();

  async function loadInvite(reset: boolean) {
    inviteBusy = true;
    inviteError = "";
    try {
      inviteLink = await oninvite(reset);
      resetAsk = false;
    } catch (e) {
      inviteError = String(e);
    } finally {
      inviteBusy = false;
    }
  }

  function toggleInvite() {
    inviteOpen = !inviteOpen;
    if (inviteOpen && !inviteLink) void loadInvite(false);
  }

  async function copyInvite() {
    try {
      await navigator.clipboard.writeText(inviteLink);
      inviteCopied = true;
      setTimeout(() => (inviteCopied = false), 2000);
    } catch {
      // Sem acesso à área de transferência: deixa o link selecionado.
      linkInput?.focus();
      linkInput?.select();
    }
  }

  // Pedidos para entrar.
  let reqOpen = $state(false);
  let reqs = $state<WaJoinRequest[]>([]);
  let reqLoading = $state(false);
  let reqError = $state("");

  async function loadRequests() {
    reqLoading = true;
    reqError = "";
    try {
      reqs = await onrequests();
    } catch (e) {
      reqError = String(e);
    } finally {
      reqLoading = false;
    }
  }

  function toggleRequests() {
    reqOpen = !reqOpen;
    if (reqOpen) void loadRequests();
  }

  function answer(action: "approve" | "reject", jid: string) {
    reqs = reqs.filter((r) => r.jid !== jid);
    onmembers(action, [jid]);
  }

  function reqName(r: WaJoinRequest) {
    return r.name?.trim() || r.phone || r.jid.split("@")[0];
  }

  /** Fecha o editor ou a confirmação aberta; devolve se havia algum. */
  function cancelInline() {
    if (editing || confirmPhoto || removeJid || resetAsk || adding) {
      editing = null;
      confirmPhoto = false;
      removeJid = null;
      resetAsk = false;
      adding = false;
      toAdd = [];
      return true;
    }
    return false;
  }

  function onkey(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      if (!cancelInline()) onclose();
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
      {#if chat.group && canEdit}
        {#if confirmPhoto}
          <div class="confirm" role="group" aria-label={t("Tirar a foto do grupo?")}>
            <span>{t("Tirar a foto do grupo?")}</span>
            <span class="inline">
              <button type="button" class="btn small" onclick={() => (confirmPhoto = false)}>{t("Cancelar")}</button>
              <button
                type="button"
                class="btn small btn-danger"
                disabled={busy}
                onclick={() => {
                  confirmPhoto = false;
                  onchange({ op: "removePhoto" });
                }}>{t("Tirar")}</button
              >
            </span>
          </div>
        {:else}
          <span class="inline">
            <button type="button" class="btn small" disabled={busy} onclick={() => photoInput?.click()}>
              <Camera size={14} />{t("Trocar a foto")}
            </button>
            {#if avatar}
              <button type="button" class="btn small" disabled={busy} onclick={() => (confirmPhoto = true)}>
                <Trash2 size={14} />{t("Tirar a foto")}
              </button>
            {/if}
          </span>
        {/if}
        <input bind:this={photoInput} class="hidden" type="file" accept="image/jpeg,image/png,image/webp" tabindex="-1" onchange={picked} />
        {#if photoError}<p class="error" role="alert">{photoError}</p>{/if}
      {/if}
      {#if editing === "subject"}
        <div class="editor">
          <!-- svelte-ignore a11y_autofocus -->
          <input class="inp" type="text" bind:value={draft} maxlength={100} aria-label={t("Nome do grupo")} onkeydown={editorKey} autofocus />
          <span class="inline">
            <button type="button" class="btn small" onclick={() => (editing = null)}>{t("Cancelar")}</button>
            <button type="button" class="btn small btn-primary" disabled={busy || !draft.trim()} onclick={saveEdit}>{t("Salvar")}</button>
          </span>
        </div>
      {:else}
        <span class="title-line">
          <strong class="name">{chatTitle(chat)}</strong>
          {#if chat.group && canEdit}
            <button class="icon-btn" type="button" title={t("Editar o nome")} aria-label={t("Editar o nome")} disabled={busy} onclick={() => startEdit("subject")}>
              <Pencil size={14} />
            </button>
          {/if}
        </span>
      {/if}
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

    {#if info?.about?.trim() || (chat.group && canEdit)}
      <section class="block">
        <div class="h-row">
          <h3>{chat.group ? t("Descrição") : t("Recado")}</h3>
          {#if chat.group && canEdit && editing !== "description" && info?.about?.trim()}
            <button class="icon-btn" type="button" title={t("Editar a descrição")} aria-label={t("Editar a descrição")} disabled={busy} onclick={() => startEdit("description")}>
              <Pencil size={14} />
            </button>
          {/if}
        </div>
        {#if editing === "description"}
          <div class="editor">
            <!-- svelte-ignore a11y_autofocus -->
            <textarea class="inp" rows="4" bind:value={draft} maxlength={2048} aria-label={t("Descrição")} onkeydown={editorKey} autofocus></textarea>
            <span class="inline">
              <button type="button" class="btn small" onclick={() => (editing = null)}>{t("Cancelar")}</button>
              <button type="button" class="btn small btn-primary" disabled={busy} onclick={saveEdit}>{t("Salvar")}</button>
            </span>
          </div>
        {:else if info?.about?.trim()}
          <p class="about">{info.about}</p>
        {:else}
          <button type="button" class="linkbtn add" disabled={busy} onclick={() => startEdit("description")}>{t("Adicionar descrição")}</button>
        {/if}
      </section>
    {/if}

    {#if chat.group && isAdmin && g}
      <section class="block">
        <h3>{t("Configurações")}</h3>
        <label class="switch">
          <span>{t("Só administradores enviam mensagens")}</span>
          <input type="checkbox" role="switch" checked={g.announce} disabled={busy} onchange={(e) => onchange({ op: "announce", on: e.currentTarget.checked })} />
        </label>
        <label class="switch">
          <span>{t("Só administradores editam os dados")}</span>
          <input type="checkbox" role="switch" checked={g.locked} disabled={busy} onchange={(e) => onchange({ op: "locked", on: e.currentTarget.checked })} />
        </label>
        <label class="switch">
          <span>{t("Aprovar quem entra")}</span>
          <input type="checkbox" role="switch" checked={g.approval} disabled={busy} onchange={(e) => onchange({ op: "approval", on: e.currentTarget.checked })} />
        </label>
      </section>
    {/if}

    {#if info && (!chat.group || g)}
      <section class="block">
        <h3>{t("Mensagens temporárias")}</h3>
        {#if ephemeralEditable}
          <select
            class="select"
            aria-label={t("Mensagens temporárias")}
            value={ephemeral}
            disabled={busy}
            onchange={(e) => onchange({ op: "ephemeral", seconds: Number(e.currentTarget.value) })}
          >
            {#each ephemeralOptions as s (s)}
              <option value={s}>{s ? ephemeralLabel(s) : t("Desligadas")}</option>
            {/each}
          </select>
        {:else}
          <p class="about">{ephemeral ? ephemeralLabel(ephemeral) : t("Desligadas")}</p>
        {/if}
      </section>
    {/if}

    <section class="block">
      <h3>{t("Neste computador")}</h3>
      <label class="switch">
        <span>{t("Guardar até 10.000 mensagens neste computador")}</span>
        <!-- Volta ao estado real até a escolha valer (desligar pergunta antes). -->
        <input
          type="checkbox"
          role="switch"
          checked={!!chat.keepMore}
          disabled={busy}
          onchange={(e) => {
            const on = e.currentTarget.checked;
            e.currentTarget.checked = !!chat.keepMore;
            onkeepmore(on);
          }}
        />
      </label>
      <p class="about">{t("Desligado, ficam as 500 mais recentes; as mais antigas continuam no celular e voltam quando você rolar até o começo.")}</p>
    </section>

    {#if chat.group && info && participants.length}
      <section class="block">
        <h3>{t("{n} participantes", { n: participants.length })}</h3>
        {#if isAdmin}
          {#if adding}
            <div class="subview">
              <PeoplePicker contacts={candidates} bind:selected={toAdd} max={Math.max(1, MAX_MEMBERS - participants.length)} />
              <span class="inline end">
                <button type="button" class="btn small" onclick={() => ((adding = false), (toAdd = []))}>{t("Cancelar")}</button>
                <button type="button" class="btn small btn-primary" disabled={busy || !toAdd.length} onclick={confirmAdd}>{t("Adicionar")}</button>
              </span>
            </div>
          {:else}
            <button type="button" class="btn small wide" disabled={busy} onclick={() => (adding = true)}>
              <UserPlus size={14} />{t("Adicionar participantes")}
            </button>
          {/if}
        {/if}
        <ul class="list">
          {#each shown as p (p.jid)}
            <li>
              <div class="row">
                <span class="avatar small">{#if p.name?.trim()}{initials(p.name)}{:else}<User size={14} />{/if}</span>
                <span class="grow">
                  <span class="line">
                    <span class="ellip">{pname(p)}</span>
                    {#if p.me}<span class="badge">{t("Você")}</span>{/if}
                    {#if p.owner}<span class="badge">{t("Criou o grupo")}</span>{:else if p.admin}<span class="badge">{t("Administrador")}</span>{/if}
                  </span>
                  {#if p.name?.trim() && p.phone}<span class="sub">{p.phone}</span>{/if}
                </span>
                {#if p.phone && !p.me}
                  <button class="icon-btn" type="button" title={t("Conversar")} aria-label={t("Conversar")} onclick={() => onmessage(p)}>
                    <MessageCircle size={16} />
                  </button>
                {/if}
                {#if isAdmin && !p.me && !p.owner}
                  <button
                    class="icon-btn"
                    type="button"
                    disabled={busy}
                    title={p.admin ? t("Tirar de administrador") : t("Tornar administrador")}
                    aria-label={p.admin ? t("Tirar de administrador") : t("Tornar administrador")}
                    onclick={() => onmembers(p.admin ? "demote" : "promote", [p.jid])}
                  >
                    {#if p.admin}<ShieldOff size={16} />{:else}<ShieldCheck size={16} />{/if}
                  </button>
                  <button class="icon-btn" type="button" disabled={busy} title={t("Remover")} aria-label={t("Remover")} onclick={() => (removeJid = p.jid)}>
                    <UserMinus size={16} />
                  </button>
                {/if}
              </div>
              {#if removeJid === p.jid}
                <div class="confirm" role="group" aria-label={t("Remover")}>
                  <span>{t("Remover {nome} do grupo?", { nome: pname(p) })}</span>
                  <span class="inline">
                    <button type="button" class="btn small" onclick={() => (removeJid = null)}>{t("Cancelar")}</button>
                    <button
                      type="button"
                      class="btn small btn-danger"
                      disabled={busy}
                      onclick={() => {
                        removeJid = null;
                        onmembers("remove", [p.jid]);
                      }}>{t("Remover")}</button
                    >
                  </span>
                </div>
              {/if}
            </li>
          {/each}
        </ul>
        {#if hidden}<p class="note">+{hidden}</p>{/if}
      </section>
    {/if}

    {#if chat.group && isAdmin}
      <section class="block">
        <button type="button" class="btn small wide" aria-expanded={inviteOpen} onclick={toggleInvite}>
          <LinkIcon size={14} />{t("Link de convite")}
        </button>
        {#if inviteOpen}
          {#if inviteBusy && !inviteLink}<p class="state"><LoaderCircle size={16} class="spin" /></p>{/if}
          {#if inviteLink}
            <input bind:this={linkInput} class="inp link" type="text" readonly value={inviteLink} aria-label={t("Link de convite")} onfocus={(e) => e.currentTarget.select()} />
            <span class="inline">
              <button type="button" class="btn small" disabled={inviteBusy} onclick={copyInvite}>
                <Copy size={14} />{inviteCopied ? t("Copiado") : t("Copiar")}
              </button>
              {#if !resetAsk}
                <button type="button" class="btn small" disabled={inviteBusy || busy} onclick={() => (resetAsk = true)}>
                  <RefreshCw size={14} />{t("Redefinir o link")}
                </button>
              {/if}
            </span>
            {#if resetAsk}
              <div class="confirm" role="group" aria-label={t("Redefinir o link")}>
                <span>{t("O link atual para de funcionar.")}</span>
                <span class="inline">
                  <button type="button" class="btn small" onclick={() => (resetAsk = false)}>{t("Cancelar")}</button>
                  <button type="button" class="btn small btn-danger" disabled={inviteBusy || busy} onclick={() => loadInvite(true)}>
                    {#if inviteBusy}<LoaderCircle size={14} class="spin" />{/if}{t("Redefinir")}
                  </button>
                </span>
              </div>
            {/if}
          {/if}
          {#if inviteError}<p class="error" role="alert">{inviteError}</p>{/if}
        {/if}
      </section>
    {/if}

    {#if chat.group && isAdmin && g?.approval}
      <section class="block">
        <button type="button" class="btn small wide" aria-expanded={reqOpen} onclick={toggleRequests}>
          <UserPlus size={14} />{t("Pedidos para entrar")}
        </button>
        {#if reqOpen}
          {#if reqLoading}<p class="state"><LoaderCircle size={16} class="spin" /></p>{/if}
          {#if reqError}<p class="error" role="alert">{reqError}</p>{/if}
          {#if !reqLoading && !reqError && !reqs.length}<p class="empty">{t("Nenhum pedido.")}</p>{/if}
          <ul class="list">
            {#each reqs as r (r.jid)}
              <li class="req">
                <span class="grow">
                  <span class="ellip">{reqName(r)}</span>
                  {#if r.name?.trim() && r.phone}<span class="sub">{r.phone}</span>{/if}
                  {#if r.at}<span class="sub">{when(r.at)}</span>{/if}
                </span>
                <span class="inline">
                  <button type="button" class="btn small" disabled={busy} onclick={() => answer("reject", r.jid)}>{t("Recusar")}</button>
                  <button type="button" class="btn small btn-primary" disabled={busy} onclick={() => answer("approve", r.jid)}>{t("Aprovar")}</button>
                </span>
              </li>
            {/each}
          </ul>
        {/if}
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
  .icon-btn:disabled,
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .btn.small {
    height: 30px;
    padding: 0 10px;
    gap: 6px;
    font-size: 12px;
  }
  .btn.wide {
    width: 100%;
  }
  .inline {
    display: inline-flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 6px;
  }
  .inline.end {
    justify-content: flex-end;
  }
  .hidden {
    display: none;
  }
  .title-line {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    max-width: 100%;
  }
  .h-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    min-height: 30px;
  }
  .editor {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 6px;
    width: 100%;
  }
  .editor .inline {
    justify-content: flex-end;
  }
  .inp {
    width: 100%;
    box-sizing: border-box;
    padding: 7px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    font-size: 14px;
    outline: none;
  }
  textarea.inp {
    resize: vertical;
  }
  .inp:focus {
    border-color: var(--primary);
  }
  .inp.link {
    overflow: hidden;
    text-overflow: ellipsis;
    user-select: text;
    -webkit-user-select: text;
  }
  .confirm {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
    padding: 6px 8px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-subtle, var(--bg));
    font-size: 13px;
  }
  .who .confirm {
    align-items: center;
    text-align: center;
  }
  .subview {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 8px;
    border: 1px solid var(--border);
    border-radius: 8px;
  }
  .select {
    height: 32px;
    padding: 0 8px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
    font-size: 13px;
    max-width: 100%;
  }
  .switch {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 4px 0;
    font-size: 13px;
    cursor: pointer;
  }
  .switch input {
    appearance: none;
    -webkit-appearance: none;
    position: relative;
    flex-shrink: 0;
    width: 34px;
    height: 20px;
    margin: 0;
    border-radius: 10px;
    background: var(--border-strong, var(--border));
    cursor: pointer;
    transition: background 0.12s;
  }
  .switch input::after {
    content: "";
    position: absolute;
    top: 2px;
    left: 2px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--bg);
    transition: transform 0.12s;
  }
  .switch input:checked {
    background: var(--primary);
  }
  .switch input:checked::after {
    transform: translateX(14px);
  }
  .switch input:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .switch input:focus-visible {
    outline: 2px solid var(--primary);
    outline-offset: 2px;
  }
  .req {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 2px;
    font-size: 13px;
    min-width: 0;
  }
  .req .inline {
    flex-shrink: 0;
    flex-wrap: nowrap;
  }
  .linkbtn.add {
    align-self: flex-start;
  }
  .linkbtn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .chat-info :global(.spin) {
    animation: info-spin 1s linear infinite;
  }
  @keyframes info-spin {
    to {
      transform: rotate(360deg);
    }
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
